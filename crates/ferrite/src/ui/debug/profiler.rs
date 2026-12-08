//! Profiler: where the T-states go, per instruction and per routine.

use egui::{Color32, RichText};

use super::super::Action;
use crate::emu::{DebugCmd, DebugSnapshot};
use crate::symbols::Symbols;

#[derive(Default)]
pub struct ProfilerView {
    on: bool,
    by_routine: bool,
}

impl ProfilerView {
    pub fn enabled(&self) -> bool {
        self.on
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot, symbols: &Symbols, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.on, "Profile");
            if ui.button("Reset").clicked() {
                actions.push(Action::Debug(DebugCmd::ResetProfile));
            }
            ui.separator();
            ui.selectable_value(&mut self.by_routine, false, "Instructions");
            ui.selectable_value(&mut self.by_routine, true, "Routines");
        });
        let Some(p) = &d.profile else {
            ui.label(RichText::new("Tick Profile to count the T-states spent at every address.").color(Color32::GRAY));
            return;
        };
        let total: u64 = p.iter().map(|&t| t as u64).sum();
        if total == 0 {
            ui.label("No samples yet.");
            return;
        }
        ui.label(
            RichText::new(format!("{total} T-states ({:.2} s of CPU time)", total as f64 / d.model.cpu_hz())).small(),
        );
        let rows: Vec<(u16, u64, String)> = if self.by_routine {
            // Group by the nearest label below (or 256-byte blocks without symbols).
            let mut groups: std::collections::HashMap<u16, u64> = std::collections::HashMap::new();
            for (a, &t) in p.iter().enumerate().filter(|(_, t)| **t > 0) {
                let key = match symbols.nearest(a as u16) {
                    Some((_, base)) => base,
                    None => (a as u16) & 0xFF00,
                };
                *groups.entry(key).or_default() += t as u64;
            }
            let mut v: Vec<_> = groups
                .into_iter()
                .map(|(a, t)| {
                    let name =
                        symbols.label(a).map(str::to_string).unwrap_or_else(|| format!("${a:04X}-${:04X}", a | 0xFF));
                    (a, t, name)
                })
                .collect();
            v.sort_by_key(|e| std::cmp::Reverse(e.1));
            v.truncate(40);
            v
        } else {
            let mut v: Vec<(u16, u64)> =
                p.iter().enumerate().filter(|(_, t)| **t > 0).map(|(a, &t)| (a as u16, t as u64)).collect();
            v.sort_by_key(|e| std::cmp::Reverse(e.1));
            v.truncate(40);
            v.into_iter()
                .map(|(a, t)| {
                    let (text, _) = super::disasm(&d.mem, a);
                    (a, t, format!("{:<16} {}", symbols.describe(a), symbols.annotate(&text)))
                })
                .collect()
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("prof").striped(true).show(ui, |ui| {
                for (a, t, text) in rows {
                    let pct = t as f64 * 100.0 / total as f64;
                    ui.label(RichText::new(format!("{pct:5.1} %")).monospace());
                    let bar = (pct / 100.0 * 120.0) as f32;
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 10.0), egui::Sense::hover());
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(rect.min, egui::vec2(bar.max(1.0), rect.height())),
                        2.0,
                        Color32::from_rgb(230, 150, 60),
                    );
                    ui.label(RichText::new(format!("${a:04X}")).monospace().color(Color32::from_rgb(130, 200, 255)));
                    ui.label(RichText::new(text).monospace());
                    ui.end_row();
                }
            });
        });
    }
}
