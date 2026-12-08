//! The analysis views (U6.1) of the heard machine run: per-channel
//! oscilloscopes, a spectrum analyser, a spectrogram, the AY's registers
//! at the playhead (periods as notes with their cents) and the envelope
//! shape. All computed from the run's buffers (zx_music::studio and
//! zx_music::analysis): no sound device involved.

use egui::{Color32, RichText, Stroke};
use zx_music::analysis::{envelope_glyph, envelope_levels, mono, spectrogram, spectrum};
use zx_music::studio::{MachineRun, Target, channel_scopes};

use super::roll::CHAN_COLOURS;

#[derive(Default)]
pub struct Scopes {
    /// The playhead (frame of the run).
    pub frame: usize,
    /// Cached per-channel buffers and spectrogram, by the run's identity.
    key: Option<(usize, usize, u8)>,
    chans: Vec<Vec<f32>>,
    mono: Vec<f32>,
    gram: Option<egui::TextureHandle>,
}

const GRAM_N: usize = 2048;

impl Scopes {
    pub fn ui(&mut self, ui: &mut egui::Ui, run: &MachineRun, ay_hz: f64) {
        let id = (run.audio.len(), run.writes.len(), run.target as u8);
        if self.key != Some(id) {
            self.key = Some(id);
            self.chans = if run.target == Target::Beeper48k { vec![mono(&run.audio)] } else { channel_scopes(run) };
            self.mono = mono(&run.audio);
            self.gram = None;
        }
        let frames = run.writes.len().max(1);
        self.frame = self.frame.min(frames - 1);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{} · frame", run.target.name())).strong());
            ui.add(egui::Slider::new(&mut self.frame, 0..=frames - 1).suffix(&format!(" / {frames}")));
            ui.label(RichText::new(format!("{:.2} s", self.frame as f64 / 50.0)).weak());
        });
        let start = run.frame_samples.iter().take(self.frame).sum::<usize>();
        let per_frame = run.frame_samples.get(self.frame).copied().unwrap_or(960).max(1);
        let w = ui.available_width();
        // Oscilloscopes: two frames of each channel.
        ui.label(RichText::new("Channels").strong());
        let n = self.chans.len();
        let scope_w = (w - 8.0 * n as f32) / n as f32;
        ui.horizontal(|ui| {
            for (c, buf) in self.chans.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(scope_w, 90.0), egui::Sense::hover());
                let p = ui.painter_at(rect);
                p.rect_filled(rect, 3.0, Color32::from_gray(18));
                p.line_segment([rect.left_center(), rect.right_center()], Stroke::new(0.5, Color32::from_gray(60)));
                let len = (2 * per_frame).min(buf.len().saturating_sub(start));
                if len > 1 {
                    let seg = &buf[start..start + len];
                    let peak = seg.iter().fold(0.05f32, |m, &v| m.max(v.abs()));
                    let pts: Vec<egui::Pos2> = seg
                        .iter()
                        .enumerate()
                        .map(|(i, &v)| egui::pos2(rect.left() + i as f32 * rect.width() / len as f32, rect.center().y - v / peak * rect.height() * 0.45))
                        .collect();
                    p.add(egui::Shape::line(pts, Stroke::new(1.2, CHAN_COLOURS[c % 6])));
                }
                let name = if run.target == Target::Beeper48k { "beeper".to_string() } else { ["A", "B", "C", "A2", "B2", "C2"][c].to_string() };
                p.text(rect.left_top() + egui::vec2(4.0, 2.0), egui::Align2::LEFT_TOP, name, egui::FontId::proportional(12.0), CHAN_COLOURS[c % 6]);
            }
        });
        ui.columns(2, |cols| {
            self.spectrum_ui(&mut cols[0], run, start);
            self.gram_ui(&mut cols[1], run);
        });
        ui.columns(2, |cols| {
            registers(&mut cols[0], run, self.frame, ay_hz);
            envelope(&mut cols[1], run, self.frame);
        });
    }

    fn spectrum_ui(&self, ui: &mut egui::Ui, run: &MachineRun, start: usize) {
        ui.label(RichText::new("Spectrum").strong());
        let bins = spectrum(&self.mono, start, 4096);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3.0, Color32::from_gray(18));
        let rate = run.sample_rate as f64;
        let (f0, f1) = (30.0f64, 16_000.0f64);
        let x_of = |f: f64| rect.left() + ((f / f0).ln() / (f1 / f0).ln()) as f32 * rect.width();
        let y_of = |db: f32| rect.top() + (-db / 90.0).clamp(0.0, 1.0) * rect.height();
        for f in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0] {
            let x = x_of(f);
            p.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], Stroke::new(0.5, Color32::from_gray(55)));
            p.text(egui::pos2(x + 2.0, rect.bottom() - 2.0), egui::Align2::LEFT_BOTTOM, if f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{f}") }, egui::FontId::proportional(10.0), Color32::from_gray(140));
        }
        let pts: Vec<egui::Pos2> = (1..bins.len())
            .filter_map(|k| {
                let f = k as f64 * rate / 4096.0;
                (f >= f0 && f <= f1).then(|| egui::pos2(x_of(f), y_of(bins[k])))
            })
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(1.2, Color32::from_rgb(120, 200, 240))));
        p.text(rect.left_top() + egui::vec2(4.0, 2.0), egui::Align2::LEFT_TOP, "0 dB", egui::FontId::proportional(10.0), Color32::from_gray(140));
    }

    fn gram_ui(&mut self, ui: &mut egui::Ui, run: &MachineRun) {
        ui.label(RichText::new("Spectrogram").strong());
        let hop = run.frame_samples.first().copied().unwrap_or(960).max(1);
        if self.gram.is_none() {
            let cols = spectrogram(&self.mono, GRAM_N, hop);
            let h = 160usize;
            let (f0, f1) = (30.0f64, 12_000.0f64);
            let rate = run.sample_rate as f64;
            let w = cols.len().max(1);
            let mut img = egui::ColorImage::new([w, h], vec![Color32::BLACK; w * h]);
            for (x, col) in cols.iter().enumerate() {
                for y in 0..h {
                    let f = f0 * (f1 / f0).powf(1.0 - y as f64 / (h - 1) as f64);
                    let k = ((f * GRAM_N as f64 / rate).round() as usize).min(col.len().saturating_sub(1));
                    let v = ((col.get(k).copied().unwrap_or(-120.0) + 80.0) / 80.0).clamp(0.0, 1.0);
                    img.pixels[y * w + x] = heat(v);
                }
            }
            self.gram = Some(ui.ctx().load_texture("music-spectrogram", img, egui::TextureOptions::LINEAR));
        }
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.0), egui::Sense::hover());
        if let Some(t) = &self.gram {
            ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            let frames = run.writes.len().max(1);
            let x = rect.left() + self.frame as f32 / frames as f32 * rect.width();
            ui.painter().line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], Stroke::new(1.5, Color32::WHITE));
            ui.painter().text(rect.left_top() + egui::vec2(4.0, 2.0), egui::Align2::LEFT_TOP, "12 kHz", egui::FontId::proportional(10.0), Color32::WHITE);
            ui.painter().text(rect.left_bottom() + egui::vec2(4.0, -2.0), egui::Align2::LEFT_BOTTOM, "30 Hz", egui::FontId::proportional(10.0), Color32::WHITE);
        }
    }
}

