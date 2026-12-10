//! The analysis views (U6.1) of the heard machine run: per-channel
//! oscilloscopes, a spectrum analyser, a spectrogram, the AY's registers
//! at the playhead (periods as notes with their cents) and the envelope
//! shape. All computed from the run's buffers (zx_music::studio and
//! zx_music::analysis): no sound device involved.

use egui::{Color32, RichText, Stroke};
use std::sync::{Arc, Weak};
use zx_music::analysis::{envelope_glyph, envelope_levels, mono, peak_hz, spectrogram, spectrum};
use zx_music::studio::{MachineRun, Mute, Target, channel_scopes, render_mix};

use super::roll::CHAN_COLOURS;

pub struct Scopes {
    /// The playhead (frame of the run).
    pub frame: usize,
    pub(super) follow_playback: bool,
    frame_starts: Vec<usize>,
    /// Cached per-channel buffers and spectrogram, by the run's identity.
    run: Weak<Result<MachineRun, String>>,
    mute: Mute,
    spectrum_frame: Option<usize>,
    spectrum_bins: Vec<f32>,
    live_serial: u64,
    live_samples: Vec<f32>,
    live_bins: Vec<f32>,
    chans: Vec<Vec<f32>>,
    mono: Vec<f32>,
    gram: Option<egui::TextureHandle>,
}

impl Default for Scopes {
    fn default() -> Self {
        Self {
            frame: 0,
            follow_playback: true,
            frame_starts: Vec::new(),
            run: Weak::new(),
            mute: Mute::NONE,
            spectrum_frame: None,
            spectrum_bins: Vec::new(),
            live_serial: 0,
            live_samples: Vec::new(),
            live_bins: Vec::new(),
            chans: Vec::new(),
            mono: Vec::new(),
            gram: None,
        }
    }
}

const GRAM_N: usize = 2048;

