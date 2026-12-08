//! Pictures of a graphics proposal in the designer's approval card
//! (UX.md §12.12): before and after side by side at the same zoom (the
//! after with the changed pixels outlined, drawn by `gfx_propose`), a
//! blink toggle that shows them in turn in one place, and the cost delta.

use egui::RichText;
use ferrite_ai::tools::ProposalPicture;

use crate::ui::theme;

/// A PNG as a texture, kept by egui's memory under its hash.
fn texture(ctx: &egui::Context, png: &[u8]) -> Option<egui::TextureHandle> {
    let key = egui::Id::unique(("gfx-proposal-png", crate::ui::studio::hash_of(&png)));
    if let Some(t) = ctx.memory(|m| m.data.get_temp::<egui::TextureHandle>(key)) {
        return Some(t);
    }
    let img = zx_gfx::Image::decode_png(png).ok()?;
    let t = ctx.load_texture(format!("{key:?}"), crate::imageio::to_egui(&img), egui::TextureOptions::NEAREST);
    ctx.memory_mut(|m| m.data.insert_temp(key, t.clone()));
    Some(t)
}

/// Before / after of each changed item, its note (pixels, cost delta).
pub fn proposal_pictures(ui: &mut egui::Ui, pics: &[ProposalPicture]) {
    let blink_id = ui.scope_id().with("gfx-blink");
    let mut blink = ui.ctx().data(|d| d.get_temp::<bool>(blink_id)).unwrap_or(false);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Pictures").strong());
        if ui.checkbox(&mut blink, "Blink").on_hover_text("Show before and after in turn in one place (once a second)").changed() {
            ui.ctx().data_mut(|d| d.insert_temp(blink_id, blink));
        }
    });
    // Once a second: well under three flashes a second (§12.14).
    let phase = (ui.input(|i| i.time) as u64).is_multiple_of(2);
    if blink {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
    for p in pics {
        ui.label(RichText::new(&p.label).strong());
        let (b, a) = (p.before.as_deref().and_then(|x| texture(ui.ctx(), x)), p.after.as_deref().and_then(|x| texture(ui.ctx(), x)));
        // The same zoom for both: double small pictures.
        let z = if b.as_ref().or(a.as_ref()).is_some_and(|t| t.size()[0] <= 96) { 2.0 } else { 1.0 };
        let show = |ui: &mut egui::Ui, t: &Option<egui::TextureHandle>, what: &str| match t {
            Some(t) => {
                ui.vertical(|ui| {
                    ui.label(RichText::new(what).small().color(theme::TEXT_WEAK));
                    ui.add(egui::Image::new((t.id(), t.size_vec2() * z))).on_hover_text(format!("{what}: {}", p.label));
                });
            }
            None => {
                ui.vertical(|ui| {
                    ui.label(RichText::new(what).small().color(theme::TEXT_WEAK));
                    ui.label(RichText::new(if what == "Before" { "(new)" } else { "(removed)" }).color(theme::TEXT_WEAK));
                });
            }
        };
        ui.horizontal_top(|ui| {
            if blink && b.is_some() && a.is_some() {
                if phase {
                    show(ui, &b, "Before");
                } else {
                    show(ui, &a, "After (changed pixels outlined)");
                }
            } else {
                show(ui, &b, "Before");
                ui.label("▶");
                show(ui, &a, "After (changed pixels outlined)");
            }
        });
        if !p.note.is_empty() {
            ui.label(RichText::new(&p.note).small()).on_hover_text("Changed pixels, and the cost delta: bytes, ZX0, draw T-states a frame");
        }
    }
}
