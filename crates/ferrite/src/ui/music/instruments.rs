//! Sample and ornament editors: per-tick tables with loop markers.

use egui::{Color32, RichText};
use zx_music::{Ornament, Sample, SampleTick, Song, VolumeSlide};

pub struct Instruments {
    sample: usize,
    ornament: usize,
    orn_text: String,
}

impl Default for Instruments {
    fn default() -> Self {
        Instruments { sample: 1, ornament: 1, orn_text: String::new() }
    }
}

type Preview = Option<(u8, u8, u8)>;

impl Instruments {
    pub fn samples(&mut self, ui: &mut egui::Ui, song: &mut Song, octave: u8, preview: &mut Preview) {
        if song.samples.len() < 32 {
            song.samples.resize(32, None);
        }
        egui::Panel::left("music-sample-list").resizable(false).exact_size(120.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for n in 1..32 {
                    let s = &song.samples[n];
                    let text = match s {
                        Some(s) => format!("{n:2}  {} ticks", s.ticks.len()),
                        None => format!("{n:2}  —"),
                    };
                    if ui.selectable_label(self.sample == n, RichText::new(text).monospace()).clicked() {
                        self.sample = n;
                    }
                }
            });
        });
        egui::CentralPanel::default_margins().show(ui, |ui| {
            let n = self.sample;
            let note = (octave.clamp(1, 8) - 1) * 12;
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Sample {n}")).strong());
                if ui.button("▶ Play").on_hover_text("C in the tracker's octave").clicked() {
                    *preview = Some((note, n as u8, 0));
                }
                match &song.samples[n] {
                    None => {
                        if ui.button("Create").clicked() {
                            song.samples[n] = Some(Sample::constant(SampleTick::default()));
                        }
                    }
                    Some(_) => {
                        if ui.button("Clear").on_hover_text("Remove the sample").clicked() {
                            song.samples[n] = None;
                        }
                        if ui.button("Decay").on_hover_text("A 16-tick fade from 15 to 0").clicked() {
                            let ticks =
                                (0..16).rev().map(|v| SampleTick { volume: v, ..SampleTick::default() }).collect();
                            song.samples[n] = Some(Sample { loop_start: 15, ticks });
                        }
                    }
                }
            });
            let Some(s) = song.samples[n].as_mut() else {
                ui.label(RichText::new("Empty slot.").weak());
                return;
            };
            ui.label(
                RichText::new(
                    "One tick per frame, looping from the marked tick. T N E: tone, noise, envelope on. \
                     Tone offset in period units (accumulate: keep the sum). Noise / envelope offset -16..15.",
                )
                .small()
                .weak(),
            );
            let mut remove = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 36.0).show(
                ui,
                |ui| {
                    egui::Grid::new("music-ticks").striped(true).spacing([8.0, 2.0]).show(ui, |ui| {
                        for h in ["#", "loop", "T N E", "tone", "acc", "noise/env", "acc", "volume", "slide", ""] {
                            ui.label(RichText::new(h).small().weak());
                        }
                        ui.end_row();
                        let len = s.ticks.len();
                        for i in 0..len {
                            ui.label(RichText::new(format!("{i:2}")).monospace());
                            let mut lp = s.loop_start as usize == i;
                            if ui.radio(lp, "").clicked() {
                                lp = true;
                            }
                            if lp {
                                s.loop_start = i as u8;
                            }
                            let t = &mut s.ticks[i];
                            ui.horizontal(|ui| {
                                ui.toggle_value(&mut t.tone_on, "T");
                                ui.toggle_value(&mut t.noise_on, "N");
                                ui.toggle_value(&mut t.envelope_on, "E");
                            });
                            ui.add(egui::DragValue::new(&mut t.tone).range(-4095..=4095));
                            ui.checkbox(&mut t.tone_accumulate, "");
                            ui.add(egui::DragValue::new(&mut t.offset).range(-16..=15));
                            ui.checkbox(&mut t.offset_accumulate, "");
                            ui.horizontal(|ui| {
                                ui.add(egui::DragValue::new(&mut t.volume).range(0..=15));
                                let (rect, _) = ui.allocate_exact_size(egui::vec2(60.0, 10.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
                                let mut bar = rect;
                                bar.set_width(rect.width() * t.volume as f32 / 15.0);
                                ui.painter().rect_filled(bar, 2.0, Color32::from_rgb(90, 200, 120));
                            });
                            egui::ComboBox::from_id_salt(("slide", i))
                                .width(56.0)
                                .selected_text(match t.volume_slide {
                                    VolumeSlide::None => "—",
                                    VolumeSlide::Up => "up",
                                    VolumeSlide::Down => "down",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut t.volume_slide, VolumeSlide::None, "—");
                                    ui.selectable_value(&mut t.volume_slide, VolumeSlide::Up, "up");
                                    ui.selectable_value(&mut t.volume_slide, VolumeSlide::Down, "down");
                                });
                            if ui.add_enabled(len > 1, egui::Button::new("✖").small()).clicked() {
                                remove = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                },
            );
            if let Some(i) = remove {
                s.ticks.remove(i);
                s.loop_start = s.loop_start.min(s.ticks.len() as u8 - 1);
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(s.ticks.len() < 64, egui::Button::new("+ Tick")).clicked() {
                    let last = s.ticks.last().copied().unwrap_or_default();
                    s.ticks.push(last);
                }
                ui.label(RichText::new(format!("{} of 64 ticks", s.ticks.len())).weak());
            });
        });
    }

    pub fn ornaments(&mut self, ui: &mut egui::Ui, song: &mut Song, octave: u8, sample: u8, preview: &mut Preview) {
        if song.ornaments.len() < 16 {
            song.ornaments.resize(16, None);
        }
        egui::Panel::left("music-orn-list").resizable(false).exact_size(140.0).show(ui, |ui| {
            for n in 0..16 {
                let text = match &song.ornaments[n] {
                    Some(o) => format!("{n:2}  {} steps", o.offsets.len()),
                    None if n == 0 => " 0  (none)".to_string(),
                    None => format!("{n:2}  —"),
                };
                if ui.selectable_label(self.ornament == n, RichText::new(text).monospace()).clicked() {
                    self.ornament = n;
                    self.orn_text.clear();
                }
            }
        });
        egui::CentralPanel::default_margins().show(ui, |ui| {
            let n = self.ornament;
            let note = (octave.clamp(1, 8) - 1) * 12;
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Ornament {n}")).strong());
                if ui.button("▶ Play").on_hover_text(format!("C with sample {sample}")).clicked() {
                    *preview = Some((note, sample, n as u8));
                }
                if song.ornaments[n].is_none() && ui.button("Create").clicked() {
                    song.ornaments[n] = Some(Ornament::arpeggio(&[0, 4, 7]));
                }
                if song.ornaments[n].is_some() && ui.button("Clear").clicked() {
                    song.ornaments[n] = None;
                }
            });
            ui.label(
                RichText::new("Semitones added to the note, one step per frame, looping from the marked step.")
                    .small()
                    .weak(),
            );
            ui.horizontal(|ui| {
                ui.label("Offsets");
                ui.add(egui::TextEdit::singleline(&mut self.orn_text).hint_text("0 4 7").desired_width(200.0));
                if ui.button("Set").clicked() {
                    let v: Result<Vec<i8>, _> =
                        self.orn_text.split([' ', ',']).filter(|s| !s.is_empty()).map(str::parse).collect();
                    if let Ok(v) = v
                        && !v.is_empty()
                    {
                        let v: Vec<i8> = v.into_iter().take(255).collect();
                        song.ornaments[n] = Some(Ornament::arpeggio(&v));
                    }
                }
            });
            let Some(o) = song.ornaments[n].as_mut() else { return };
            if self.orn_text.is_empty() {
                self.orn_text = o.offsets.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" ");
            }
            let mut remove = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 36.0).show(
                ui,
                |ui| {
                    egui::Grid::new("music-orn").striped(true).show(ui, |ui| {
                        for h in ["#", "loop", "offset", ""] {
                            ui.label(RichText::new(h).small().weak());
                        }
                        ui.end_row();
                        let len = o.offsets.len();
                        for i in 0..len {
                            ui.label(RichText::new(format!("{i:3}")).monospace());
                            if ui.radio(o.loop_start as usize == i, "").clicked() {
                                o.loop_start = i as u8;
                            }
                            ui.add(egui::DragValue::new(&mut o.offsets[i]).range(-96..=96));
                            if ui.add_enabled(len > 1, egui::Button::new("✖").small()).clicked() {
                                remove = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                },
            );
            if let Some(i) = remove {
                o.offsets.remove(i);
                o.loop_start = o.loop_start.min(o.offsets.len() as u8 - 1);
            }
            if ui.add_enabled(o.offsets.len() < 255, egui::Button::new("+ Step")).clicked() {
                let last = o.offsets.last().copied().unwrap_or(0);
                o.offsets.push(last);
            }
        });
    }
}
