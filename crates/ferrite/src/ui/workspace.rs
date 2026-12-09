//! The creative workspaces share a draggable divider and the native Spectrum monitor.
use super::Action;
use egui::{Panel, Rect, Ui};

pub(super) fn monitor_menu(
    ui: &mut Ui,
    left: &mut bool,
    detached: bool,
    actions: &mut Vec<Action>,
    extra: impl FnOnce(&mut Ui),
) {
    ui.menu_button("Workspace", |ui| {
        extra(ui);
        ui.checkbox(left, "Spectrum on the left");
        if ui.button(if detached { "Dock Spectrum" } else { "Spectrum in separate window" }).clicked() {
            actions.push(Action::StudioMonitor);
            ui.close();
        }
    });
}

/// Returns the live Spectrum area, host editor area and saved divider fraction.
pub(super) fn split(
    root: &mut Ui,
    name: &str,
    left: bool,
    share: f32,
    full_editor: bool,
    draw: impl FnOnce(&mut Ui),
) -> (Rect, Rect, f32) {
    let whole = root.available_rect_before_wrap();
    if full_editor {
        egui::CentralPanel::default_margins().show(root, draw);
        return (Rect::from_min_size(whole.min, egui::vec2(1.0, 1.0)), whole, share);
    }
    let width = whole.width().max(1.0);
    let id = egui::Id::unique((name, left));
    let panel = if left { Panel::right(id) } else { Panel::left(id) };
    let editor = panel
        .resizable(true)
        .default_size(width * share.clamp(0.35, 0.9))
        .size_range(width * 0.35..=width * 0.9)
        .show(root, draw)
        .response
        .rect;
    (root.available_rect_before_wrap(), editor, (editor.width() / width).clamp(0.35, 0.9))
}
