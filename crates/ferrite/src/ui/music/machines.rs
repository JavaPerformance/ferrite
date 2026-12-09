//! The machines view (U6.1): the song run by the real Z80 player on
//! emulated machines (zx_music::studio), A/B between two of them, mute and
//! solo per channel, ABC / ACB stereo, and the meters: the player's
//! T-states per frame, the song's size (and ZX0-compressed), its bank.
//! Runs are cached by song and machine; nothing here plays sound by
//! itself (the studio's Play button sends the chosen version to the
//! sound output the user started).

use std::sync::Arc;

use egui::{Color32, RichText};
use zx::StereoMode;
use zx_music::Song;
use zx_music::studio::{MachineRun, Mute, RunOptions, Target, render_mix, run_song, run_turbosound};

use super::roll::CHAN_COLOURS;

pub struct Machines {
    pub a: Target,
    pub b: Target,
    /// Hear (and analyse) B instead of A.
    pub use_b: bool,
    pub mute: [bool; 6],
    pub solo: [bool; 6],
    pub stereo: StereoMode,
    /// Seconds of the song run (from its start).
    pub seconds: f32,
    /// TurboSound's second AY: its song (None: an echo of channel A,
    /// made from the edited song).
    pub ts_second: Option<Song>,
    /// Sample rate of the runs (the sound output's).
    pub rate: u32,
    cache: Vec<(u64, Arc<Result<MachineRun, String>>)>,
}

impl Default for Machines {
    fn default() -> Self {
        Machines {
            a: Target::Ay128k,
            b: Target::Beeper48k,
            use_b: false,
            mute: [false; 6],
            solo: [false; 6],
            stereo: StereoMode::Abc,
            seconds: 12.0,
            ts_second: None,
            rate: 48_000,
            cache: Vec::new(),
        }
    }
}

/// AY 2's part when none is loaded: channel A of the song an octave up,
/// two rows later and quieter, on AY 2's channel C (an echo).
pub fn echo_part(song: &Song) -> Song {
    let mut s = song.clone();
    for p in &mut s.patterns {
        let rows = p.rows.len();
        let src: Vec<zx_music::Cell> = p.rows.iter().map(|r| r.cells[0]).collect();
        for (i, r) in p.rows.iter_mut().enumerate() {
            r.cells = Default::default();
            r.noise = None;
            r.envelope_period = 0;
            if i >= 2 && i - 2 < rows {
                let mut c = src[i - 2];
                c.envelope = None;
                c.effect = None;
                if let zx_music::Note::On(n) = c.note {
                    c.note = zx_music::Note::On((n + 12).min(95));
                    c.volume = Some(9);
                }
                r.cells[2] = c;
            }
        }
    }
    s
}

impl Machines {
    pub fn mute_mask(&self) -> Mute {
        Mute::from_switches(&self.mute, &self.solo)
    }

    /// The target heard now.
    pub fn heard(&self) -> Target {
        if self.use_b { self.b } else { self.a }
    }

    /// The run of `song` on `target` (cached).
    pub fn run(&mut self, song: &Song, target: Target) -> Arc<Result<MachineRun, String>> {
        let frames = (self.seconds.clamp(1.0, 120.0) * 50.0) as usize;
        let second = (target == Target::TurboSound).then(|| self.ts_second.clone().unwrap_or_else(|| echo_part(song)));
        let key = crate::ui::studio::hash_of(&(
            zx_music::text::to_text(song),
            second.as_ref().map(zx_music::text::to_text),
            target as u8,
            frames,
            self.stereo as u8,
            self.rate,
        ));
        if let Some((_, r)) = self.cache.iter().find(|(k, _)| *k == key) {
            return r.clone();
        }
        let opts = RunOptions { frames, stereo: self.stereo, sample_rate: self.rate, ..RunOptions::default() };
        let r = Arc::new(match &second {
            Some(b) => run_turbosound(song, b, &opts),
            None => run_song(song, target, &opts),
        });
        self.cache.push((key, r.clone()));
        if self.cache.len() > 8 {
            self.cache.remove(0);
        }
        r
    }

    /// The heard version's audio with the mutes and stereo applied.
    pub fn mix(&mut self, song: &Song) -> Result<(Vec<f32>, u32), String> {
        let t = self.heard();
        let run = self.run(song, t);
        let run = run.as_ref().as_ref().map_err(|e| e.clone())?;
        Ok((self.mix_run(run), run.sample_rate))
    }

