//! Cheats tab (.pok trainers).

use std::collections::HashMap;

use egui::RichText;

use super::Action;
use crate::emu::Status;

#[derive(Default)]
pub struct CheatsState {
    /// Values typed for trainers that ask for one.
    values: HashMap<usize, u8>,
}

impl CheatsState {
    pub fn ui(&mut self, ui: &mut egui::Ui, st: &Status, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            if ui.button("Load .pok…").clicked() {
                actions.push(Action::LoadPok);
            }
            match &st.cheat_file {
                Some(f) => ui.label(RichText::new(f).weak()),
                None => ui.label(RichText::new("No cheats loaded").weak()),
            };
        });
        if st.cheats.is_empty() {
            ui.label(RichText::new("A .pok file next to the game (same name) is loaded automatically.").weak());
            return;
        }
        ui.separator();
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for (i, c) in st.cheats.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut on = c.applied;
                    if ui.checkbox(&mut on, &c.name).changed() {
                        let value = self.values.get(&i).copied().unwrap_or(0);
                        actions.push(Action::SetCheat { index: i, on, value });
                    }
                    if c.asks_value {
                        let v = self.values.entry(i).or_insert(0);
                        ui.add_enabled(!c.applied, egui::DragValue::new(v).range(0..=255))
                            .on_hover_text("Value to poke");
                    }
                });
            }
        });
    }
}
