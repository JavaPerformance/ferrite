//! The on-screen piano (U6.1): the AY's range on the machine's clock and
//! each note's tuning error in cents (the song's note table on that
//! clock), and the computer-keyboard piano's key map: presets and every
//! key rebindable.

use egui::{Color32, RichText, Stroke};
use zx_music::keymap::{KeyAction, KeyMap, Preset};
use zx_music::tables::ToneTableVariant;
use zx_music::tuning::{AyClock, ay_range, best_tuning, error_range, period_hz, table_tuning};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClockChoice {
    Spectrum128k,
    Pentagon,
    Ay48k,
}

pub struct PianoView {
    pub clock: ClockChoice,
    /// The AY on a 48K's clock (user-set), Hz.
    pub clock48: f64,
    /// Waiting for a key to bind to this action.
    pub learning: Option<KeyAction>,
}

impl Default for PianoView {
    fn default() -> Self {
        PianoView { clock: ClockChoice::Spectrum128k, clock48: AyClock::AY48K_DEFAULT_HZ, learning: None }
    }
}

/// Colour for a tuning error.
pub fn cents_colour(c: f64) -> Color32 {
    let a = c.abs();
    if a < 5.0 {
        Color32::from_rgb(90, 200, 110)
    } else if a < 15.0 {
        Color32::from_rgb(200, 210, 90)
    } else if a < 35.0 {
        Color32::from_rgb(235, 160, 70)
    } else {
        Color32::from_rgb(230, 80, 70)
    }
}

impl PianoView {
    pub fn ay_clock(&self) -> AyClock {
        match self.clock {
            ClockChoice::Spectrum128k => AyClock::Spectrum128k,
            ClockChoice::Pentagon => AyClock::Pentagon,
            ClockChoice::Ay48k => AyClock::Ay48k(self.clock48),
        }
    }