    pub(super) fn mix_run(&self, run: &MachineRun) -> Vec<f32> {
        if run.target == Target::Beeper48k || (self.mute_mask() == Mute::NONE && self.stereo == run.stereo) {
            run.audio.clone()
        } else {
            render_mix(run, self.mute_mask(), self.stereo)
        }
    }

    /// The view. Returns what the toolbar asked: play the heard version,
    /// export it as WAV, fold TurboSound to the editor.
    pub fn ui(&mut self, ui: &mut egui::Ui, song: &Song) -> MachinesOut {
        let mut out = MachinesOut::default();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("A").strong());
            target_combo(ui, "mach-a", &mut self.a);
            ui.label(RichText::new("B").strong());
            target_combo(ui, "mach-b", &mut self.b);
            ui.separator();
            ui.label("Hear");
            ui.selectable_value(&mut self.use_b, false, "A");
            ui.selectable_value(&mut self.use_b, true, "B");
            if ui.button("▶ Play").on_hover_text("The heard version, with the mutes and stereo below").clicked() {
                out.play = true;
            }
            if ui.button("💾 WAV…").on_hover_text("The heard version as the emulator rendered it").clicked() {
                out.wav = true;
            }
            ui.separator();
            ui.label("Stereo");
            ui.selectable_value(&mut self.stereo, StereoMode::Abc, "ABC");
            ui.selectable_value(&mut self.stereo, StereoMode::Acb, "ACB");
            ui.selectable_value(&mut self.stereo, StereoMode::Mono, "Mono");
            ui.separator();
            ui.label("Length");
            ui.add(egui::DragValue::new(&mut self.seconds).range(1.0..=120.0).suffix(" s"));
        });
        let ts = self.a == Target::TurboSound || self.b == Target::TurboSound;
        ui.horizontal_wrapped(|ui| {
            ui.label("Channels");
            let n = if ts { 6 } else { 3 };
            for c in 0..n {
                let name = ["A", "B", "C", "A2", "B2", "C2"][c];
                ui.label(RichText::new(name).color(CHAN_COLOURS[c]).strong());
                ui.toggle_value(&mut self.mute[c], "M").on_hover_text(format!("Mute {name}"));
                ui.toggle_value(&mut self.solo[c], "S").on_hover_text(format!("Solo {name}"));
                ui.add_space(6.0);
            }
            if ts {
                ui.separator();
                ui.label(
                    RichText::new(if self.ts_second.is_some() { "AY 2: the loaded part" } else { "AY 2: an echo of A (no part loaded)" })
                        .weak(),
                );
                if ui.button("Fold 6 → 3 into the editor").on_hover_text("TurboSound's two AYs folded onto one: AY 2's notes take AY 1's silent channels").clicked() {
                    out.fold = Some(self.ts_second.clone().unwrap_or_else(|| echo_part(song)));
                }
            }
        });
        ui.separator();
        let ra = self.run(song, self.a);
        let rb = self.run(song, self.b);
        ui.columns(2, |cols| {
            for (k, (ui, r)) in cols.iter_mut().zip([&ra, &rb]).enumerate() {
                let heard = (k == 1) == self.use_b;
                let t = if k == 0 { self.a } else { self.b };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} · {}", ["A", "B"][k], t.name())).strong().size(15.0));
                    if heard {
                        ui.label(RichText::new("heard").color(Color32::from_rgb(110, 205, 120)));
                    }
                });
                match r.as_ref() {
                    Ok(run) => meters(ui, run, k),
                    Err(e) => {
                        ui.label(RichText::new(e).color(ui.visuals().warn_fg_color));
                    }
                }
            }
        });
        out
    }
}

#[derive(Default)]
pub struct MachinesOut {
    pub play: bool,
    pub wav: bool,
    pub fold: Option<Song>,
}

fn target_combo(ui: &mut egui::Ui, id: &str, t: &mut Target) {
    egui::ComboBox::from_id_salt(id).selected_text(t.name()).show_ui(ui, |ui| {
        for x in Target::ALL {
            ui.selectable_value(t, x, x.name());
        }
    });
}

