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

pub(super) struct KeyboardInput {
    pub chord_changed: bool,
    pub clicked_pitch: Option<u8>,
}

pub struct PianoView {
    pub clock: ClockChoice,
    /// The AY on a 48K's clock (user-set), Hz.
    pub clock48: f64,
    /// Waiting for a key to bind to this action.
    learning: Option<(KeyAction, egui::Id)>,
    // Each source holds its original pitch even if the octave changes.
    keys: Vec<(egui::Key, u8)>,
    pointer: Option<u8>,
    active: Vec<u8>,
    last_played: Vec<u8>,
    focus: Option<egui::Id>,
    last_frame: u64,
}

impl Default for PianoView {
    fn default() -> Self {
        PianoView {
            clock: ClockChoice::Spectrum128k,
            clock48: AyClock::AY48K_DEFAULT_HZ,
            learning: None,
            keys: Vec::new(),
            pointer: None,
            active: Vec::new(),
            last_played: Vec::new(),
            focus: None,
            last_frame: 0,
        }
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

    /// The piano and its tuning / mapping controls. Returns whether the sounding chord changed.
    pub fn ui(&mut self, ui: &mut egui::Ui, song: &zx_music::Song, keymap: &mut KeyMap, octave: &mut u8) -> bool {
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
        let input = self.keyboard(ui, song, keymap, octave, false);
        ui.horizontal_wrapped(|ui| {
            for (c, t) in [(2.0, "< 5 cents"), (10.0, "< 15"), (25.0, "< 35"), (50.0, "35 or more")] {
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, cents_colour(c));
                ui.label(RichText::new(t).small());
            }
            ui.label(
                RichText::new("(error from equal temperament, A-4 = 440 Hz; hover a key for its period)")
                    .small()
                    .weak(),
            );
        });
        ui.separator();
        ui.collapsing("Computer-keyboard mapping", |ui| self.keymap_ui(ui, keymap));
        input.chord_changed
    }

    pub fn notes(&self) -> &[u8] {
        &self.active
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.pointer = None;
        self.active.clear();
    }

    pub fn abandoned(&self, ctx: &egui::Context) -> bool {
        !self.active.is_empty()
            && (ctx.cumulative_frame_nr() > self.last_frame.saturating_add(1)
                || !ctx.input(|i| i.focused)
                || self.focus.is_some_and(|id| !ctx.memory(|m| m.has_focus(id))))
    }