impl Scopes {
    fn prepare(&mut self, cached: &Arc<Result<MachineRun, String>>, run: &MachineRun, mute: Mute) {
        let key = Arc::downgrade(cached);
        let changed = !self.run.ptr_eq(&key);
        if changed {
            self.run = key;
            self.frame_starts.clear();
            let mut start = 0;
            for &len in &run.frame_samples {
                self.frame_starts.push(start);
                start += len;
            }
            self.chans = if run.target == Target::Beeper48k { vec![mono(&run.audio)] } else { channel_scopes(run) };
        }
        if changed || self.mute != mute {
            self.mute = mute;
            self.mono = if mute == Mute::NONE || run.target == Target::Beeper48k {
                mono(&run.audio)
            } else {
                mono(&render_mix(run, mute, run.stereo))
            };
            self.gram = None;
            self.spectrum_frame = None;
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        cached: &Arc<Result<MachineRun, String>>,
        run: &MachineRun,
        mute: Mute,
        playing_frame: Option<usize>,
    ) {
        self.prepare(cached, run, mute);
        let frames = self.frame_starts.len();
        if frames == 0 {
            ui.label("No frames recorded");
            return;
        }
        self.frame = self.frame.min(frames - 1);
        let playing_frame = playing_frame.filter(|&frame| frame < frames);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.follow_playback, "Follow playback")
                .on_hover_text("Show the playing frame. Drag the slider or spectrogram to inspect a frame.");
            if self.follow_playback && let Some(frame) = playing_frame {
                self.frame = frame;
            }
            ui.label(RichText::new(format!("{} · frame", run.target.name())).strong());
            let slider = ui.add(egui::Slider::new(&mut self.frame, 0..=frames - 1).suffix(format!(" / {frames}")));
            if playing_frame.is_some() && (slider.changed() || slider.dragged()) {
                self.follow_playback = false;
            }
            let seconds = self.frame_starts[self.frame] as f64 / run.sample_rate.max(1) as f64;
            ui.label(RichText::new(format!("{seconds:.2} s")).weak());
        });
        let start = self.frame_starts[self.frame];
        let per_frame = run.frame_samples.get(self.frame).copied().unwrap_or(960).max(1);
        let w = ui.available_width();
        // Oscilloscopes: two frames of each channel.
        ui.label(RichText::new("Oscilloscopes").strong());
        let n = self.chans.len();
        let scope_w = (w - 8.0 * n as f32) / n as f32;
        ui.horizontal(|ui| {
            for (c, buf) in self.chans.iter().enumerate() {
                let muted = run.target != Target::Beeper48k && mute.muted(c);
                let label = if run.target == Target::Beeper48k { "beeper" } else { ["A", "B", "C", "A2", "B2", "C2"][c] };
                let label = if muted { format!("{label} · muted") } else { label.to_owned() };
                let len = (2 * per_frame).min(buf.len().saturating_sub(start));
                let samples = if muted { &[] } else { buf.get(start..start + len).unwrap_or_default() };
                waveform(ui, scope_w, &label, CHAN_COLOURS[c % 6], samples);
            }
        });
        if self.spectrum_frame != Some(self.frame) {
            self.spectrum_bins = spectrum(&self.mono, start, 4096);
            self.spectrum_frame = Some(self.frame);
        }
        let compact = w < 560.0;
        let inspected = if compact {
            spectrum_plot(ui, &self.spectrum_bins, run.sample_rate);
            self.gram_ui(ui, run)
        } else {
            ui.columns(2, |cols| {
                spectrum_plot(&mut cols[0], &self.spectrum_bins, run.sample_rate);
                self.gram_ui(&mut cols[1], run)
            })
        };
        let mut chips = [[0; 16]; 2];
        let chip_count = if run.target == Target::Beeper48k { 0 } else if run.target == Target::TurboSound { 2 } else { 1 };
        if chip_count > 0 {
            chips[0] = run.regs[self.frame];
        }
        if chip_count == 2 {
            chips[1] = run.regs2[self.frame];
        }
        let chips = &chips[..chip_count];
        if compact {
            registers(ui, run.target.ay_hz(), chips);
            envelope(ui, run.target.ay_hz(), chips.first());
        } else {
            ui.columns(2, |cols| {
                registers(&mut cols[0], run.target.ay_hz(), chips);
                envelope(&mut cols[1], run.target.ay_hz(), chips.first());
            });
        }
        if let Some(frame) = inspected {
            // Show the same instant in every panel; paint the new frame together on the next pass.
            if playing_frame.is_some() {
                self.follow_playback = false;
            }
            if self.frame != frame {
                self.frame = frame;
                ui.ctx().request_repaint();
            }
        }
    }

    fn gram_ui(&mut self, ui: &mut egui::Ui, run: &MachineRun) -> Option<usize> {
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
        let (rect, interaction) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.0), egui::Sense::click_and_drag());
        interaction.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Spectrogram timeline"));
        let last = self.frame_starts.len() - 1;
        let inspected = interaction.interact_pointer_pos().map(|pos| {
            let fraction = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
            (fraction * last as f32).round() as usize
        });
        interaction.on_hover_text("Click or drag to inspect this point in the recording.");
        if let Some(t) = &self.gram {
            ui.painter().image(
                t.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            let x = rect.left() + 1.0 + self.frame as f32 / last.max(1) as f32 * (rect.width() - 2.0).max(0.0);
            // A dark outline keeps the playhead legible across both quiet and bright bands.
            ui.painter().vline(x, rect.y_range(), Stroke::new(3.0, Color32::BLACK));
            ui.painter().vline(x, rect.y_range(), Stroke::new(1.5, Color32::WHITE));
            ui.painter().text(
                rect.left_top() + egui::vec2(4.0, 2.0),
                egui::Align2::LEFT_TOP,
                "12 kHz",
                egui::FontId::proportional(10.0),
                Color32::WHITE,
            );
            ui.painter().text(
                rect.left_bottom() + egui::vec2(4.0, -2.0),
                egui::Align2::LEFT_BOTTOM,
                "30 Hz",
                egui::FontId::proportional(10.0),
                Color32::WHITE,
            );
        }
        inspected
    }
}

