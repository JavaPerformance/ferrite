//! Music owns the main editing surface. The ordinary Studio docks retain their layout.
use super::{Action, Assembler, MusicStudio, Tab};
use crate::config::LayoutCfg;
use egui::{Panel, Rect, ScrollArea, Ui};

impl MusicStudio {
    pub(in crate::ui) fn inspector(&mut self, ui: &mut Ui, env: &mut super::ComposerEnv) {
        self.composer_ui(ui, env);
        ui.separator();
        ui.collapsing("Instrument", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Sample");
                ui.add(egui::DragValue::new(&mut self.tracker.sample).range(1..=31));
                if ui.button("Audition sample").clicked() {
                    self.preview_note(
                        (self.tracker.octave.clamp(1, 8) - 1) * 12,
                        self.tracker.sample,
                        self.tracker.ornament,
                    );
                }
            });
            let n = usize::from(self.tracker.sample);
            let Some(sample) = self.song.samples.get(n).and_then(Option::as_ref) else {
                ui.label("Empty sample");
                return;
            };
            let mut edited = sample.clone();
            ui.horizontal(|ui| {
                ui.label("Loop from tick");
                ui.add(
                    egui::DragValue::new(&mut edited.loop_start).range(0..=edited.ticks.len().saturating_sub(1) as u8),
                );
            });
            egui::Grid::new("music-instrument-ticks").striped(true).show(ui, |ui| {
                for label in ["Tick", "Level", "Tone", "Noise"] {
                    ui.strong(label);
                }
                ui.end_row();
                for (i, tick) in edited.ticks.iter_mut().enumerate() {
                    ui.monospace(format!("{i:02}"));
                    ui.add(egui::DragValue::new(&mut tick.volume).range(0..=15));
                    ui.checkbox(&mut tick.tone_on, "");
                    ui.checkbox(&mut tick.noise_on, "");
                    ui.end_row();
                }
            });
            if *sample != edited {
                self.checkpoint();
                self.song.samples[n] = Some(edited);
            }
        });
    }

    /// Keyboard and visual monitoring stay with the editor as the musician changes views.
    fn desk(&mut self, ui: &mut Ui, layout: &LayoutCfg) {
        let keyboard = layout.music_keyboard && self.tab != Tab::Piano;
        let signals = layout.music_signals && self.tab != Tab::Scopes;
        if !keyboard && !signals {
            return;
        }
        if ui.available_height() < 400.0 {
            ui.toggle_value(&mut self.compact_desk_open, "Music desk");
            if !self.compact_desk_open {
                return;
            }
        }
        let width = ui.available_width();
        let draw_keys = |studio: &mut Self, ui: &mut Ui| {
            ui.strong("Keyboard");
            studio.keyboard_strip(ui);
        };
        let draw_signals = |studio: &mut Self, ui: &mut Ui| {
            ui.strong("Signal monitors");
            studio.signal_strip(ui);
        };
        if !signals {
            draw_keys(self, ui);
        } else if !keyboard {
            draw_signals(self, ui);
        } else if width < 530.0 {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.compact_desk_signals, false, "Keyboard");
                ui.selectable_value(&mut self.compact_desk_signals, true, "Signal monitors");
            });
            if self.compact_desk_signals {
                self.signal_strip(ui);
            } else {
                self.keyboard_strip(ui);
            }
        } else {
            let gap = ui.spacing().item_spacing.x;
            let keyboard_width = ((width - gap) * 0.58).clamp(260.0, width - gap - 220.0);
            ui.horizontal_top(|ui| {
                let top = egui::Layout::top_down(egui::Align::Min);
                ui.allocate_ui_with_layout(egui::vec2(keyboard_width, 116.0), top, |ui| draw_keys(self, ui));
                ui.allocate_ui_with_layout(egui::vec2((width - keyboard_width - gap).max(1.0), 116.0), top, |ui| {
                    draw_signals(self, ui)
                });
            });
        }
        ui.separator();
    }

    pub(in crate::ui) fn workspace(
        &mut self,
        root: &mut Ui,
        layout: &mut LayoutCfg,
        assembler: &mut Assembler,
        actions: &mut Vec<Action>,
        mut env: super::ComposerEnv,
        detached: bool,
        help: &mut crate::ui::help::Browser,
    ) -> (Rect, Rect, bool) {
        let mut back = false;
        let mut draw = |ui: &mut Ui, layout: &mut LayoutCfg| {
            let compact = ui.available_width() < 780.0;
            ui.horizontal_wrapped(|ui| {
                ui.heading("Music Studio");
                ui.separator();
                back = ui.button("Back to Studio").on_hover_text("Return to the coding layout with your docks in place").clicked();
                crate::ui::workspace::monitor_menu(ui, &mut layout.music_preview_left, detached, actions, |ui| {
                    ui.checkbox(&mut layout.music_keyboard, "Keyboard");
                    ui.checkbox(&mut layout.music_signals, "Signal monitors");
                    ui.separator();
                });
                help.context_button(ui, self.help_task());
                if compact {
                    if ui.selectable_label(self.compact_composer, "Co-composer").clicked() {
                        self.compact_composer = !self.compact_composer;
                    }
                } else {
                    ui.toggle_value(&mut layout.music_composer, "Co-composer");
                }
            });
            ui.separator();
            let playing = self.preview.as_ref().is_some_and(|p| p.state().playing);
            self.toolbar(ui, actions, playing);
            ui.separator();
            let small = ui.available_width() < 780.0;
            if small && self.compact_composer {
                ScrollArea::vertical().id_salt("compact-composer").show(ui, |ui| self.inspector(ui, &mut env));
                return;
            }
            self.desk(ui, layout);
            if !small && layout.music_composer {
                let width = (ui.available_width() * 0.28).clamp(235.0, 345.0);
                Panel::right("music-composer-panel").exact_size(width).show(ui, |ui| {
                    ScrollArea::vertical().id_salt("composer-settings").show(ui, |ui| self.inspector(ui, &mut env));
                });
            }
            egui::CentralPanel::default_margins().show(ui, |ui| self.body(self.tab, ui, assembler, actions));
        };
        let (preview, editor, share) = crate::ui::workspace::split(
            root,
            "music-workspace",
            layout.music_preview_left,
            layout.music_editor_share,
            detached,
            |ui| draw(ui, layout),
        );
        layout.music_editor_share = share;
        (preview, editor, back)
    }
}