    /// The piano; returns a note clicked (to preview).
    pub fn ui(&mut self, ui: &mut egui::Ui, song: &zx_music::Song, keymap: &mut KeyMap, octave: u8) -> Option<u8> {
        let mut clicked = None;
        let table = ToneTableVariant::select(song.tone_table, zx_music::effective_version(song));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("AY clock").strong());
            ui.selectable_value(&mut self.clock, ClockChoice::Spectrum128k, "128K · 1.7734 MHz");
            ui.selectable_value(&mut self.clock, ClockChoice::Pentagon, "Pentagon · 1.75 MHz");
            ui.selectable_value(&mut self.clock, ClockChoice::Ay48k, "AY on a 48K");
            if self.clock == ClockChoice::Ay48k {
                let mut mhz = self.clock48 / 1e6;
                if ui
                    .add(egui::DragValue::new(&mut mhz).range(0.5..=4.0).speed(0.001).max_decimals(4).suffix(" MHz"))
                    .on_hover_text("The interface's own clock (Ferrite's emulated 48K interface runs at 1.75 MHz)")
                    .changed()
                {
                    self.clock48 = mhz * 1e6;
                }
            }
            ui.separator();
            ui.label(format!("Note table: {}", table.name()));
        });
        let clock = self.ay_clock().hz();
        let tun = table_tuning(table, clock);
        let best = best_tuning(clock);
        let (lo, hi) = ay_range(clock);
        let (emin, emax) = error_range(&tun, 0, 95);
        let (bmin, bmax) = error_range(&best, 0, 95);
        ui.label(format!(
            "AY range on this clock: {:.1} Hz (period 4095) to {:.0} kHz (period 1): tracker notes {} to {}. \
             This table: {emin:+.1} to {emax:+.1} cents; the best periods on this clock: {bmin:+.1} to {bmax:+.1} cents.",
            period_hz(4095, clock),
            period_hz(1, clock) / 1000.0,
            zx_music::note_name(lo),
            zx_music::note_name(hi),
        ));
        // The keyboard: 8 octaves, C-1 .. B-8.
        let avail = ui.available_width();
        let white_w = ((avail - 8.0) / 56.0).clamp(10.0, 28.0);
        let white_h = 110.0;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(white_w * 56.0, white_h + 34.0), egui::Sense::click());
        let p = ui.painter_at(rect);
        let white_of = |n: u8| -> Option<usize> {
            let o = (n / 12) as usize;
            let w = match n % 12 {
                0 => 0,
                2 => 1,
                4 => 2,
                5 => 3,
                7 => 4,
                9 => 5,
                11 => 6,
                _ => return None,
            };
            Some(o * 7 + w)
        };
        let key_rect = |n: u8| -> egui::Rect {
            match white_of(n) {
                Some(w) => egui::Rect::from_min_size(rect.min + egui::vec2(w as f32 * white_w, 0.0), egui::vec2(white_w, white_h)),
                None => {
                    let left = white_of(n - 1).unwrap_or(0);
                    egui::Rect::from_min_size(
                        rect.min + egui::vec2((left as f32 + 1.0) * white_w - white_w * 0.32, 0.0),
                        egui::vec2(white_w * 0.64, white_h * 0.6),
                    )
                }
            }
        };
        let in_range = |n: u8| n >= lo && n <= hi;
        let keys_of = |n: u8| -> Vec<String> {
            if n / 12 + 1 == octave || n / 12 == octave {
                let s = n as i32 - (octave as i32 - 1) * 12;
                if (0..36).contains(&s) { keymap.keys_for(KeyAction::Note(s as u8)).iter().map(|k| short_key(k)).collect() } else { Vec::new() }
            } else {
                Vec::new()
            }
        };
        let hover = resp.hover_pos();
        let mut hovered = None;
        for black in [false, true] {
            for n in 0..96u8 {
                if white_of(n).is_some() == black {
                    continue;
                }
                let r = key_rect(n);
                let t = &tun[n as usize];
                let base = if black { Color32::from_gray(35) } else { Color32::from_gray(235) };
                p.rect_filled(r.shrink(0.5), 2.0, if in_range(n) { base } else { base.gamma_multiply(0.35) });
                // Tuning bar at the bottom of the key.
                let bar = egui::Rect::from_min_max(egui::pos2(r.left() + 1.5, r.bottom() - 10.0), egui::pos2(r.right() - 1.5, r.bottom() - 2.0));
                p.rect_filled(bar, 1.0, cents_colour(t.cents));
                p.rect_stroke(r.shrink(0.5), 2.0, Stroke::new(1.0, Color32::from_gray(60)), egui::StrokeKind::Inside);
                let ks = keys_of(n);
                if !ks.is_empty() && r.width() > 9.0 {
                    p.text(
                        r.center_bottom() - egui::vec2(0.0, 14.0),
                        egui::Align2::CENTER_BOTTOM,
                        ks.join("\n"),
                        egui::FontId::monospace(9.5),
                        if black { Color32::from_rgb(255, 220, 120) } else { Color32::from_rgb(40, 70, 160) },
                    );
                }
                if hover.is_some_and(|h| r.contains(h)) {
                    hovered = Some(n);
                }
            }
        }
        // Octave labels and the cents of every C and A under the keys.
        for o in 0..8u8 {
            let c = o * 12;
            let r = key_rect(c);
            p.text(egui::pos2(r.left() + 2.0, rect.top() + white_h + 2.0), egui::Align2::LEFT_TOP, format!("C-{}", o + 1), egui::FontId::monospace(10.0), ui.visuals().text_color());
            let a = &tun[(c + 9) as usize];
            p.text(
                egui::pos2(key_rect(c + 9).left(), rect.top() + white_h + 16.0),
                egui::Align2::LEFT_TOP,
                format!("A{:+.0}", a.cents),
                egui::FontId::monospace(10.0),
                cents_colour(a.cents),
            );
        }
        // A hover can also land on a black key drawn over a white one.
        if let Some(h) = hover {
            if let Some(n) = (0..96u8).filter(|&n| white_of(n).is_none()).find(|&n| key_rect(n).contains(h)) {
                hovered = Some(n);
            }
        }
        if let Some(n) = hovered {
            let t = &tun[n as usize];
            let b = &best[n as usize];
            let text = format!(
                "{}: period {} = {:.2} Hz, {:+.1} cents{}\nbest period on this clock: {} ({:+.1} cents)",
                zx_music::note_name(n),
                t.period,
                t.hz,
                t.cents,
                if in_range(n) { "" } else { " (outside the AY's range)" },
                b.period,
                b.cents
            );
            resp.clone().on_hover_text(text);
            if resp.clicked() {
                clicked = Some(n);
            }
        }
        ui.horizontal_wrapped(|ui| {
            for (c, t) in [(2.0, "< 5 cents"), (10.0, "< 15"), (25.0, "< 35"), (50.0, "35 or more")] {
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, cents_colour(c));
                ui.label(RichText::new(t).small());
            }
            ui.label(RichText::new("(error from equal temperament, A-4 = 440 Hz; hover a key for its period)").small().weak());
        });
        ui.separator();
        self.keymap_ui(ui, keymap);
        clicked
    }

    fn keymap_ui(&mut self, ui: &mut egui::Ui, keymap: &mut KeyMap) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Computer-keyboard piano").strong());
            egui::ComboBox::from_id_salt("music-keys-preset").selected_text(keymap.preset.name()).show_ui(ui, |ui| {
                for p in Preset::ALL {
                    if ui.selectable_label(keymap.preset == p && !keymap.edited, p.name()).clicked() {
                        *keymap = KeyMap::preset(p);
                    }
                }
            });
            if keymap.edited {
                ui.label(RichText::new("(edited)").weak());
                if ui.button("Reset").clicked() {
                    *keymap = KeyMap::preset(keymap.preset);
                }
            }
            if ui.button("📋 Copy as text").clicked() {
                ui.ctx().copy_text(keymap.to_text());
            }
            if let Some(a) = self.learning {
                ui.label(RichText::new(format!("Press a key for {a} (Esc: cancel)")).color(ui.visuals().warn_fg_color));
            }
        });
        // Learning: the next key pressed is bound.
        if let Some(a) = self.learning {
            let keys: Vec<egui::Key> = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Key { key, physical_key, pressed: true, .. } => Some(physical_key.unwrap_or(*key)),
                        _ => None,
                    })
                    .collect()
            });
            if let Some(&k) = keys.first() {
                if k != egui::Key::Escape {
                    keymap.rebind(a, &super::tracker::key_name(k));
                }
                self.learning = None;
            }
        }
        let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        egui::Grid::new("music-keys").num_columns(12).spacing([6.0, 2.0]).show(ui, |ui| {
            let mut actions: Vec<(String, KeyAction)> =
                (0..36u8).map(|s| (format!("{}{}", names[(s % 12) as usize], if s >= 24 { "+2" } else if s >= 12 { "+1" } else { "" }), KeyAction::Note(s))).collect();
            actions.push(("off".into(), KeyAction::NoteOff));
            actions.push(("oct−".into(), KeyAction::OctaveDown));
            actions.push(("oct+".into(), KeyAction::OctaveUp));
            for (i, (label, a)) in actions.iter().enumerate() {
                let keys = keymap.keys_for(*a).iter().map(|k| short_key(k)).collect::<Vec<_>>().join(" ");
                let text = format!("{label}: {}", if keys.is_empty() { "–".into() } else { keys });
                let learning = self.learning == Some(*a);
                if ui
                    .selectable_label(learning, RichText::new(text).monospace().small())
                    .on_hover_text("Click, then press the key to play this (the key's old use goes)")
                    .clicked()
                {
                    self.learning = if learning { None } else { Some(*a) };
                }
                if i % 12 == 11 {
                    ui.end_row();
                }
            }
        });
    }
}

/// A key's name as printed on the key (`Num2` -> `2`, `Comma` -> `,`).
pub fn short_key(k: &str) -> String {
    match k {
        "Comma" => ",".into(),
        "Period" => ".".into(),
        "Semicolon" => ";".into(),
        "Slash" => "/".into(),
        "Backtick" => "`".into(),
        "Minus" => "-".into(),
        "Equals" => "=".into(),
        k if k.starts_with("Num") && k.len() == 4 => k[3..].into(),
        k => k.into(),
    }
}
