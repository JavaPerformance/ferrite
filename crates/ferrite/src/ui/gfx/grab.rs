//! Grab from the emulator: the running machine's screen ($4000, as the
//! CPU sees it), a rectangle dragged on it (snapped to colour cells by
//! default, so the colours come across exactly), and the region added to
//! the open file as a new image with the screen's attributes (one undo
//! step). The whole screen can come in as a screen item.

use egui::{Color32, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use zx_assets::Op;
use zx_assets::model::{Item, MAX_W};

use super::{Env, Session};
use crate::ui::studio::{CachedTexture, hash_of};
use crate::ui::theme::{self, Status};

pub struct Grab {
    pub open: bool,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub snap: bool,
    pub name: String,
    drag: Option<(usize, usize)>,
    tex: CachedTexture,
    /// The screen when the panel was opened or Refresh was pressed (the
    /// picture holds still while you choose).
    frozen: Option<Vec<u8>>,
}

impl Default for Grab {
    fn default() -> Grab {
        Grab { open: false, x: 0, y: 0, w: 16, h: 16, snap: true, name: "grab".into(), drag: None, tex: CachedTexture::default(), frozen: None }
    }
}

impl Grab {
    pub fn reset(&mut self) {
        self.frozen = None;
        self.drag = None;
    }

    /// The region as chosen (snapped, within the limits).
    pub fn region(&self) -> (usize, usize, usize, usize) {
        let (x, y, w, h) = if self.snap { zx_assets::grab::snap_to_cells(self.x, self.y, self.w, self.h) } else { (self.x, self.y, self.w, self.h) };
        (x.min(255), y.min(191), w.clamp(1, MAX_W).min(256 - x.min(255)), h.clamp(1, 192 - y.min(191)))
    }

    /// Add the region to the document as a new image.
    pub fn take(&mut self, s: &mut Session, scr: &[u8]) -> Result<String, String> {
        let (x, y, w, h) = self.region();
        let name = s.doc.unique_name(self.name.trim());
        let img = zx_assets::grab::image_from_screen(&name, scr, x, y, w, h)?;
        if s.apply(&format!("Grab {name} from the emulator"), Op::Put { item: Item::Image(img), at: None }) {
            s.select(&name);
            Ok(name)
        } else {
            Err(s.status.as_ref().map(|x| x.1.clone()).unwrap_or_default())
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, s: &mut Session, env: &Env<'_>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Grab from the emulator").strong());
            if ui.button("Close").clicked() {
                self.open = false;
            }
        });
        let live = env.snapshot.map(|d| d.mem[0x4000..0x5B00].to_vec());
        if self.frozen.is_none() {
            self.frozen = live.clone();
        }
        let Some(scr) = self.frozen.clone() else {
            ui.label(theme::status_text(Status::Warn, "No picture from the machine yet: start a game (or Build & Run), then try again."));
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button("⟳ Refresh").on_hover_text("Take the machine's screen again").clicked() {
                self.frozen = live.clone();
            }
            ui.label("x");
            ui.add(egui::DragValue::new(&mut self.x).range(0..=255));
            ui.label("y");
            ui.add(egui::DragValue::new(&mut self.y).range(0..=191));
            ui.label("w");
            ui.add(egui::DragValue::new(&mut self.w).range(1..=MAX_W));
            ui.label("h");
            ui.add(egui::DragValue::new(&mut self.h).range(1..=192));
            ui.checkbox(&mut self.snap, "whole cells").on_hover_text("Snap to 8×8 colour cells: the colours come across exactly");
            ui.label("name");
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(90.0));
            let (x, y, w, h) = self.region();
            if ui.button(format!("Add {w}×{h} image")).on_hover_text("A new image in this file, with the screen's colours (one undo step)").clicked() {
                match self.take(s, &scr) {
                    Ok(n) => {
                        s.note(Status::Ok, format!("Grabbed {n} ({w}×{h} at {x},{y})"));
                        self.open = false;
                    }
                    Err(e) => s.note(Status::Error, e),
                }
            }
            if ui.button("Add the whole screen").on_hover_text("A screen item (256×192 and its attributes)").clicked() {
                let name = s.doc.unique_name("screen");
                match zx_assets::grab::screen_item(&name, &scr) {
                    Ok(it) => {
                        if s.apply("Grab the screen", Op::Put { item: Item::Screen(it), at: None }) {
                            s.select(&name);
                            self.open = false;
                        }
                    }
                    Err(e) => s.note(Status::Error, e),
                }
            }
        });
        // The screen at 2× (or what fits); drag to choose.
        let z = ((ui.available_width() / 256.0).floor().clamp(1.0, 3.0)).min(((ui.available_height() - 30.0) / 192.0).floor().max(1.0));
        let key = hash_of(&scr);
        let tex = self.tex.get(ui.ctx(), "gfx-grab", key, || {
            let screen = zx_gfx::Screen::from_scr(&scr).unwrap_or_default();
            screen.render(false)
        });
        let (rect, resp) = ui.allocate_exact_size(vec2(256.0 * z, 192.0 * z), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let at = |pos: egui::Pos2| (((pos.x - rect.left()) / z).clamp(0.0, 255.0) as usize, ((pos.y - rect.top()) / z).clamp(0.0, 191.0) as usize);
        if resp.drag_started()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            self.drag = Some(at(pos));
        }
        if let (Some((x0, y0)), Some(pos)) = (self.drag, resp.interact_pointer_pos()) {
            let (x1, y1) = at(pos);
            self.x = x0.min(x1);
            self.y = y0.min(y1);
            self.w = x0.abs_diff(x1) + 1;
            self.h = y0.abs_diff(y1) + 1;
        }
        if resp.drag_stopped() {
            self.drag = None;
        }
        let (x, y, w, h) = self.region();
        let r = Rect::from_min_size(rect.min + vec2(x as f32 * z, y as f32 * z), vec2(w as f32 * z, h as f32 * z));
        p.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
        p.rect_stroke(r, 0.0, Stroke::new(2.0, theme::YELLOW), StrokeKind::Inside);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, format!("The machine's screen: drag to choose; {w}×{h} at {x},{y}")));
        ui.label(RichText::new(format!("x {x} y {y} · {w}×{h} px · {}×{} cells", w.div_ceil(8), h.div_ceil(8))).small().color(theme::TEXT_WEAK));
    }
}
