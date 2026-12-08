//! The 48K beeper preview's converter options: zx-music's `to_beeper`
//! turns the AY song into two beeper voices (melody and bass) for the
//! Kit's b2_ engine, which plays it on an emulated 48K.

use egui::RichText;
use zx_music::beeper_music::{BeeperOptions, Choice, Fold};

#[derive(Default)]
pub struct Beeper48 {
    pub opts: BeeperOptions,
}

impl Beeper48 {
    /// The options and the last conversion's report; true if an option
    /// changed.
    pub fn ui(&mut self, ui: &mut egui::Ui, report: Option<&Result<String, String>>) -> bool {
        let before = self.opts;
        ui.label(RichText::new("48K beeper version (Kit module beep2)").strong());
        egui::Grid::new("b48-opts").num_columns(2).show(ui, |ui| {
            ui.label("Melody");
            choice(ui, "b48-melody", &mut self.opts.melody, false);
            ui.end_row();
            ui.label("Bass");
            choice(ui, "b48-bass", &mut self.opts.bass, true);
            ui.end_row();
            ui.label("Third channel");
            ui.horizontal(|ui| {
                let mut fold = self.opts.fold.is_some();
                ui.checkbox(&mut fold, "as an arpeggio")
                    .on_hover_text("Fold the channel neither voice plays into one, alternating ticks");
                if fold != self.opts.fold.is_some() {
                    self.opts.fold = fold.then(Fold::default);
                }
                if let Some(f) = &mut self.opts.fold {
                    egui::ComboBox::from_id_salt("b48-fold")
                        .selected_text(if f.into_bass { "in the bass" } else { "in the melody" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut f.into_bass, true, "in the bass");
                            ui.selectable_value(&mut f.into_bass, false, "in the melody");
                        });
                    ui.add(egui::DragValue::new(&mut f.own).range(1..=8))
                        .on_hover_text("Ticks of the voice's own note");
                    ui.label(":");
                    ui.add(egui::DragValue::new(&mut f.other).range(1..=8))
                        .on_hover_text("Ticks of the third channel's");
                }
            });
            ui.end_row();
            ui.label("Drums");
            ui.checkbox(&mut self.opts.drums, "noise and kicks as clicks");
            ui.end_row();
            ui.label("Dynamics");
            ui.add(egui::Slider::new(&mut self.opts.volume_curve, 0.3..=1.0))
                .on_hover_text("Volume becomes pulse width: 1 keeps the AY's dynamics, less brings quiet notes up");
            ui.end_row();
            ui.label("Narrowest pulse");
            ui.add(egui::DragValue::new(&mut self.opts.min_width).range(1..=64))
                .on_hover_text("For a note that sounds, in 1/256 of its period");
            ui.end_row();
        });
        if ui.button("Automatic").on_hover_text("The converter's own choices").clicked() {
            self.opts = BeeperOptions::default();
        }
        match report {
            Some(Ok(r)) => {
                ui.separator();
                ui.label(RichText::new(r.trim_end()).monospace().small());
            }
            Some(Err(e)) => {
                ui.separator();
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            None => {}
        }
        self.opts != before
    }
}

fn choice(ui: &mut egui::Ui, id: &str, c: &mut Choice, off: bool) {
    let name = |c: Choice| match c {
        Choice::Auto => "automatic".to_string(),
        Choice::Channel(n) => format!("channel {}", (b'A' + n) as char),
        Choice::Off => "none".to_string(),
    };
    egui::ComboBox::from_id_salt(id).selected_text(name(*c)).show_ui(ui, |ui| {
        let mut all = vec![Choice::Auto, Choice::Channel(0), Choice::Channel(1), Choice::Channel(2)];
        if off {
            all.push(Choice::Off);
        }
        for v in all {
            ui.selectable_value(c, v, name(v));
        }
    });
}
