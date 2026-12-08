//! Frame budget meter: how each frame's T-states are spent (busy, halted,
//! lost to contention) and the busy T-states of every scanline, drawn
//! against the picture's lines like the classic border-colour timing trick,
//! but exact; then the frame timeline (`timeline.rs`).

use crate::ui::theme;
use std::collections::VecDeque;

use egui::{Color32, RichText, Stroke};

use super::timeline::{Timeline, task_legend};
use crate::emu::{Status, UsageInfo};
use crate::symbols::Symbols;

const HISTORY: usize = 150;

#[derive(Default)]
pub struct BudgetView {
    history: VecDeque<(f32, f32)>,
    last_frame: u64,
    timeline: Timeline,
}

/// How full a share of the frame is: ok under 60 %, a warning under 90 %,
/// else an error (the status colours, shown with their icon in text).
pub fn busy_level(f: f32) -> theme::Status {
    if f < 0.6 {
        theme::Status::Ok
    } else if f < 0.9 {
        theme::Status::Warn
    } else {
        theme::Status::Error
    }
}

/// The level's colour (charts where the length shows the value too).
pub fn busy_color(f: f32) -> Color32 {
    busy_level(f).color()
}

impl BudgetView {
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        st: &Status,
        overlay: &mut bool,
        symbols: &Symbols,
        source: &dyn Fn(u16) -> Option<String>,
        open: &dyn Fn(u16) -> Option<(std::path::PathBuf, usize)>,
        actions: &mut Vec<crate::ui::Action>,
    ) {
        egui::ScrollArea::vertical().id_salt("budget").auto_shrink([false, false]).show(ui, |ui| {
            ui.checkbox(overlay, "Show the per-line bar beside the picture");
            match &st.usage {
                Some(u) => self.meter(ui, st, u),
                None => {
                    ui.label("Measuring…");
                }
            }
            if let Some(p) = &st.perf {
                ui.add_space(8.0);
                self.timeline.ui(ui, p, symbols, source, open, actions);
                task_legend(ui, p, symbols);
            }
            if let Some(u) = &st.usage {
                ui.add_space(6.0);
                lines_chart(ui, u);
            }
        });
    }

    /// Pick a point in the timeline as soon as frames come (visual tests).
    pub fn pick_soon(&mut self) {
        self.timeline.pick_soon = true;
    }

    fn meter(&mut self, ui: &mut egui::Ui, st: &Status, u: &UsageInfo) {
        if st.frame != self.last_frame {
            self.last_frame = st.frame;
            let t = u.total.max(1) as f32;
            self.history.push_back((u.busy as f32 / t, u.contention as f32 / t));
            while self.history.len() > HISTORY {
                self.history.pop_front();
            }
        }
        summary(ui, u);
        ui.add_space(4.0);
        ui.label(RichText::new("Busy share of the last 3 s (contention hatched, on top)").small().weak());
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(400.0), 60.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 2.0, Color32::from_gray(25));
        let w = rect.width() / HISTORY as f32;
        for (i, (busy, cont)) in self.history.iter().enumerate() {
            let x = rect.min.x + i as f32 * w;
            let h = busy * rect.height();
            let c = cont * rect.height();
            // Busy and contention: the timeline's colours (one meaning
            // per colour in the tab).
            p.rect_filled(
                egui::Rect::from_min_max(egui::pos2(x, rect.max.y - h), egui::pos2(x + w, rect.max.y)),
                0.0,
                super::timeline::BUSY,
            );
            p.rect_filled(
                egui::Rect::from_min_max(egui::pos2(x, rect.max.y - c), egui::pos2(x + w, rect.max.y)),
                0.0,
                super::timeline::CONTENDED,
            );
        }
    }
}