/// Black - blue - red - yellow - white.
fn heat(v: f32) -> Color32 {
    let stops = [(0.0, [0, 0, 0]), (0.3, [30, 30, 140]), (0.6, [200, 40, 60]), (0.85, [250, 200, 60]), (1.0, [255, 255, 255])];
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if v <= b {
            let t = (v - a) / (b - a);
            let m = |i: usize| (ca[i] as f32 + (cb[i] as f32 - ca[i] as f32) * t) as u8;
            return Color32::from_rgb(m(0), m(1), m(2));
        }
    }
    Color32::WHITE
}

/// The AY registers at a frame (both AYs on TurboSound).
fn registers(ui: &mut egui::Ui, run: &MachineRun, frame: usize, ay_hz: f64) {
    ui.label(RichText::new("AY registers").strong());
    if run.target == Target::Beeper48k {
        ui.label(RichText::new("The beeper version has no AY.").weak());
        return;
    }
    let chips: Vec<&[u8; 16]> = if run.target == Target::TurboSound {
        vec![&run.regs[frame], &run.regs2[frame]]
    } else {
        vec![&run.regs[frame]]
    };
    for (k, r) in chips.iter().enumerate() {
        let mut lines = Vec::new();
        for c in 0..3 {
            let period = r[2 * c] as u16 | ((r[2 * c + 1] as u16 & 15) << 8);
            let vol = r[8 + c] & 15;
            let env = r[8 + c] & 16 != 0;
            let tone = r[7] & (1 << c) == 0;
            let noise = r[7] & (8 << c) == 0;
            let note = if period > 0 {
                let hz = zx_music::tuning::period_hz(period, ay_hz);
                let n = zx_music::tuning::note_of_hz(hz);
                let rn = n.round();
                if (0.0..96.0).contains(&rn) {
                    format!("{} {:+3.0}c", zx_music::note_name(rn as u8), (n - rn) * 100.0)
                } else {
                    format!("{hz:.0} Hz")
                }
            } else {
                "-".into()
            };
            lines.push(format!(
                "{}{}  R{}/{} {:4}  {:9}  vol {}{}  {}{}",
                ['A', 'B', 'C'][c],
                if k == 1 { "2" } else { " " },
                2 * c,
                2 * c + 1,
                period,
                note,
                if env { "E" } else { "" },
                if env { "".to_string() } else { format!("{vol:2}") },
                if tone { "T" } else { "·" },
                if noise { "N" } else { "·" }
            ));
        }
        lines.push(format!(
            "R6 noise {:2}  R7 mixer {:08b}  R11/12 env {:5}  R13 shape {:X}",
            r[6] & 31,
            r[7],
            r[11] as u16 | (r[12] as u16) << 8,
            r[13] & 15
        ));
        let regs: Vec<String> = r[..14].iter().map(|v| format!("{v:02X}")).collect();
        lines.push(format!("R0-13  {}", regs.join(" ")));
        ui.label(RichText::new(lines.join("\n")).monospace().size(12.0));
    }
}

