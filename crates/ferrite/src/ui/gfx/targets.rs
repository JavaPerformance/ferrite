//! The machine target (UX.md §12.15): `switcher` (a segmented control,
//! a menu when the tab is narrow), the colour-blind preview, and
//! `Compare`: up to four models side by side at the same zoom, each with
//! its own cost line, the cells that differ from the first hatched. The
//! pictures are `zx_assets::target::derive` renders, which the zx-assets
//! tests (`tests/ula.rs`) check pixel for pixel against the emulator's
//! ULA for every model.

use egui::{Rect, RichText, pos2, vec2};
use zx_assets::Target;
use zx_assets::cost::{KitCosts, fmt_pct, fmt_thousands, item_cost};
use zx_assets::cvd::Vision;
use zx_assets::model::Item;

use super::Session;
use super::canvas::hatch;
use crate::ui::studio::{CachedTexture, hash_of};
use crate::ui::theme;

/// The target switcher: what the canvas's colours, cell grid, clash
/// overlay, checks and cost bar follow.
pub fn switcher(ui: &mut egui::Ui, s: &mut Session, narrow: bool) {
    let mut t = s.target;
    if narrow {
        egui::ComboBox::from_id_salt("gfx-target").selected_text(t.label()).width(90.0).show_ui(ui, |ui| {
            for x in Target::ALL {
                ui.selectable_value(&mut t, x, x.label()).on_hover_text(format!("{}: {}", x.name(), x.note()));
            }
        })
        .response
        .on_hover_text("The machine: colours, cells, cost (T cycles it in the canvas)");
    } else {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for x in Target::ALL {
                ui.selectable_value(&mut t, x, x.label()).on_hover_text(format!("{}: {} (T cycles the machines in the canvas)", x.name(), x.note()));
            }
        });
    }
    if t != s.target {
        s.target = t;
        s.version += 1;
    }
}

/// The colour-blind preview: the canvas, the compare view and the
/// previews as someone with that colour vision sees them.
pub fn vision(ui: &mut egui::Ui, s: &mut Session) {
    let mut v = s.vision;
    let text = if v == Vision::Normal { "👁 Vision".to_string() } else { format!("👁 {}", v.label()) };
    egui::ComboBox::from_id_salt("gfx-vision").selected_text(text).width(110.0).show_ui(ui, |ui| {
        for x in Vision::ALL {
            ui.selectable_value(&mut v, x, x.label());
        }
    })
    .response
    .on_hover_text("Colour-blind preview: check that nothing depends on colour alone (Machado et al. simulation)");
    if v != s.vision {
        s.vision = v;
        s.version += 1;
    }
}

/// Side by side machine previews.
pub struct Compare {
    pub on: bool,
    pub targets: Vec<Target>,
    tex: Vec<CachedTexture>,
}

impl Default for Compare {
    fn default() -> Compare {
        Compare { on: false, targets: vec![Target::Zx48, Target::TimexHiColour, Target::TimexHiRes, Target::UlaPlus], tex: Vec::new() }
    }
}

/// A derived picture for the compare view, and its cells' width in
/// render pixels (hi-res renders are twice as wide).
fn derived(s: &Session, img: &zx_assets::ImageItem, t: Target) -> (zx_assets::target::Derived, zx_gfx::Image) {
    let d = zx_assets::target::derive(img, t, s.style.ink_or_default(), s.style.paper_or_default(), 0);
    let pic = d.render();
    let pic = if s.vision == Vision::Normal { pic } else { zx_assets::cvd::simulate(&pic, s.vision) };
    (d, pic)
}

impl Compare {
    /// The toolbar's toggle and its machine picker.
    pub fn toggle(&mut self, ui: &mut egui::Ui) {
        ui.toggle_value(&mut self.on, "Compare").on_hover_text("The machines side by side at the same zoom, the cells that differ from the first hatched (Shift+T)");
        if self.on {
            ui.menu_button("Machines…", |ui| {
                for t in Target::ALL {
                    let mut on = self.targets.contains(&t);
                    let full = self.targets.len() >= 4 && !on;
                    if ui.add_enabled(!full, egui::Checkbox::new(&mut on, t.name())).on_disabled_hover_text("Four at most: untick one first").changed() {
                        if on {
                            self.targets.push(t);
                        } else {
                            self.targets.retain(|&x| x != t);
                        }
                        self.targets.sort_by_key(|x| Target::ALL.iter().position(|y| y == x));
                    }
                }
            })
            .response
            .on_hover_text("Which machines to compare (up to four)");
        }
    }

    /// The previews of the selected image.
    pub fn ui(&mut self, ui: &mut egui::Ui, s: &Session, zoom: f32) {
        let Some(img) = s.selected_image() else {
            ui.label(RichText::new("Compare shows images: select a frame").color(theme::TEXT_WEAK));
            return;
        };
        if self.targets.is_empty() {
            ui.label(RichText::new("No machines to compare: pick some under Machines…").color(theme::TEXT_WEAK));
            return;
        }
        while self.tex.len() < self.targets.len() {
            self.tex.push(CachedTexture::default());
        }
        let first = derived(s, img, self.targets[0]).0;
        // The same zoom for all, small enough for four in the width.
        let cols = img.width().div_ceil(8) * 8;
        let fit = ((ui.available_width() / self.targets.len() as f32 - 16.0) / cols as f32).floor().max(1.0);
        let z = zoom.min(fit).min(8.0);
        let kit = KitCosts::builtin();
        ui.horizontal_top(|ui| {
            for (k, &t) in self.targets.iter().enumerate() {
                let (d, pic) = derived(s, img, t);
                let key = hash_of(&(s.version, &img.name, t.word(), s.vision.word(), "cmp"));
                let tex = self.tex[k].get(ui.ctx(), &format!("gfx-cmp-{k}"), key, || pic.clone());
                let xs = if d.hires_ink.is_some() { 0.5 } else { 1.0 };
                ui.vertical(|ui| {
                    ui.label(RichText::new(t.label()).strong()).on_hover_text(format!("{}: {}", t.name(), t.note()));
                    let size = vec2(pic.width as f32 * z * xs, pic.height as f32 * z);
                    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter().image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                    let diff = if k == 0 { Vec::new() } else { first.differing_cells(&d) };
                    for &(c, r) in &diff {
                        let cell = Rect::from_min_size(rect.min + vec2(c as f32 * 8.0 * z, r as f32 * 8.0 * z), vec2(8.0 * z, 8.0 * z)).intersect(rect);
                        hatch(ui.painter(), cell, theme::YELLOW, (z * 2.0).max(5.0));
                    }
                    let label = format!("{}: {} cells differ from {}", t.name(), diff.len(), self.targets[0].label());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
                    let c = item_cost(&s.doc, &Item::Image(img.clone()), t, &s.style, kit);
                    let draw = c.draw.as_ref().map_or("–".to_string(), |d| format!("{} T ({})", fmt_thousands(d.hi as u64), fmt_pct(c.draw_pct().unwrap_or(0.0))));
                    let mut line = format!("{} B · draw {draw}", c.bytes);
                    if k > 0 {
                        line += &format!(" · {} ▣", diff.len());
                    }
                    ui.label(RichText::new(line).small().color(theme::TEXT_WEAK))
                        .on_hover_text(format!("Raw bytes as exported; draw cost per frame against this machine's {} T frame; ▣ cells that differ from {}", fmt_thousands(t.frame_t() as u64), self.targets[0].label()));
                });
                ui.add_space(theme::SPACE_M);
            }
        });
    }
}