/// Draw a channel or mixed-audio oscilloscope.
pub(super) fn waveform(ui: &mut egui::Ui, width: f32, label: &str, colour: Color32, samples: &[f32]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width.max(1.0), 90.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3.0, Color32::from_gray(18));
    p.line_segment([rect.left_center(), rect.right_center()], Stroke::new(0.5, Color32::from_gray(60)));
    if samples.len() > 1 {
        let peak = samples.iter().fold(0.05f32, |m, &v| m.max(v.abs()));
        let pts = samples.iter().enumerate().map(|(i, &v)| {
            egui::pos2(
                rect.left() + i as f32 * rect.width() / (samples.len() - 1) as f32,
                rect.center().y - v / peak * rect.height() * 0.45,
            )
        }).collect();
        p.add(egui::Shape::line(pts, Stroke::new(1.2, colour)));
    }
    p.text(rect.left_top() + egui::vec2(4.0, 2.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(12.0), colour);
}

pub(super) fn spectrum_plot(ui: &mut egui::Ui, bins: &[f32], rate: u32) {
    ui.label(RichText::new("Spectrum").strong());
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3.0, Color32::from_gray(18));
    let fft_len = (bins.len() * 2).max(1) as f64;
    let sample_rate = rate as f64;
    let (f0, f1) = (30.0f64, (sample_rate / 2.0).clamp(31.0, 16_000.0));
    let x_of = |f: f64| rect.left() + ((f / f0).ln() / (f1 / f0).ln()) as f32 * rect.width();
    let y_of = |db: f32| rect.top() + (-db / 90.0).clamp(0.0, 1.0) * rect.height();
    for f in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0] {
        if f > f1 { continue }
        let x = x_of(f);
        p.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            Stroke::new(0.5, Color32::from_gray(55)),
        );
        p.text(
            egui::pos2(x + 2.0, rect.bottom() - 2.0),
            egui::Align2::LEFT_BOTTOM,
            if f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{f}") },
            egui::FontId::proportional(10.0),
            Color32::from_gray(140),
        );
    }
    let pts: Vec<egui::Pos2> = (1..bins.len())
        .filter_map(|k| {
            let f = k as f64 * sample_rate / fft_len;
            (f >= f0 && f <= f1).then(|| egui::pos2(x_of(f), y_of(bins[k])))
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.2, Color32::from_rgb(120, 200, 240))));
    let label = dominant(bins, rate).map_or_else(|| "Silence".into(), |hz| format!("Peak {hz:.0} Hz"));
    p.text(
        rect.right_top() - egui::vec2(4.0, -2.0),
        egui::Align2::RIGHT_TOP,
        label,
        egui::FontId::monospace(11.0),
        Color32::LIGHT_GRAY,
    );
    p.text(
        rect.left_top() + egui::vec2(4.0, 2.0),
        egui::Align2::LEFT_TOP,
        "0 dBFS",
        egui::FontId::proportional(10.0),
        Color32::from_gray(140),
    );
}