/// The envelope shape in use (R13) and all sixteen.
fn envelope(ui: &mut egui::Ui, run: &MachineRun, frame: usize) {
    ui.label(RichText::new("Envelope").strong());
    if run.target == Target::Beeper48k {
        return;
    }
    let r = &run.regs[frame];
    let shape = r[13] & 15;
    let period = r[11] as u32 | (r[12] as u32) << 8;
    let used = (0..3).any(|c| r[8 + c] & 16 != 0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 70.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3.0, Color32::from_gray(18));
    let lv = envelope_levels(shape, 4);
    let pts: Vec<egui::Pos2> = lv
        .iter()
        .enumerate()
        .map(|(i, &l)| egui::pos2(rect.left() + i as f32 * rect.width() / lv.len() as f32, rect.bottom() - 4.0 - l as f32 / 31.0 * (rect.height() - 8.0)))
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.5, if used { Color32::from_rgb(200, 120, 255) } else { Color32::from_gray(120) })));
    let hz = if period > 0 && run.target.ay_hz() > 0.0 { run.target.ay_hz() / (256.0 * period as f64) } else { 0.0 };
    p.text(
        rect.left_top() + egui::vec2(4.0, 2.0),
        egui::Align2::LEFT_TOP,
        format!("shape {shape:X} {}  period {period} ({hz:.1} Hz){}", envelope_glyph(shape), if used { "" } else { "  (no channel uses it)" }),
        egui::FontId::monospace(11.0),
        Color32::WHITE,
    );
    ui.horizontal_wrapped(|ui| {
        for s in 0..16u8 {
            let t = RichText::new(format!("{s:X} {}", envelope_glyph(s))).monospace().small();
            ui.label(if s == shape { t.strong().color(Color32::from_rgb(200, 120, 255)) } else { t.weak() });
        }
    });
}