    /// A pointer or physical keyboard controls the same three AY voices.
    pub(super) fn keyboard(
        &mut self,
        ui: &mut egui::Ui,
        song: &zx_music::Song,
        keymap: &KeyMap,
        octave: &mut u8,
        compact: bool,
    ) -> KeyboardInput {
        let clock = self.ay_clock().hz();
        let table = ToneTableVariant::select(song.tone_table, zx_music::effective_version(song));
        let tun = table_tuning(table, clock);
        let best = best_tuning(clock);
        let (lo, hi) = ay_range(clock);
        let id = ui.make_persistent_id("playable-ay-keyboard");
        self.last_frame = ui.ctx().cumulative_frame_nr();
        let mut activate = false;
        ui.horizontal_wrapped(|ui| {
            activate = ui.selectable_label(ui.memory(|m| m.has_focus(id)), "Play keys")
                .on_hover_text("Play the selected sample. An empty slot uses a plain AY tone. Esc returns the keyboard to the Spectrum.").clicked();
            ui.label("Octave");
            ui.add(egui::DragValue::new(octave).range(1..=8));
            if !self.last_played.is_empty() {
                let notes = self.last_played.iter().map(|&n| zx_music::note_name(n)).collect::<Vec<_>>().join("  ");
                let label = if self.active.is_empty() { "Last played" } else { "Playing" };
                ui.monospace(format!("{label} {notes}"));
            }
        });
        // The keyboard: 8 octaves, C-1 .. B-8.
        let avail = ui.available_width();
        let octaves = (avail / (7.0 * 14.0)).floor().clamp(1.0, 8.0) as u8;
        let first = octave.saturating_sub(1).min(8 - octaves);
        let range = first * 12..(first + octaves) * 12;
        let white_w = (avail / (octaves as f32 * 7.0)).clamp(1.0, 36.0);
        let white_h = if compact { 50.0 } else { 110.0 };
        let (_, rect) =
            ui.allocate_space(egui::vec2(white_w * octaves as f32 * 7.0, white_h + if compact { 16.0 } else { 34.0 }));
        let resp = ui.interact(rect, id, egui::Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Piano keyboard"));
        if activate || resp.is_pointer_button_down_on() || resp.clicked() {
            resp.request_focus();
        }
        let focused = resp.has_focus() && self.learning.is_none();
        self.focus = if focused { Some(id) } else { None };
        if focused {
            let events = ui.input(|i| i.events.clone());
            for event in events {
                let egui::Event::Key { key, physical_key, pressed, repeat, modifiers, .. } = event else { continue };
                let physical = physical_key.unwrap_or(key);
                if !pressed {
                    self.keys.retain(|&(k, _)| k != physical);
                    continue;
                }
                if repeat
                    || modifiers.command
                    || modifiers.alt
                    || modifiers.ctrl
                    || self.keys.iter().any(|&(k, _)| k == physical)
                {
                    continue;
                }
                let name = super::tracker::key_name(physical);
                match keymap.action(&name) {
                    Some(KeyAction::Note(_)) => {
                        if let Some(pitch) = keymap.note(&name, *octave) {
                            self.keys.push((physical, pitch));
                        }
                    }
                    Some(KeyAction::NoteOff) => self.keys.clear(),
                    Some(KeyAction::OctaveDown) => *octave = octave.saturating_sub(1).max(1),
                    Some(KeyAction::OctaveUp) => *octave = octave.saturating_add(1).min(8),
                    None => {}
                }
            }
        } else {
            self.keys.clear();
        }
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
            Some((o - first as usize) * 7 + w)
        };
        let key_rect = |n: u8| -> egui::Rect {
            match white_of(n) {
                Some(w) => egui::Rect::from_min_size(
                    rect.min + egui::vec2(w as f32 * white_w, 0.0),
                    egui::vec2(white_w, white_h),
                ),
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
            let s = n as i32 - (*octave as i32 - 1) * 12;
            if (0..36).contains(&s) {
                keymap.keys_for(KeyAction::Note(s as u8)).iter().map(|k| short_key(k)).collect()
            } else {
                Vec::new()
            }
        };
        let hover = resp.hover_pos();
        let hit = |pos| {
            // Black keys paint over white ones.
            range
                .clone()
                .filter(|&n| white_of(n).is_none())
                .chain(range.clone().filter(|&n| white_of(n).is_some()))
                .find(|&n| key_rect(n).contains(pos))
        };
        let hovered = hover.and_then(hit);
        let clicked_pitch = if resp.clicked_by(egui::PointerButton::Primary) {
            resp.interact_pointer_pos().and_then(hit)
        } else {
            None
        };
        self.pointer = if focused && resp.is_pointer_button_down_on() {
            ui.input(|i| i.pointer.interact_pos()).and_then(hit)
        } else {
            None
        };
        let mut held: Vec<u8> = Vec::with_capacity(3);
        for pitch in self.pointer.into_iter().chain(self.keys.iter().rev().map(|&(_, n)| n)) {
            if !held.contains(&pitch) {
                held.push(pitch);
                if held.len() == 3 {
                    break;
                }
            }
        }
        held.sort_unstable();
        let changed = held != self.active;
        if changed && !held.is_empty() {
            self.last_played.clone_from(&held);
        }
        self.active = held;
        for black in [false, true] {
            for n in range.clone() {
                if white_of(n).is_some() == black {
                    continue;
                }
                let r = key_rect(n);
                let t = &tun[n as usize];
                let base = if self.active.contains(&n) {
                    ui.visuals().selection.bg_fill
                } else if black {
                    Color32::from_gray(35)
                } else {
                    Color32::from_gray(235)
                };
                p.rect_filled(r.shrink(0.5), 2.0, if in_range(n) { base } else { base.gamma_multiply(0.35) });
                // Tuning bar at the bottom of the key.
                let bar = egui::Rect::from_min_max(
                    egui::pos2(r.left() + 1.5, r.bottom() - 10.0),
                    egui::pos2(r.right() - 1.5, r.bottom() - 2.0),
                );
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
            }
        }
        // Octave labels and the cents of every C and A under the keys.
        for o in first..first + octaves {
            let c = o * 12;
            let r = key_rect(c);
            p.text(
                egui::pos2(r.left() + 2.0, rect.top() + white_h + 2.0),
                egui::Align2::LEFT_TOP,
                format!("C-{}", o + 1),
                egui::FontId::monospace(10.0),
                ui.visuals().text_color(),
            );
            if compact {
                continue;
            }
            let a = &tun[(c + 9) as usize];
            p.text(
                egui::pos2(key_rect(c + 9).left(), rect.top() + white_h + 16.0),
                egui::Align2::LEFT_TOP,
                format!("A{:+.0}", a.cents),
                egui::FontId::monospace(10.0),
                cents_colour(a.cents),
            );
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
        }
        KeyboardInput { chord_changed: changed, clicked_pitch }
    }

    fn keymap_ui(&mut self, ui: &mut egui::Ui, keymap: &mut KeyMap) {
        if self.learning.is_some_and(|(_, id)| !ui.memory(|m| m.has_focus(id))) {
            self.learning = None;
        }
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
            if let Some((a, _)) = self.learning {
                ui.label(RichText::new(format!("Press a key for {a} (Esc: cancel)")).color(ui.visuals().warn_fg_color));
            }
        });
        // Learning: the next key pressed is bound.
        if let Some((a, _)) = self.learning {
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
            let mut actions: Vec<(String, KeyAction)> = (0..36u8)
                .map(|s| {
                    (
                        format!(
                            "{}{}",
                            names[(s % 12) as usize],
                            if s >= 24 {
                                "+2"
                            } else if s >= 12 {
                                "+1"
                            } else {
                                ""
                            }
                        ),
                        KeyAction::Note(s),
                    )
                })
                .collect();
            actions.push(("off".into(), KeyAction::NoteOff));
            actions.push(("oct−".into(), KeyAction::OctaveDown));
            actions.push(("oct+".into(), KeyAction::OctaveUp));
            for (i, (label, a)) in actions.iter().enumerate() {
                let keys = keymap.keys_for(*a).iter().map(|k| short_key(k)).collect::<Vec<_>>().join(" ");
                let text = format!("{label}: {}", if keys.is_empty() { "–".into() } else { keys });
                let learning = self.learning.is_some_and(|(action, _)| action == *a);
                let binding = ui
                    .selectable_label(learning, RichText::new(text).monospace().small())
                    .on_hover_text("Click, then press the key to play this note. Its old binding is replaced.");
                if binding.clicked() {
                    binding.request_focus();
                    self.learning = if learning { None } else { Some((*a, binding.id)) };
                }
                if i % 12 == 11 {
                    ui.end_row();
                }
            }
        });
    }
}

