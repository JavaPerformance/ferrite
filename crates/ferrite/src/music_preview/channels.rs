//! On-demand AY channel waveforms, indexed by the preview output's sample clock.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use zx_music::AyFrame;
use zx_music::render::Renderer;

pub(super) type Lanes = [Vec<f32>; 3];

struct ChannelFrame {
    tag: u64,
    start: usize,
    end: usize,
    lanes: Arc<Lanes>,
}

#[derive(Default)]
pub(super) struct ChannelScopes {
    enabled: AtomicBool,
    frames: Mutex<VecDeque<ChannelFrame>>,
}

impl ChannelScopes {
    pub(super) fn enable(&self, enabled: bool) {
        if self.enabled.swap(enabled, Ordering::Relaxed) && !enabled {
            self.reset();
        }
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub(super) fn reset(&self) {
        if let Ok(mut frames) = self.frames.lock() {
            frames.clear();
        }
    }

    pub(super) fn heard(&self, tag: u64, sample: usize) -> Option<Arc<Lanes>> {
        self.frames.lock().ok()?.iter().rev()
            .find(|f| f.tag == tag && (f.start..f.end).contains(&sample))
            .map(|f| Arc::clone(&f.lanes))
    }

    pub(super) fn push(&self, tag: u64, start: usize, count: usize, lanes: Lanes) {
        if let Ok(mut frames) = self.frames.lock() && self.enabled() && count > 0 {
            // The audio queue is kept three frames ahead of the device.
            if frames.len() == 8 {
                frames.pop_front();
            }
            frames.push_back(ChannelFrame { tag, start, end: start + count, lanes: Arc::new(lanes) });
        }
    }
}

/// A fork for each voice; the real mixer continues to render the audio sent to the device.
pub(super) struct SoloRenderers {
    renderers: [Renderer; 3],
    scratch: Vec<f32>,
}

impl SoloRenderers {
    pub(super) fn from_mixer(mixer: &Renderer) -> Self {
        Self { renderers: std::array::from_fn(|_| mixer.fork_for_scope()), scratch: Vec::new() }
    }

    pub(super) fn frame(&mut self, frame: &AyFrame) -> Lanes {
        std::array::from_fn(|channel| {
            let mut solo = *frame;
            for (voice, volume) in solo.regs[8..11].iter_mut().enumerate() {
                if voice != channel { *volume = 0; }
            }
            self.scratch.clear();
            self.renderers[channel].frame(&solo, &mut self.scratch);
            self.scratch.chunks_exact(2).map(|s| (s[0] + s[1]) * 0.5).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zx_music::analysis::{peak_hz, spectrum};
    use zx_music::render::RenderOptions;

    #[test]
    fn opening_scopes_on_a_playing_chord_preserves_phase_and_separates_voices() {
        let opts = RenderOptions { sample_rate: 44_100, cpu_hz: 3_500_000., frame_tstates: 71_680, ..Default::default() };
        let mut mix = Renderer::new(&opts);
        let frame = AyFrame { regs: [210, 0, 128, 0, 61, 0, 0, 0x38, 13, 0, 11, 0, 0, 0xff] };
        let mut stereo = Vec::new();
        for _ in 0..7 {
            stereo.clear();
            mix.frame(&frame, &mut stereo);
        }
        let mut solos = SoloRenderers::from_mixer(&mix);
        let mut signals: Lanes = Default::default();
        for i in 0..16 {
            stereo.clear();
            mix.frame(&frame, &mut stereo);
            let lanes = solos.frame(&frame);
            assert!(lanes[1].iter().all(|&v| v == 0.), "B must be silent even on the first tapped frame");
            assert!(lanes.iter().all(|lane| lane.len() * 2 == stereo.len()), "sample clocks differ");
            if i > 11 {
                // Once the filter history from before the fork has decayed,
                // the individual lanes must sum to the original at every sample.
                for (s, (&a, &c)) in stereo.chunks_exact(2).zip(lanes[0].iter().zip(&lanes[2])) {
                    assert!(((s[0] + s[1]) * 0.5 - a - c).abs() < 0.0002);
                }
            }
            for (signal, lane) in signals.iter_mut().zip(lanes) { signal.extend(lane); }
        }
        for (ch, period) in [(0, 210), (2, 61)] {
            let peak = peak_hz(&spectrum(&signals[ch], 2048, 4096), opts.sample_rate, 100., 5_000.);
            let expected = zx_music::tuning::period_hz(period, opts.cpu_hz / 2.0);
            assert!((peak - expected).abs() < 4., "channel {ch}: {peak} Hz, expected {expected}");
        }
    }

    #[test]
    fn channel_scopes_return_the_heard_job_and_frame() {
        let scopes = ChannelScopes::default();
        let lanes = |x| std::array::from_fn(|_| vec![x; 4]);
        scopes.push(7, 0, 4, lanes(1.));
        assert!(scopes.heard(7, 0).is_none());
        scopes.enable(true);
        for i in 0..12 {
            scopes.push(7, 4 * i, 4, lanes(i as f32));
        }
        assert!(scopes.heard(8, 32).is_none());
        assert!(scopes.heard(7, 0).is_none());
        assert_eq!(scopes.heard(7, 35).unwrap()[0][0], 8.);
        assert_eq!(scopes.heard(7, 36).unwrap()[0][0], 9.);
        scopes.reset();
        assert!(scopes.heard(7, 36).is_none());
        scopes.push(9, 0, 4, lanes(1.));
        scopes.enable(false);
        assert!(scopes.heard(9, 1).is_none());
    }
}