/// The meters of one run.
fn meters(ui: &mut egui::Ui, run: &MachineRun, k: usize) {
    let (min, avg, max) = run.cost();
    let frame = run.frame_tstates as f64;
    egui::Grid::new(("mach-meters", k)).num_columns(2).striped(true).show(ui, |ui| {
        ui.label("Machine");
        ui.label(format!(
            "{} · {} T a frame{}",
            run.model.name(),
            run.frame_tstates,
            if run.target.ay_hz() > 0.0 { format!(" · AY {:.4} MHz", run.target.ay_hz() / 1e6) } else { String::new() }
        ));
        ui.end_row();
        ui.label("Player T-states");
        if run.target == zx_music::studio::Target::Beeper48k {
            ui.label("the whole frame: b2_play takes the CPU (interrupts off)");
        } else {
            ui.label(format!(
                "min {min} · avg {avg} · max {max} ({:.1}% / {:.1}% / {:.1}% of a frame)",
                min as f64 * 100.0 / frame,
                avg as f64 * 100.0 / frame,
                max as f64 * 100.0 / frame
            ));
        }
        ui.end_row();
        if run.target != zx_music::studio::Target::Beeper48k {
            ui.label("Init");
            ui.label(format!("{} T once (pt3_init)", run.init_tstates));
            ui.end_row();
        }
        ui.label("Song");
        ui.label(format!(
            "{} bytes · ZX0 {} bytes ({:.0}%)",
            run.song_bytes,
            run.song_zx0_bytes,
            run.song_zx0_bytes as f64 * 100.0 / run.song_bytes.max(1) as f64
        ));
        ui.end_row();
        ui.label("Player");
        ui.label(format!("{} bytes code + {} bytes variables", run.player_bytes, run.vars_bytes));
        ui.end_row();
        ui.label("Bank");
        ui.label(run.bank());
        ui.end_row();
    });
    // T-states over the frames.
    if run.target != zx_music::studio::Target::Beeper48k && !run.tstates.is_empty() {
        let h = 70.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        let top = (max as f32 * 1.15).max(1.0);
        let n = run.tstates.len();
        let pts: Vec<egui::Pos2> = run
            .tstates
            .iter()
            .enumerate()
            .map(|(i, &t)| egui::pos2(rect.left() + i as f32 * rect.width() / n as f32, rect.bottom() - t as f32 / top * h))
            .collect();
        p.add(egui::Shape::line(pts, egui::Stroke::new(1.0, CHAN_COLOURS[2 + k])));
        let y = rect.bottom() - avg as f32 / top * h;
        p.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], egui::Stroke::new(1.0, ui.visuals().weak_text_color()));
        p.text(rect.left_top() + egui::vec2(3.0, 2.0), egui::Align2::LEFT_TOP, format!("T-states a frame, {n} frames (max {max})"), egui::FontId::proportional(11.0), ui.visuals().text_color());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The machines view's runs: cached, meters filled, A/B and mutes
    /// reaching the heard audio, TurboSound with the echo part.
    #[test]
    fn runs_meters_and_mutes() {
        let song = zx_music::demo_song();
        let mut m = Machines { seconds: 2.0, ..Machines::default() };
        let r = m.run(&song, Target::Ay128k);
        let run = r.as_ref().as_ref().unwrap();
        assert_eq!(run.tstates.len(), 100);
        let (min, avg, max) = run.cost();
        assert!(min > 1000 && avg >= min && max >= avg);
        assert!(run.song_zx0_bytes < run.song_bytes && run.bank().contains("bank"));
        assert!(Arc::ptr_eq(&r, &m.run(&song, Target::Ay128k)), "cached");
        let (all, _) = m.mix(&song).unwrap();
        assert_eq!(all, run.audio, "nothing muted: the machine's audio");
        m.mute = [true; 6];
        let (silent, _) = m.mix(&song).unwrap();
        assert!(silent.iter().all(|&v| v == 0.0));
        m.mute = [false; 6];
        m.use_b = true;
        assert_eq!(m.heard(), Target::Beeper48k);
        assert!(m.mix(&song).unwrap().0.iter().any(|&v| v != 0.0));
        let ts = m.run(&song, Target::TurboSound);
        let ts = ts.as_ref().as_ref().unwrap();
        assert!(ts.regs2.iter().any(|r| r[10] & 15 > 0), "AY 2 plays the echo");
        assert!(echo_part(&song).validate().is_empty());
    }
}