#[cfg(test)]
mod tests {
    use crate::config::{TabId, UiMode};
    use crate::script::Harness;

    #[test]
    fn editing_views_share_a_playable_keyboard_and_signal_monitors() {
        let mut h = Harness::new(UiMode::Studio);
        h.size = (1600.0, 1000.0);
        h.ui.open_tab(TabId::Music);
        let errors = h.run("wait 4\nexpect text \"Play keys\"\nexpect text \"Signal monitors\"\nexpect text \"Generate phrase\"\nclick \"Piano roll\"\nwait 3\nexpect text \"Play keys\"\nexpect text \"Signal monitors\"", 45);
        assert!(errors.is_empty(), "{errors:?}");
        h.ui.music.open_view("piano");
        let errors = h.run("wait 3\nexpect text \"Signal monitors\"\nexpect text \"Play keys\"", 20);
        assert!(errors.is_empty(), "{errors:?}");
        h.ui.music.open_view("scopes");
        let errors = h.run("wait 3\nexpect text \"Play keys\"\nexpect no-text \"Signal monitors\"", 20);
        assert!(errors.is_empty(), "{errors:?}");
        h.ui.music.open_view("tracker");
        h.cfg.ui.layout.music_keyboard = false;
        h.cfg.ui.layout.music_signals = false;
        let errors = h.run(
            "wait 3\nexpect no-text \"Play keys\"\nexpect no-text \"Signal monitors\"\nexpect text \"Generate phrase\"",
            20,
        );
        assert!(errors.is_empty(), "{errors:?}");
    }
}
