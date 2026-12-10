//! Graphics editing with the live Spectrum alongside the active graphics tools.
use super::{Action, Assembler, GraphicsStudio};
use crate::{
    config::LayoutCfg,
    ui::{gfx, workspace},
};
use egui::{Panel, Rect, Ui};

impl GraphicsStudio {
    pub(in crate::ui) fn workspace(
        &mut self,
        root: &mut Ui,
        layout: &mut LayoutCfg,
        detached: bool,
        assembler: &mut Assembler,
        actions: &mut Vec<Action>,
        env: &gfx::Env<'_>,
        tool_areas: &mut Vec<Rect>,
        help: &mut crate::ui::help::Browser,
    ) -> (Rect, bool) {
        let compact = root.available_width() < 860.0;
        let mut back = false;
        // Keep the header on screen even when a narrow window shows only the Spectrum.
        let header = Panel::top("graphics-workspace-header")
            .show(root, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.heading("Graphics Studio");
                    ui.separator();
                    back = ui.button("Back to Studio").on_hover_text("Return to the coding layout with your docks in place").clicked();
                    workspace::monitor_menu(ui, &mut layout.graphics_preview_left, detached, actions, |_| {});
                    help.context_button(ui, self.help_task());
                    if compact && !detached {
                        ui.toggle_value(&mut self.compact_preview, "Spectrum preview");
                    }
                });
            })
            .response
            .rect;
        tool_areas.push(header);
        let preview = if compact && !detached && self.compact_preview {
            root.available_rect_before_wrap()
        } else {
            let (preview, editor, share) = workspace::split(
                root,
                "graphics-workspace",
                layout.graphics_preview_left,
                layout.graphics_editor_share,
                detached || compact,
                |ui| self.ui_with(ui, actions, env),
            );
            layout.graphics_editor_share = share;
            tool_areas.push(editor);
            preview
        };

        // Import and export belong to the active editing task. The ordinary dock layout stays available on return.
        if self.export.open {
            let mut open = true;
            if let Some(window) = egui::Window::new(self.export.title())
                .id(egui::Id::unique("graphics-workspace-export"))
                .open(&mut open)
                .default_width(540.0)
                .vscroll(true)
                .show(root.ctx(), |ui| self.export_ui(ui, assembler, actions))
            {
                tool_areas.push(window.response.rect);
            }
            self.export.open &= open;
        }
        if self.sprites.import_open {
            let mut open = true;
            if let Some(window) = egui::Window::new("Import sprites")
                .id(egui::Id::unique("graphics-workspace-import"))
                .open(&mut open)
                .default_width(540.0)
                .vscroll(true)
                .show(root.ctx(), |ui| self.import_ui(ui, actions))
            {
                tool_areas.push(window.response.rect);
            }
            self.sprites.import_open &= open;
        }
        (preview, back)
    }
}

#[cfg(test)]
mod tests {
    use crate::config::{TabId, UiMode};
    use crate::script::Harness;

    #[test]
    fn graphics_and_music_switch_without_rearranging_the_studio_docks() {
        let mut h = Harness::new(UiMode::Studio);
        let saved = h.cfg.ui.layout.clone();
        h.ui.open_tab(TabId::Music);
        assert!(h.run("wait 3\nexpect visible music", 20).is_empty());
        h.ui.open_tab(TabId::Studio);
        let errors = h.run("wait 3\nexpect text \"Graphics Studio\"\nexpect visible studio\nexpect hidden music\nclick \"Back to Studio\"\nwait 3\nexpect visible project", 50);
        assert!(errors.is_empty(), "{errors:?}");
        let now = &h.cfg.ui.layout;
        assert!(now.workspace_tab().is_none());
        assert_eq!((&now.left, &now.right, &now.bottom), (&saved.left, &saved.right, &saved.bottom));
        h.ui.open_tab(TabId::Studio);
        h.ui.open_tab(TabId::Music);
        assert!(h.run("wait 3\nexpect visible music\nexpect hidden studio", 20).is_empty());
    }

    #[test]
    fn existing_docked_import_and_export_do_not_cover_the_workspace() {
        let mut h = Harness::new(UiMode::Studio);
        for t in [TabId::Export, TabId::SpriteImport] {
            h.ui.open_tab(t);
        }
        assert!(h.run("wait 3", 10).is_empty());
        let saved = h.cfg.ui.layout.right.clone();
        h.ui.open_tab(TabId::Studio);
        assert!(h.run("wait 3", 10).is_empty());
        assert!(!*h.ui.studio.export_open() && !*h.ui.studio.import_open());
        assert!(h.run("wait 2\nclick \"Back to Studio\"\nwait 3", 18).is_empty());
        assert!(h.cfg.ui.layout.workspace_tab().is_none());
        assert!(h.cfg.ui.layout.visible(TabId::SpriteImport));
        assert_eq!(h.cfg.ui.layout.right, saved);
    }

    #[test]
    fn preview_and_header_keep_distinct_click_targets_on_either_side() {
        let mut h = Harness::new(UiMode::Studio);
        h.ui.open_tab(TabId::Studio);
        for left in [false, true] {
            h.cfg.ui.layout.graphics_preview_left = left;
            let errors = h.run("wait 3\nclick picture\nwait 2", 30);
            assert!(errors.is_empty(), "{errors:?}");
            let picture = h.ui.central.unwrap();
            assert_eq!(picture.center().x < h.size.0 / 2.0, left);
            assert!(h.ui.focus.spectrum_has_keys(), "the live picture should own the keyboard");
            assert!(h.run("wait 2\nclick \"Graphics Studio\"\nwait 2", 30).is_empty());
            assert!(!h.ui.focus.spectrum_has_keys(), "the header belongs to the editing workspace");
        }
        h.ui.monitor_detached = true;
        assert!(h.run("wait 3", 15).is_empty());
        assert!(h.ui.central.unwrap().width() <= 1.0);
    }

    #[test]
    fn compact_graphics_toggles_the_preview_and_recovers_the_workspace() {
        let mut h = Harness::new(UiMode::Play);
        h.size = (740.0, 620.0);
        h.ui.open_tab(TabId::Studio);
        let errors = h.run("wait 4\nexpect mode studio\nexpect text \"Open picture\"\nclick \"Spectrum preview\"\nwait 3\nexpect no-text \"Open picture\"\nclick \"Spectrum preview\"\nwait 3\nexpect text \"Open picture\"\nclick \"Back to Studio\"\nwait 3\nexpect visible project", 80);
        assert!(errors.is_empty(), "{errors:?}");
    }
}