impl super::MusicStudio {
    /// The recent audio queued by the audition worker. Editing never triggers an emulator run.
    pub(in crate::ui) fn signal_strip(&mut self, ui: &mut egui::Ui) {
        let scopes = &mut self.scopes;
        if let Some(preview) = &self.preview {
            if let Some((serial, samples)) = preview.monitor_since(scopes.live_serial) {
                scopes.live_serial = serial;
                scopes.live_bins = if samples.is_empty() { Vec::new() } else { spectrum(&samples, 0, 2048) };
                scopes.live_samples = samples;
            }
        } else {
            scopes.live_serial = 0;
            scopes.live_bins.clear();
            scopes.live_samples.clear();
        }
        ui.columns(2, |cols| {
            let paint = |ui: &mut egui::Ui, name: &str| {
                ui.strong(name);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 45.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, Color32::from_gray(18));
                rect
            };
            let r = paint(&mut cols[0], "Oscilloscope");
            let p = cols[0].painter_at(r);
            p.hline(r.x_range(), r.center().y, Stroke::new(1.0, Color32::from_gray(63)));
            // Draw min/max per pixel so a narrow pulse survives downsampling.
            let samples = &scopes.live_samples;
            let width = r.width().max(1.0).ceil() as usize;
            let bucket = samples.len().div_ceil(width).max(1);
            for (i, slice) in samples.chunks(bucket).enumerate() {
                let (lo, hi) = slice.iter().fold((1.0f32, -1.0f32), |(lo, hi), &x| (lo.min(x), hi.max(x)));
                let dx = (i * bucket) as f32 / samples.len() as f32 * r.width();
                let y = |v: f32| r.center().y - v.clamp(-1.0, 1.0) * r.height() * 0.46;
                p.vline(r.left() + dx, y(hi)..=y(lo).max(y(hi) + 0.7), Stroke::new(1.3, CHAN_COLOURS[1]));
            }
            let r = paint(&mut cols[1], "Spectrum");
            let bins = &scopes.live_bins;
            let p = cols[1].painter_at(r);
            let lo = 30.0f64;
            let hi = 16_000.0f64.min(self.rate as f64 / 2.0).max(lo + 1.);
            let points = bins
                .iter()
                .enumerate()
                .filter_map(|(i, db)| {
                    let hz = i as f64 * self.rate as f64 / 2048.;
                    (lo..=hi).contains(&hz).then(|| {
                        egui::pos2(
                            r.left() + r.width() * ((hz / lo).ln() / (hi / lo).ln()) as f32,
                            r.bottom() - r.height() * ((db + 90.0) / 90.0).clamp(0.0, 1.0),
                        )
                    })
                })
                .collect::<Vec<_>>();
            if points.len() > 1 {
                p.add(egui::Shape::line(points, Stroke::new(1.2, CHAN_COLOURS[2])));
            }
            if let Some(hz) = dominant(bins, self.rate) {
                p.text(
                    r.right_top() - egui::vec2(2., -2.),
                    egui::Align2::RIGHT_TOP,
                    format!("{hz:.0} Hz"),
                    egui::FontId::monospace(10.),
                    Color32::LIGHT_GRAY,
                );
            } else if samples.is_empty() {
                p.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    "Idle",
                    egui::FontId::proportional(11.),
                    Color32::LIGHT_GRAY,
                );
            }
        });
    }
}

