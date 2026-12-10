//! The actual preview mix for keyboard auditions, effects and playback outside a machine recording.
use super::{MusicStudio, roll::CHAN_COLOURS, scopes};
use crate::music_preview::PlayState;
use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use zx_music::analysis::spectrum;

const FFT: usize = 2048;
const COLUMNS: usize = 160;
const BANDS: usize = 96;
const COLUMNS_PER_SECOND: usize = 25;

#[derive(Default)]
pub(super) struct LiveScopes {
    samples: Vec<f32>,
    bins: Vec<f32>,
    pub(super) last_playing: Option<PlayState>,
    channels: Option<std::sync::Arc<[Vec<f32>; 3]>>,
    last_sample: usize,
    column: Option<usize>,
    history: Option<ColorImage>,
    texture: Option<TextureHandle>,
}

impl LiveScopes {
    // Columns advance in audio time. Leave a gap if the UI missed part of the signal.
    fn update_history(&mut self, ctx: &egui::Context, at: usize, rate: u32) {
        let rate = rate.max(1) as usize;
        let column = at.saturating_mul(COLUMNS_PER_SECOND) / rate;
        if self.column == Some(column) || self.bins.is_empty() {
            return;
        }
        let advance = self.column.map_or(COLUMNS, |last| column.saturating_sub(last).min(COLUMNS));
        let image = self.history.get_or_insert_with(|| ColorImage::filled([COLUMNS, BANDS], Color32::BLACK));
        let upper_hz = (rate as f64 / 2.0).clamp(30.0, 12_000.0);
        for (y, row) in image.pixels.chunks_exact_mut(COLUMNS).enumerate() {
            row.copy_within(advance.., 0);
            row[COLUMNS - advance..].fill(Color32::BLACK);
            let frequency = 30.0 * (upper_hz / 30.0).powf(1.0 - y as f64 / (BANDS - 1) as f64);
            let bin = (frequency * FFT as f64 / rate as f64).round() as usize;
            let db = self.bins[bin.min(self.bins.len() - 1)];
            row[COLUMNS - 1] = scopes::heat(((db + 80.0) / 80.0).clamp(0.0, 1.0));
        }
        self.column = Some(column);
        if let Some(texture) = &mut self.texture {
            texture.set(image.clone(), TextureOptions::LINEAR);
        } else {
            self.texture = Some(ctx.load_texture("live-preview-spectrogram", image.clone(), TextureOptions::LINEAR));
        }
    }
}

impl MusicStudio {
    pub(super) fn live_audition_scopes(&mut self, ui: &mut egui::Ui, state: &PlayState) {
        let Some(preview) = &self.preview else { return };
        let live = &mut self.live_scopes;
        let playing = state.playing;
        // The sample position belongs to one preview. Keep the last trace
        // on stop, but start a fresh history for a new job or a rewound cursor.
        if playing
            && (live.last_playing.as_ref().map(|s| s.tag) != Some(state.tag) || state.heard_samples < live.last_sample)
        {
            live.column = None;
            live.history = None;
            live.texture = None;
            live.samples.clear();
            live.bins.clear();
            live.channels = None;
        }
        if playing {
            live.last_playing = Some(state.clone());
        }
        let Some(state) = live.last_playing.as_ref() else { return };
        let clock = state.ay_clock;
        // The audio worker renders ahead. Index the traces and spectrum at
        // the consumed sample so they follow what the listener hears.
        let heard = state.heard_samples;
        let registers = state.regs;
        if playing && clock.is_some() {
            live.channels = preview.scoped_channels(state.tag, heard);
        }
        if playing && (heard != live.last_sample || live.samples.is_empty()) {
            live.last_sample = heard;
            let samples = preview.heard_signal(heard);
            live.bins = if samples.is_empty() { Vec::new() } else { spectrum(&samples, 0, FFT) };
            live.samples = samples;
            live.update_history(ui.ctx(), heard, self.rate);
        }
        ui.horizontal_wrapped(|ui| {
            let name = clock.map(|clock| clock.name()).unwrap_or_else(|| "Audio".into());
            let mode = if playing { "live output" } else { "last output" };
            ui.strong(format!("{name} · {mode}"));
            ui.label(format!("{:.2} s", heard as f64 / self.rate.max(1) as f64));
            ui.checkbox(&mut self.scopes.follow_playback, "Follow playback")
                .on_hover_text("Turn off to inspect the selected machine recording");
        });
        if let (Some(_), Some(channels)) = (clock, &live.channels) {
            ui.strong("Oscilloscopes");
            ui.columns(3, |cols| {
                for (c, col) in cols.iter_mut().enumerate() {
                    scopes::waveform(col, col.available_width(), ["A", "B", "C"][c], CHAN_COLOURS[c], &channels[c]);
                }
            });
        } else {
            ui.strong("Oscilloscope");
            scopes::waveform(ui, ui.available_width(), "Preview mix", CHAN_COLOURS[0], &live.samples);
        }
        ui.columns(2, |cols| {
            scopes::spectrum_plot(&mut cols[0], &live.bins, self.rate);
            let ui = &mut cols[1];
            ui.strong("Spectrogram");
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 3.0, Color32::from_gray(18));
            if let Some(texture) = &live.texture {
                ui.painter().image(
                    texture.id(),
                    rect,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
        });
        if let Some(clock) = clock {
            let mut regs = [0; 16];
            regs[..14].copy_from_slice(&registers);
            ui.columns(2, |cols| {
                scopes::registers(&mut cols[0], clock.hz(), &[regs]);
                scopes::envelope(&mut cols[1], clock.hz(), Some(&regs));
            });
        }
    }
}