/// Start each held pitch on its own AY voice; loop an empty row to keep
/// the instrument running until the user releases the keys.
pub(super) fn chord_module(song: &zx_music::Song, notes: &[u8], sample: u8, ornament: u8) -> Result<Vec<u8>, String> {
    if !(1..=31).contains(&sample) || ornament > 15 {
        return Err("Choose a PT3 sample from 1–31 and an ornament from 0–15.".into());
    }
    let mut start = zx_music::Pattern::new(2);
    for (cell, &pitch) in start.rows[0].cells.iter_mut().zip(notes) {
        *cell = zx_music::Cell::note(pitch, sample);
        cell.ornament = Some(ornament);
    }
    let mut audition = zx_music::Song {
        order: vec![0, 1],
        loop_position: 1,
        patterns: vec![start, zx_music::Pattern::new(4)],
        speed: 1,
        tone_table: song.tone_table,
        version: song.version,
        vortex_header: song.vortex_header,
        ..Default::default()
    };
    audition.samples[usize::from(sample)] = song
        .samples
        .get(usize::from(sample))
        .cloned()
        .flatten()
        .or_else(|| Some(zx_music::Sample::constant(zx_music::SampleTick::tone(13))));
    audition.ornaments[usize::from(ornament)] = song.ornaments.get(usize::from(ornament)).cloned().flatten();
    zx_music::to_pt3(&audition).map_err(|e| e.to_string())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{TabId, UiMode},
        script::Harness,
    };

    #[test]
    fn piano_plays_the_keymap_and_returns_typing_to_the_spectrum() {
        let mut h = Harness::new(UiMode::Studio);
        h.ui.open_tab(TabId::Music);
        h.ui.music.open_view("piano");
        let before = h.ui.music.song.clone();
        let failures = h.run(
            r#"
            wait 8
            click "Play keys"
            wait 3
            key Z
            wait 8
            expect text "Last played C-4"
            expect no-spectrum-key
            click picture
            wait 3
            expect focus spectrum
            key Q
            expect spectrum-key Q
            wait 8
            expect text "Last played C-4"
        "#,
            150,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert!(h.ui.music.piano.notes().is_empty());
        assert_eq!(h.ui.music.song, before);
    }

    #[test]
    fn held_chord_produces_three_sounding_ay_voices_and_pcm_without_a_device() {
        let module = chord_module(&zx_music::Song::default(), &[36, 40, 43], 1, 0).unwrap();
        let mut player = zx_music::Pt3Player::new(&module);
        player.set_looping(true);
        let frames = player.frames(100);
        let regs = frames.last().unwrap().regs;
        assert_eq!(regs[7] & 7, 0);
        assert!(regs[8..11].iter().all(|v| v & 15 > 0));
        let period = |ch: usize| u16::from_le_bytes([regs[2 * ch], regs[2 * ch + 1]]);
        assert!(period(0) > period(1) && period(1) > period(2));
        let pcm = zx_music::render::render_frames(&frames, &Default::default());
        assert!(pcm.iter().all(|v| v.is_finite()) && pcm.iter().any(|v| v.abs() > 0.005));
    }
}
