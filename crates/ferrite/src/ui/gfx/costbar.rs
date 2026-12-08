//! The cost bar (UX.md §12.15), always at the bottom of a graphics
//! editor: the selected item's raw bytes, ZX0 (packed on a worker thread,
//! "…" while it works), bank, draw cost in T-states from the Kit's
//! `;@ cost` contracts and its share of the target's frame, the project
//! budget state (with ⚠ / ✖ and words, never colour alone), and the
//! whole file's bytes.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::RichText;
use zx_assets::cost::{Budget, KitCosts, fmt_bytes, fmt_pct, fmt_thousands, item_cost};

use super::{Env, Session};
use crate::ui::studio::hash_of;
use crate::ui::theme::{self, Status};

/// ZX0 sizes, packed on a worker thread (a big screen takes a while).
#[derive(Default)]
pub struct CostBar {
    jobs: Option<Sender<(u64, Vec<u8>)>>,
    done: Option<Receiver<(u64, usize)>>,
    sizes: HashMap<u64, usize>,
    asked: Option<u64>,
}

impl CostBar {
    /// ZX0 size of these bytes, if known (else it is asked for).
    pub fn zx0(&mut self, data: &[u8]) -> Option<usize> {
        if data.is_empty() {
            return Some(0);
        }
        let key = hash_of(&data);
        if let Some(&n) = self.sizes.get(&key) {
            return Some(n);
        }
        if self.asked != Some(key) {
            if self.jobs.is_none() {
                let (tx, rx) = channel::<(u64, Vec<u8>)>();
                let (dtx, drx) = channel();
                // Ends when the bar (its sender) goes.
                let spawned = std::thread::Builder::new().name("gfx-zx0".into()).spawn(move || {
                    while let Ok((k, d)) = rx.recv() {
                        // Only the newest job matters.
                        let (mut k, mut d) = (k, d);
                        while let Ok((k2, d2)) = rx.try_recv() {
                            (k, d) = (k2, d2);
                        }
                        if dtx.send((k, zx_assets::cost::zx0_size(&d))).is_err() {
                            break;
                        }
                    }
                });
                if spawned.is_err() {
                    // No thread: pack here.
                    let n = zx_assets::cost::zx0_size(data);
                    self.sizes.insert(key, n);
                    return Some(n);
                }
                self.jobs = Some(tx);
                self.done = Some(drx);
            }
            if let Some(tx) = &self.jobs {
                let _ = tx.send((key, data.to_vec()));
            }
            self.asked = Some(key);
        }
        None
    }

    /// Results from the worker (call every frame).
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.done else { return };
        let mut got = false;
        while let Ok((k, n)) = rx.try_recv() {
            if self.sizes.len() > 512 {
                self.sizes.clear();
            }
            self.sizes.insert(k, n);
            got = true;
        }
        if got {
            ctx.request_repaint();
        } else if self.asked.is_some_and(|k| !self.sizes.contains_key(&k)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// Wait for the worker (tests and headless screenshots).
    #[cfg(test)]
    pub fn settle(&mut self) {
        let Some(rx) = &self.done else { return };
        if let Some(k) = self.asked
            && !self.sizes.contains_key(&k)
            && let Ok((k2, n)) = rx.recv_timeout(std::time::Duration::from_secs(10))
        {
            self.sizes.insert(k2, n);
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, s: &Session, _env: &Env<'_>) {
        let kit = KitCosts::builtin();
        ui.horizontal_wrapped(|ui| {
            let Some(it) = s.selected_item() else {
                ui.label(RichText::new("Select an item to see its cost").color(theme::TEXT_WEAK));
                return;
            };
            let c = item_cost(&s.doc, it, s.target, &s.style, kit);
            ui.label(RichText::new(format!("{}:", it.name())).strong());
            ui.label(fmt_bytes(c.bytes)).on_hover_text("Raw bytes as exported (Sprites 2 frames: copy table, header, pre-shifted copies)");
            ui.label("·");
            match self.zx0(&c.data) {
                Some(n) => {
                    let pct = if c.bytes > 0 { 100.0 * n as f32 / c.bytes as f32 } else { 0.0 };
                    ui.label(format!("ZX0 {} ({})", fmt_thousands(n as u64), fmt_pct(pct)))
                }
                None => ui.label("ZX0 …"),
            }
            .on_hover_text("ZX0 of the bytes as exported (zx-pack's packer, as the build packs); worked out in the background");
            ui.label("·");
            ui.label(&c.bank).on_hover_text("Where the build puts it: main memory, or a 128K RAM bank (File settings, or the style sheet)");
            ui.label("·");
            match &c.draw {
                Some(d) => {
                    let t = if d.lo == d.hi { fmt_thousands(d.hi as u64) } else { format!("{}–{}", fmt_thousands(d.lo as u64), fmt_thousands(d.hi as u64)) };
                    ui.label(format!("draw {t} T ({})", fmt_pct(c.draw_pct().unwrap_or(0.0))))
                        .on_hover_text(format!("{}; {} of the {}'s {} T frame. Source: {}", d.routine, d.per, s.target.label(), fmt_thousands(c.frame_t as u64), d.source));
                }
                None => {
                    ui.label("draw –").on_hover_text("No Kit routine draws this kind of item yet");
                }
            }
            ui.label("·");
            match c.budget {
                Budget::None => {
                    ui.label(RichText::new("no budget").color(theme::TEXT_WEAK)).on_hover_text("Set budgets in the style sheet (gfx/style.txt): budget bytes 2048, budget draw 5%");
                }
                Budget::Within => {
                    ui.label(theme::status_text(Status::Ok, "within budget"));
                }
                Budget::Over { bytes, draw_pct } => {
                    let mut why = Vec::new();
                    if bytes > 0 {
                        why.push(fmt_bytes(bytes));
                    }
                    if draw_pct > 0.0 {
                        why.push(format!("{} of a frame", fmt_pct(draw_pct)));
                    }
                    let level = if bytes > 0 { Status::Error } else { Status::Warn };
                    ui.label(theme::status_text(level, format!("over budget by {}", why.join(" and ")))).on_hover_text("The style sheet's budgets: bytes for the whole file, draw for one item a frame");
                }
            }
            ui.separator();
            let total = zx_assets::cost::doc_bytes(&s.doc);
            ui.label(RichText::new(format!("file {}", fmt_bytes(total))).color(theme::TEXT_WEAK)).on_hover_text("Every item of the file, as exported");
        });
    }
}
