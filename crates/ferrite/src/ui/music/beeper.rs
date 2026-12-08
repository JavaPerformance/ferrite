//! Beeper sound effects for 48K games: segments (tone with frequency and
//! duty slides, noise, pause), presets, previews rendered exactly as the Z80
//! engine plays them, and export of the engine and the effect data.

use egui::RichText;
use zx_music::beeper::{Segment, SoundEffect};

use crate::ui::Action;
use crate::ui::assembler::Assembler;

pub struct BeeperEditor {
    effects: Vec<SoundEffect>,
    selected: usize,
    with_engine: bool,
    org: u16,
    prefix: String,
    hz: f64,
    to_hz: f64,
    ms: f64,
    duty: u8,
    noise: [u8; 2],
    export: Option<(u64, Result<String, String>)>,
    status: String,
}

impl Default for BeeperEditor {
    fn default() -> Self {
        BeeperEditor {
            effects: SoundEffect::presets(),
            selected: 0,
            with_engine: true,
            org: 0x9000,
            prefix: "sfx".into(),
            hz: 880.0,
            to_hz: 220.0,
            ms: 80.0,
            duty: 128,
            noise: [1, 40],
            export: None,
            status: String::new(),
        }
    }
}

/// Hz of a tone segment's `freq` at 3.5 MHz.
fn tone_hz(freq: u16) -> f64 {
    freq as f64 * 3_500_000.0 / (65536.0 * 64.0)
}

