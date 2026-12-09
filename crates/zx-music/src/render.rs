//! Audio previews: AY register frames through [`zx_sound::Ay`] and
//! [`zx_sound::Blip`] (the emulator's own sound chip), and WAV files.

use zx_sound::{Ay, AyChip, Blip, StereoMode};

use crate::player::{AyFrame, Pt3Player};

/// The machine the music is played on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderOptions {
    pub sample_rate: u32,
    /// CPU clock (the AY runs at half of it): 3_546_900 on the 128K/+2/+3,
    /// 3_500_000 on the Pentagon.
    pub cpu_hz: f64,
    /// T-states per frame (interrupt): 70_908 on the 128K, 71_680 on the
    /// Pentagon.
    pub frame_tstates: u32,
    pub chip: AyChip,
    pub stereo: StereoMode,
    /// [`Ay::set_volume`]: 1.0 puts three channels at full volume at about
    /// half of full scale.
    pub volume: f32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            sample_rate: 48_000,
            cpu_hz: 3_546_900.0,
            frame_tstates: 70_908,
            chip: AyChip::Ay8912,
            stereo: StereoMode::Abc,
            volume: 1.0,
        }
    }
}

/// Interleaved stereo f32 samples (left, right) for `frames`, one frame
/// per interrupt. The registers are written early in each frame, where a
/// player called from the interrupt writes them.
pub fn render_frames(frames: &[AyFrame], opts: &RenderOptions) -> Vec<f32> {
    let mut r = Renderer::new(opts);
    let mut out = Vec::new();
    for f in frames {
        r.frame(f, &mut out);
    }
    out
}

/// `seconds` of a PT3 module (looping), as interleaved stereo.
pub fn render_module(module: &[u8], seconds: f64, opts: &RenderOptions) -> Vec<f32> {
    let n = (seconds * opts.cpu_hz / opts.frame_tstates as f64).ceil() as usize;
    let mut p = Pt3Player::new(module);
    let frames = p.frames(n);
    render_frames(&frames, opts)
}

/// Streaming renderer: feed one frame at a time (for a live preview).
pub struct Renderer {
    ay: Ay,
    left: Blip,
    right: Blip,
    frame_tstates: u32,
    buf: Vec<f32>,
}

impl Renderer {
    pub fn new(opts: &RenderOptions) -> Renderer {
        let mut ay = Ay::new(opts.chip);
        ay.set_stereo(opts.stereo);
        ay.set_volume(opts.volume);
        let (mut left, mut right) = (Blip::new(), Blip::new());
        left.set_rates(opts.cpu_hz, opts.sample_rate as f64);
        right.set_rates(opts.cpu_hz, opts.sample_rate as f64);
        Renderer { ay, left, right, frame_tstates: opts.frame_tstates, buf: Vec::new() }
    }

    /// Fork the chip and sample clocks for a channel scope. Tone, noise and
    /// envelope keep their phase. The new filters start silent so they
    /// cannot leak the previous mixed signal into a solo channel.
    pub fn fork_for_scope(&self) -> Self {
        let mut fork = Self {
            ay: self.ay.clone(),
            left: self.left.clone(),
            right: self.right.clone(),
            frame_tstates: self.frame_tstates,
            buf: Vec::new(),
        };
        for reg in 8..=10 {
            fork.ay.select(reg);
            fork.ay.write(0, 0, &mut fork.left, &mut fork.right);
        }
        fork.left.clear_signal();
        fork.right.clear_signal();
        fork
    }

    /// Play one frame's register writes; appends the samples to `out`.
    pub fn frame(&mut self, f: &AyFrame, out: &mut Vec<f32>) {
        for (i, (reg, value)) in f.writes().into_iter().enumerate() {
            self.ay.select(reg);
            self.ay.write(200 + 40 * i as u32, value, &mut self.left, &mut self.right);
        }
        self.ay.end_frame(self.frame_tstates, &mut self.left, &mut self.right);
        self.left.end_frame(self.frame_tstates);
        self.right.end_frame(self.frame_tstates);
        let n = self.left.samples_avail();
        self.buf.resize(2 * n, 0.0);
        self.left.read_samples(&mut self.buf, n, 2);
        self.right.read_samples(&mut self.buf[1..], n, 2);
        out.extend_from_slice(&self.buf);
    }
}

/// Peak and RMS of samples (for level checks).
pub fn levels(samples: &[f32]) -> (f32, f32) {
    let peak = samples.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
    let rms = (samples.iter().map(|&s| (s as f64) * (s as f64)).sum::<f64>() / samples.len().max(1) as f64).sqrt();
    (peak, rms as f32)
}

/// A 16-bit PCM WAV file. Samples outside -1..1 are clipped.
pub fn wav(samples: &[f32], channels: u16, sample_rate: u32) -> Vec<u8> {
    let data_len = samples.len() as u32 * 2;
    let mut v = Vec::with_capacity(44 + data_len as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&channels.to_le_bytes());
    v.extend_from_slice(&sample_rate.to_le_bytes());
    v.extend_from_slice(&(sample_rate * channels as u32 * 2).to_le_bytes());
    v.extend_from_slice(&(channels * 2).to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let x = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        v.extend_from_slice(&x.to_le_bytes());
    }
    v
}