fn dominant(bins: &[f32], rate: u32) -> Option<f64> {
    // Silence has no meaningful peak. Exclude DC and values below the graph floor.
    let n = bins.len() * 2;
    let hi = (f64::from(rate) / 2.0).min(16_000.);
    if n == 0
        || !(1..bins.len()).any(|k| (30.0..=hi).contains(&(k as f64 * f64::from(rate) / n as f64)) && bins[k] > -90.)
    {
        return None;
    }
    Some(peak_hz(bins, rate, 30., hi))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scopes_follow_playback_scrub_and_rejoin_at_the_playing_frame() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let opts = zx_music::studio::RunOptions { frames: 20, sample_rate: 16_000, ..Default::default() };
        let cached = Arc::new(zx_music::studio::run_song(&zx_music::demo_song(), Target::Ay128k, &opts));
        let run = cached.as_ref().as_ref().unwrap();
        let mut scopes = Scopes::default();
        let paint = |scopes: &mut Scopes, playing_frame, events| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 760.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| scopes.ui(ui, &cached, run, Mute::NONE, playing_frame));
            output.textures_delta.clear();
            output
        };
        let output = paint(&mut scopes, Some(3), vec![]);
        assert_eq!(scopes.spectrum_frame, Some(3));
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        let centre = |label: &str| {
            let bounds = nodes.iter().find(|(_, n)| n.label() == Some(label)).unwrap().1.bounds().unwrap();
            egui::pos2(((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32)
        };
        let click = |scopes: &mut Scopes, pos, frame| {
            for pressed in [true, false] {
                paint(scopes, Some(frame), vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
                }]);
            }
        };

        let first_gram = scopes.gram.as_ref().unwrap().id();
        paint(&mut scopes, Some(16), vec![]);
        assert_eq!((scopes.frame, scopes.spectrum_frame), (16, Some(16)));
        let slider = nodes.iter().find(|(_, n)| n.role() == egui::Role::Slider).unwrap().1.bounds().unwrap();
        let near_start = egui::pos2((slider.x0 + 8.0) as f32, ((slider.y0 + slider.y1) * 0.5) as f32);
        click(&mut scopes, near_start, 17);
        assert!(!scopes.follow_playback && scopes.frame < 8);
        click(&mut scopes, centre("Follow playback"), 17);
        assert_eq!(scopes.frame, 17);
        click(&mut scopes, centre("Spectrogram timeline"), 17);
        assert!(!scopes.follow_playback);
        let held = scopes.frame;
        assert!((7..=13).contains(&held));
        paint(&mut scopes, Some(19), vec![]);
        assert_eq!((scopes.frame, scopes.spectrum_frame), (held, Some(held)));
        click(&mut scopes, centre("Follow playback"), 18);
        assert!(scopes.follow_playback);
        assert_eq!(scopes.spectrum_frame, Some(18));
        paint(&mut scopes, Some(1), vec![]); // The song loops.
        paint(&mut scopes, None, vec![]); // Stop holds the last frame.
        assert_eq!(scopes.frame, 1);
        assert_eq!(scopes.gram.as_ref().unwrap().id(), first_gram);
    }

    #[test]
    fn changing_an_equal_length_recording_refreshes_waveform_spectrum_and_spectrogram() {
        let opts = zx_music::studio::RunOptions { frames: 8, sample_rate: 48_000, ..Default::default() };
        let mut run = zx_music::studio::run_song(&zx_music::demo_song(), Target::Beeper48k, &opts).unwrap();
        let mut scopes = Scopes::default();
        for frequency in [1000., 440., 0.] {
            for (i, pair) in run.audio.chunks_exact_mut(2).enumerate() {
                let wave = 0.5 * (i as f32 * std::f32::consts::TAU * frequency / opts.sample_rate as f32).sin();
                pair.fill(wave);
            }
            let cached = Arc::new(Ok(run.clone()));
            scopes.spectrum_frame = Some(0);
            scopes.prepare(&cached, cached.as_ref().as_ref().unwrap(), Mute::NONE);
            assert!(scopes.spectrum_frame.is_none());
            assert_eq!(scopes.chans[0], scopes.mono);
            let bins = spectrum(&scopes.mono, 0, 4096);
            match dominant(&bins, opts.sample_rate) {
                Some(peak) => assert!((peak - f64::from(frequency)).abs() < 3.0),
                None => assert_eq!(frequency, 0.),
            }
        }
    }
}

/// Black - blue - red - yellow - white.
pub(super) fn heat(v: f32) -> Color32 {
    let stops =
        [(0.0, [0, 0, 0]), (0.3, [30, 30, 140]), (0.6, [200, 40, 60]), (0.85, [250, 200, 60]), (1.0, [255, 255, 255])];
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
pub(super) fn registers(ui: &mut egui::Ui, ay_hz: f64, chips: &[[u8; 16]]) {
    ui.label(RichText::new("AY registers").strong());
    if chips.is_empty() {
        ui.label(RichText::new("The beeper version has no AY.").weak());
        return;
    }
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
pub(super) fn envelope(ui: &mut egui::Ui, ay_hz: f64, regs: Option<&[u8; 16]>) {
    ui.label(RichText::new("Envelope").strong());
    let Some(r) = regs else { return };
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
        .map(|(i, &l)| {
            egui::pos2(
                rect.left() + i as f32 * rect.width() / lv.len() as f32,
                rect.bottom() - 4.0 - l as f32 / 31.0 * (rect.height() - 8.0),
            )
        })
        .collect();
    p.add(egui::Shape::line(
        pts,
        Stroke::new(1.5, if used { Color32::from_rgb(200, 120, 255) } else { Color32::from_gray(120) }),
    ));
    let hz = if period > 0 && ay_hz > 0.0 { ay_hz / (256.0 * period as f64) } else { 0.0 };
    p.text(
        rect.left_top() + egui::vec2(4.0, 2.0),
        egui::Align2::LEFT_TOP,
        format!(
            "shape {shape:X} {}  period {period} ({hz:.1} Hz){}",
            envelope_glyph(shape),
            if used { "" } else { "  (no channel uses it)" }
        ),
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