impl BeeperEditor {
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        assembler: &mut Assembler,
        actions: &mut Vec<Action>,
        play: &mut Option<SoundEffect>,
    ) {
        egui::Panel::left("beep-list").resizable(false).exact_size(170.0).show(ui, |ui| {
            ui.label(RichText::new("Effects").strong());
            for (i, e) in self.effects.iter().enumerate() {
                let bytes = e.to_bytes().map(|b| b.len()).unwrap_or(0);
                if ui.selectable_label(i == self.selected, format!("{}  ({bytes} B)", e.name)).clicked() {
                    self.selected = i;
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("New").clicked() {
                    self.effects.push(SoundEffect::new(
                        &format!("fx{}", self.effects.len() + 1),
                        vec![Segment::tone(440.0, 50.0)],
                    ));
                    self.selected = self.effects.len() - 1;
                }
                if ui.button("Duplicate").clicked()
                    && let Some(e) = self.effects.get(self.selected).cloned()
                {
                    self.effects.push(SoundEffect { name: format!("{}_2", e.name), ..e });
                    self.selected = self.effects.len() - 1;
                }
                if ui.add_enabled(self.effects.len() > 1, egui::Button::new("Delete")).clicked() {
                    self.effects.remove(self.selected);
                    self.selected = self.selected.min(self.effects.len() - 1);
                }
                if ui.button("Presets").on_hover_text("Add the presets again").clicked() {
                    self.effects.extend(SoundEffect::presets());
                }
            });
        });
        egui::CentralPanel::default_margins().show(ui, |ui| {
            self.segments_ui(ui, play);
            ui.separator();
            self.export_ui(ui, assembler, actions);
        });
    }

    fn segments_ui(&mut self, ui: &mut egui::Ui, play: &mut Option<SoundEffect>) {
        {
            let Some(e) = self.effects.get_mut(self.selected) else { return };
            ui.horizontal(|ui| {
                ui.label("Name");
                if ui.text_edit_singleline(&mut e.name).lost_focus() {
                    e.name = zx_gfx::export::label(&e.name);
                }
                if ui.button("▶ Play").on_hover_text("As the Z80 engine plays it on a 48K").clicked() {
                    *play = Some(e.clone());
                }
            });
            let mut remove = None;
            let mut swap = None;
            egui::Grid::new("beep-segs").striped(true).spacing([6.0, 3.0]).show(ui, |ui| {
                for h in ["kind", "steps", "iterations", "parameters", ""] {
                    ui.label(RichText::new(h).small().weak());
                }
                ui.end_row();
                let n = e.segments.len();
                for (i, s) in e.segments.iter_mut().enumerate() {
                    let kind = match s {
                        Segment::Tone { .. } => "Tone",
                        Segment::Noise { .. } => "Noise",
                        Segment::Pause { .. } => "Pause",
                    };
                    let (steps, iterations) = match s {
                        Segment::Tone { steps, iterations, .. }
                        | Segment::Noise { steps, iterations, .. }
                        | Segment::Pause { steps, iterations } => (steps, iterations),
                    };
                    ui.label(kind);
                    ui.add(egui::DragValue::new(steps).range(1..=256));
                    ui.add(egui::DragValue::new(iterations).range(1..=256));
                    ui.horizontal(|ui| match s {
                        Segment::Tone { freq, freq_slide, duty, duty_slide, .. } => {
                            ui.label("freq");
                            ui.add(egui::DragValue::new(freq).range(1..=65535));
                            ui.label(RichText::new(format!("{:.0} Hz", tone_hz(*freq))).weak());
                            ui.label("slide");
                            ui.add(egui::DragValue::new(freq_slide));
                            ui.label("duty");
                            ui.add(egui::DragValue::new(duty));
                            ui.label("slide");
                            ui.add(egui::DragValue::new(duty_slide));
                        }
                        Segment::Noise { period, period_slide, .. } => {
                            ui.label("period");
                            ui.add(egui::DragValue::new(period).range(1..=256));
                            ui.label("slide");
                            ui.add(egui::DragValue::new(period_slide));
                        }
                        Segment::Pause { .. } => {}
                    });
                    ui.horizontal(|ui| {
                        if ui.add_enabled(i > 0, egui::Button::new("⬆").small()).clicked() {
                            swap = Some(i);
                        }
                        if ui.add_enabled(n > 1, egui::Button::new("✖").small()).clicked() {
                            remove = Some(i);
                        }
                    });
                    ui.end_row();
                }
            });
            if let Some(i) = remove {
                e.segments.remove(i);
            }
            if let Some(i) = swap {
                e.segments.swap(i - 1, i);
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label("Add:");
                ui.add(egui::DragValue::new(&mut self.hz).range(20.0..=10000.0).suffix(" Hz"));
                ui.label("to");
                ui.add(egui::DragValue::new(&mut self.to_hz).range(20.0..=10000.0).suffix(" Hz"));
                ui.add(egui::DragValue::new(&mut self.ms).range(1.0..=2000.0).suffix(" ms"));
                ui.label("duty");
                ui.add(egui::DragValue::new(&mut self.duty).range(1..=255));
                if ui.button("Tone").clicked() {
                    e.segments.push(Segment::tone(self.hz, self.ms));
                }
                if ui.button("Sweep").clicked() {
                    e.segments.push(Segment::sweep(self.hz, self.to_hz, self.ms, self.duty));
                }
                ui.label("noise");
                ui.add(egui::DragValue::new(&mut self.noise[0]).range(1..=255));
                ui.label("to");
                ui.add(egui::DragValue::new(&mut self.noise[1]).range(1..=255));
                if ui.button("Noise").clicked() {
                    e.segments.push(Segment::noise(self.noise[0], self.noise[1], self.ms));
                }
                if ui.button("Pause").clicked() {
                    e.segments.push(Segment::pause(self.ms));
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.with_engine, "With the Z80 engine")
                    .on_hover_text("ld hl,sfx_<name> : call beep_play (interrupts off while it plays; AF BC DE HL)");
                if self.with_engine {
                    ui.label("ORG");
                    ui.add(egui::DragValue::new(&mut self.org).hexadecimal(4, false, true).prefix("$"));
                } else {
                    ui.label("label prefix");
                    ui.add(egui::TextEdit::singleline(&mut self.prefix).desired_width(60.0));
                }
            });
        }
    }

    /// The source for all effects.
    fn export_ui(&mut self, ui: &mut egui::Ui, assembler: &mut Assembler, actions: &mut Vec<Action>) {
        let key = crate::ui::studio::hash_of(&(
            self.effects.iter().map(|e| (e.name.clone(), e.to_bytes().unwrap_or_default())).collect::<Vec<_>>(),
            self.with_engine,
            self.org,
            &self.prefix,
        ));
        if self.export.as_ref().is_none_or(|(k, _)| *k != key) {
            let r = if self.with_engine {
                zx_music::export::beeper_asm(&self.effects, Some(self.org))
            } else {
                zx_music::export::effects_asm(&self.effects, &zx_gfx::export::label(&self.prefix))
            };
            self.export = Some((key, r));
        }
        if let Some((_, r)) = &self.export {
            ui.horizontal_wrapped(|ui| match r {
                Ok(text) => {
                    ui.label(format!("All {} effects: {} lines", self.effects.len(), text.lines().count()));
                    if ui.button("📋 Copy").clicked() {
                        ui.ctx().copy_text(text.clone());
                        self.status = "Copied".into();
                    }
                    if ui.button("➡ Insert into the assembler").clicked() {
                        assembler.insert_text(text);
                        self.status = "Appended to the assembler's source".into();
                    }
                    if ui.button("💾 Save .asm…").clicked() {
                        actions.push(Action::SaveBytes { name: "sfx.asm".into(), data: text.clone().into_bytes() });
                    }
                    ui.label(RichText::new(&self.status).weak());
                }
                Err(e) => {
                    ui.label(RichText::new(e).color(ui.visuals().warn_fg_color));
                }
            });
        }
    }
}