fn summary(ui: &mut egui::Ui, u: &UsageInfo) {
    let t = u.total.max(1) as f32;
    let pct = |v: u32| v as f32 * 100.0 / t;
    let other = u.total.saturating_sub(u.busy + u.halted);
    egui::Grid::new("budget").show(ui, |ui| {
        let level = busy_level(u.busy as f32 / t);
        for (name, v, c, icon) in [
            ("busy", u.busy, super::timeline::BUSY, level.icon()),
            ("  of which contention", u.contention, super::timeline::CONTENDED, ""),
            ("halted (idle)", u.halted, theme::TEXT_BODY, ""),
            ("other", other, theme::TEXT_WEAK, ""),
        ] {
            ui.label(name);
            let text = if icon.is_empty() {
                RichText::new(format!("  {:5.1} %", pct(v))).monospace()
            } else {
                RichText::new(format!("{icon} {:5.1} %", pct(v))).monospace().color(level.color())
            };
            ui.label(text);
            ui.label(RichText::new(format!("{} T", crate::perf::thousands(v as u64))).monospace().weak());
            let (rect, _) = ui.allocate_exact_size(egui::vec2(150.0, 10.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 2.0, Color32::from_gray(35));
            ui.painter().rect_filled(
                egui::Rect::from_min_size(rect.min, egui::vec2(150.0 * v as f32 / t, 10.0)),
                2.0,
                c,
            );
            ui.end_row();
        }
    });
    ui.label(
        RichText::new(format!("{} T per frame, {} lines", crate::perf::thousands(u.total as u64), u.lines.len())).small().weak(),
    );
}

/// Busy T-states of each scanline, top to bottom, with the paper marked.
fn lines_chart(ui: &mut egui::Ui, u: &UsageInfo) {
    let n = u.lines.len().max(1);
    let line_t = (u.total as f32 / n as f32).max(1.0);
    ui.label(
        RichText::new("Busy T-states per scanline (frame top = interrupt; paper between the lines)").small().weak(),
    );
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width().min(400.0), n as f32), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 0.0, Color32::from_gray(20));
    for (i, &b) in u.lines.iter().enumerate() {
        let f = (b as f32 / line_t).min(1.0);
        let y = rect.min.y + i as f32 * rect.height() / n as f32;
        p.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(rect.min.x, y),
                egui::pos2(rect.min.x + f * rect.width(), y + rect.height() / n as f32),
            ),
            0.0,
            busy_color(f),
        );
    }
    let paper0 = u.first_line + zx::PAPER_Y as i32;
    for l in [paper0, paper0 + 192] {
        let y = rect.min.y + l as f32 * rect.height() / n as f32;
        p.line_segment(
            [egui::pos2(rect.min.x, y), egui::pos2(rect.max.x, y)],
            Stroke::new(1.0, Color32::from_rgb(130, 200, 255)),
        );
    }
    if let Some(pos) = resp.hover_pos() {
        let line = ((pos.y - rect.min.y) / rect.height() * n as f32) as usize;
        if let Some(b) = u.lines.get(line) {
            let row = line as i32 - paper0;
            let what = if (0..192).contains(&row) { format!("paper row {row}") } else { "border".into() };
            resp.on_hover_text(format!("line {line} ({what}): {b} of {line_t:.0} T-states busy"));
        }
    }
}

/// The always-on bar: busy T-states per line, drawn at the right edge of the
/// picture, each framebuffer row against its own scanline. `picture` is the
/// letterboxed picture in points, `crop_y`/`crop_h` the visible rows.
pub fn overlay_bar(ctx: &egui::Context, u: &UsageInfo, picture: egui::Rect, crop_y: u32, crop_h: u32) {
    let n = u.lines.len();
    if n == 0 || crop_h == 0 {
        return;
    }
    let line_t = (u.total as f32 / n as f32).max(1.0);
    let w = (picture.width() * 0.05).clamp(10.0, 40.0);
    let x1 = picture.max.x - 2.0;
    let x0 = x1 - w;
    let row_h = picture.height() / crop_h as f32;
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::unique("budget_bar")));
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(x0, picture.min.y), egui::pos2(x1, picture.max.y)),
        0.0,
        Color32::from_black_alpha(140),
    );
    for r in 0..crop_h {
        let line = r as i32 + crop_y as i32 + u.first_line;
        let Some(&b) = u.lines.get(line.rem_euclid(n as i32) as usize) else { continue };
        let f = (b as f32 / line_t).min(1.0);
        if f <= 0.0 {
            continue;
        }
        let y = picture.min.y + r as f32 * row_h;
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(x1 - f * w, y), egui::pos2(x1, y + row_h.max(1.0))),
            0.0,
            busy_color(f),
        );
    }
    let t = u.total.max(1) as f32;
    painter.text(
        egui::pos2(x0 - 4.0, picture.max.y - 4.0),
        egui::Align2::RIGHT_BOTTOM,
        format!("{} {:.0} %", busy_level(u.busy as f32 / t).icon(), u.busy as f32 * 100.0 / t),
        egui::FontId::proportional(12.0),
        busy_color(u.busy as f32 / t),
    );
}
