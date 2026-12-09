//! Band-limited step synthesis ("blip buffer").
//!
//! Sources describe their output as amplitude *changes* (deltas) at exact
//! input-clock times. Each delta is spread into the sample buffer as the
//! first difference of a band-limited step, sampled at the delta's exact
//! sub-sample position; reading integrates the buffer, which yields the
//! band-limited version of the stepped waveform without ever generating it
//! at the input clock rate.
//!
//! # Kernel
//!
//! * Impulse: ideal low-pass `2 fc sinc(2 fc x)` with `fc` = 0.48 of the
//!   output rate, Kaiser window (beta 9.5), support 31 output samples.
//!   Measured response: flat to 0.40 fs (-0.02 dB), -0.2 dB at 0.42 fs,
//!   -6 dB at ~0.48 fs, at least 95 dB attenuation from 0.58 fs upward. A
//!   component above Nyquist that is attenuated by less than that folds to
//!   0.42..0.5 fs, i.e. above 20 kHz at a 48 kHz output rate.
//! * Step: the running integral of the impulse, computed numerically
//!   (composite Simpson, 1024 points per sample) and normalised to 1.
//! * Taps: the first difference of the step at sample spacing, so that the
//!   integrated buffer holds *exact samples* of the band-limited step (no
//!   sinc(f) treble droop and no half-sample skew, unlike point-sampling
//!   the impulse). With a support of 31 samples this needs exactly 32 taps
//!   for every phase.
//! * Phases: 256 per output sample with linear interpolation between
//!   neighbouring phases; interpolation error is below -105 dB of the step.
//!   Input times are converted to a 32.32 fixed-point output-sample
//!   position, so time resolution is far finer than one T-state.
//! * Every phase's taps sum to 1 (corrected after rounding to f32), so a
//!   step settles at exactly its delta.
//!
//! Output is delayed by 14.5 samples (the kernel's centre).
//!
//! # DC blocker
//!
//! Reading applies a first-order high-pass `y[n] = R y[n-1] + d[n]` where
//! `d` is the buffer (the derivative of the signal) and
//! `R = exp(-2 pi fc / fs)`, fc = 15 Hz by default. This is the classic DC
//! blocker `y = x - x[n-1] + R y[n-1]` fused with the integration, so it
//! costs one multiply-add per sample. Changing the rate only changes `R`,
//! the filter state carries over, so rate nudges are seamless.

use std::sync::OnceLock;

/// Number of output samples one delta touches.
const TAPS: usize = 32;
/// Half-width of the continuous impulse in output samples.
const HALF_SUPPORT: f64 = (TAPS as f64 - 1.0) / 2.0;
const PHASE_BITS: u32 = 8;
const PHASES: usize = 1 << PHASE_BITS;
/// Fraction bits of the fixed-point output-sample position.
const FRAC_BITS: u32 = 32;
const FRAC_ONE: f64 = (1u64 << FRAC_BITS) as f64;
const KAISER_BETA: f64 = 9.5;
/// Low-pass cutoff in units of the output sample rate.
const CUTOFF: f64 = 0.48;
/// Simpson sub-intervals per phase step when integrating the impulse.
const SIMPSON_SUB: usize = 4;
/// Deltas are in units where full scale is +/-32767.
const OUT_SCALE: f64 = 1.0 / 32767.0;
/// Default DC-blocker cutoff.
pub const DEFAULT_HIGHPASS_HZ: f64 = 15.0;
/// Initial buffer size: comfortably more than one frame at 96 kHz.
const INITIAL_BUF: usize = 4096;

type KernelRow = [f32; TAPS];

fn kernel() -> &'static [KernelRow] {
    static KERNEL: OnceLock<Box<[KernelRow]>> = OnceLock::new();
    KERNEL.get_or_init(build_kernel)
}

/// Modified Bessel function of the first kind, order 0 (power series).
fn bessel_i0(x: f64) -> f64 {
    let q = x * x / 4.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    let mut k = 1.0;
    while term > sum * 1e-17 {
        term *= q / (k * k);
        sum += term;
        k += 1.0;
    }
    sum
}

/// Kaiser-windowed sinc impulse at `x` output samples from its centre.
fn impulse(x: f64, i0_beta: f64) -> f64 {
    let r = x / HALF_SUPPORT;
    if r.abs() >= 1.0 {
        return 0.0;
    }
    let w = bessel_i0(KAISER_BETA * (1.0 - r * r).sqrt()) / i0_beta;
    let a = 2.0 * std::f64::consts::PI * CUTOFF * x;
    let sinc = if a == 0.0 { 1.0 } else { a.sin() / a };
    2.0 * CUTOFF * sinc * w
}

/// Builds `PHASES + 1` rows of `TAPS` coefficients. Row `p` is the first
/// difference of the band-limited step for a delta `p / PHASES` of a sample
/// past an integer sample position; row `PHASES` is the interpolation end
/// point (one whole sample, i.e. row 0 shifted by one tap).
fn build_kernel() -> Box<[KernelRow]> {
    let i0_beta = bessel_i0(KAISER_BETA);
    // Step response on the grid x_m = m / PHASES - HALF_SUPPORT,
    // m = 0..=TAPS * PHASES (x from -HALF_SUPPORT to HALF_SUPPORT + 1).
    let n = TAPS * PHASES;
    let h = 1.0 / PHASES as f64;
    let hs = h / SIMPSON_SUB as f64;
    let mut step = vec![0.0f64; n + 1];
    let mut prev = impulse(-HALF_SUPPORT, i0_beta);
    for m in 0..n {
        let x0 = m as f64 * h - HALF_SUPPORT;
        let mut area = 0.0;
        // Composite Simpson over SIMPSON_SUB/2 panels of width 2 * hs.
        for j in 0..SIMPSON_SUB / 2 {
            let a = x0 + 2.0 * j as f64 * hs;
            let mid = impulse(a + hs, i0_beta);
            let end = impulse(a + 2.0 * hs, i0_beta);
            area += hs / 3.0 * (prev + 4.0 * mid + end);
            prev = end;
        }
        step[m + 1] = step[m] + area;
    }
    let total = step[n];
    for s in &mut step {
        *s /= total;
    }
    let at = |m: isize| -> f64 {
        if m <= 0 {
            0.0
        } else if m as usize >= n {
            1.0
        } else {
            step[m as usize]
        }
    };
    let p_count = PHASES as isize;
    let mut rows = vec![[0.0f32; TAPS]; PHASES + 1].into_boxed_slice();
    for (p, row) in rows.iter_mut().enumerate() {
        let p = p as isize;
        for (k, c) in row.iter_mut().enumerate() {
            let k = k as isize;
            *c = (at((k + 1) * p_count - p) - at(k * p_count - p)) as f32;
        }
        // Make the rounded taps sum to exactly 1 so steps settle exactly.
        let sum: f64 = row.iter().map(|&c| c as f64).sum();
        let peak = (0..TAPS)
            .max_by(|&a, &b| row[a].abs().total_cmp(&row[b].abs()))
            .unwrap_or(0);
        row[peak] = (row[peak] as f64 + (1.0 - sum)) as f32;
    }
    rows
}

/// Band-limited step synthesis buffer for one output channel.
#[derive(Clone)]
pub struct Blip {
    kernel: &'static [KernelRow],
    /// Pending band-limited deltas; index 0 is the first unread sample.
    buf: Vec<f32>,
    /// `buf[live..]` is all zero.
    live: usize,
    /// Fixed-point (32.32) output position of the current frame's start,
    /// relative to `buf[0]`. Its integer part is the number of samples
    /// ready to be read.
    offset: u64,
    /// Output samples per input clock, 32.32 fixed point.
    factor: u64,
    clock_hz: f64,
    sample_hz: f64,
    highpass_hz: f64,
    /// DC-blocker pole `R`.
    hp_coeff: f64,
    /// Integrator / DC-blocker state (output before scaling).
    acc: f64,
}

impl Default for Blip {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Blip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Blip")
            .field("clock_hz", &self.clock_hz)
            .field("sample_hz", &self.sample_hz)
            .field("highpass_hz", &self.highpass_hz)
            .field("samples_avail", &self.samples_avail())
            .finish_non_exhaustive()
    }
}

impl Blip {
    pub fn new() -> Self {
        let mut b = Blip {
            kernel: kernel(),
            buf: vec![0.0; INITIAL_BUF],
            live: 0,
            offset: 0,
            factor: 0,
            clock_hz: 0.0,
            sample_hz: 0.0,
            highpass_hz: DEFAULT_HIGHPASS_HZ,
            hp_coeff: 1.0,
            acc: 0.0,
        };
        b.set_rates(3_500_000.0, 48_000.0);
        b
    }

    /// Input clock rate (CPU T-states per second, e.g. 3_500_000 for the 48K)
    /// and output sample rate. May be changed between frames; the frontend
    /// nudges `sample_hz` by a fraction of a percent to keep its audio queue
    /// at a steady level, so this must not click or drop samples.
    ///
    /// Non-positive or non-finite rates are ignored.
    pub fn set_rates(&mut self, clock_hz: f64, sample_hz: f64) {
        if !(clock_hz.is_finite() && sample_hz.is_finite() && clock_hz > 0.0 && sample_hz > 0.0) {
            return;
        }
        self.clock_hz = clock_hz;
        self.sample_hz = sample_hz;
        let f = (sample_hz / clock_hz * FRAC_ONE).round();
        self.factor = if f >= u64::MAX as f64 {
            u64::MAX
        } else {
            (f as u64).max(1)
        };
        self.update_highpass();
    }

    /// Input clock rate last set with [`set_rates`](Self::set_rates).
    pub fn clock_rate(&self) -> f64 {
        self.clock_hz
    }

    /// Output sample rate last set with [`set_rates`](Self::set_rates).
    pub fn sample_rate(&self) -> f64 {
        self.sample_hz
    }

    /// Cutoff of the DC-blocking high-pass in Hz (default 15). `0` turns it
    /// off, leaving a pure integrator (for tests and measurements).
    pub fn set_highpass(&mut self, hz: f64) {
        self.highpass_hz = if hz.is_finite() { hz.max(0.0) } else { 0.0 };
        self.update_highpass();
    }

    fn update_highpass(&mut self) {
        self.hp_coeff = if self.highpass_hz > 0.0 {
            (-2.0 * std::f64::consts::PI * self.highpass_hz / self.sample_hz).exp()
        } else {
            1.0
        };
    }

    #[inline]
    fn clocks_to_fixed(&self, clocks: u32) -> u64 {
        let v = clocks as u128 * self.factor as u128;
        if v > u64::MAX as u128 {
            u64::MAX
        } else {
            v as u64
        }
    }

    /// Add an amplitude change of `delta` at clock time `t` (T-states since
    /// the start of the current frame). Full scale is +/-32767. Times within
    /// a frame need not be in order.
    #[inline]
    pub fn add_delta(&mut self, t: u32, delta: i32) {
        if delta == 0 {
            return;
        }
        let pos = self.offset.saturating_add(self.clocks_to_fixed(t));
        let idx = (pos >> FRAC_BITS) as usize;
        let frac = pos as u32;
        let phase = (frac >> (32 - PHASE_BITS)) as usize;
        let interp = (frac << PHASE_BITS) as f32 * (1.0 / FRAC_ONE as f32);
        let end = idx + TAPS;
        if end > self.buf.len() {
            self.grow(end);
        }
        if end > self.live {
            self.live = end;
        }
        let d = delta as f32;
        let d2 = d * interp;
        let d1 = d - d2;
        let k0 = &self.kernel[phase];
        let k1 = &self.kernel[phase + 1];
        let out: &mut [f32; TAPS] = (&mut self.buf[idx..end]).try_into().unwrap();
        for i in 0..TAPS {
            out[i] += k0[i] * d1 + k1[i] * d2;
        }
    }

    #[cold]
    fn grow(&mut self, needed: usize) {
        let len = needed.next_power_of_two().max(INITIAL_BUF);
        self.buf.resize(len, 0.0);
    }

    /// Finish the current frame, `t_len` clocks long. Samples up to that
    /// time become available and the time origin moves to `t_len`.
    pub fn end_frame(&mut self, t_len: u32) {
        self.offset = self.offset.saturating_add(self.clocks_to_fixed(t_len));
    }

    /// Number of samples ready to be read.
    pub fn samples_avail(&self) -> usize {
        (self.offset >> FRAC_BITS) as usize
    }

    /// Remove up to `n` ready samples, writing sample k to `out[k * stride]`
    /// as f32 (full scale = 1.0, DC removed). Returns the number written.
    /// `stride` = 2 interleaves a stereo pair from two buffers.
    ///
    /// The count is also limited to what fits in `out`. A `stride` of 0 is
    /// treated as 1.
    pub fn read_samples(&mut self, out: &mut [f32], n: usize, stride: usize) -> usize {
        let stride = stride.max(1);
        let fit = if out.is_empty() {
            0
        } else {
            (out.len() - 1) / stride + 1
        };
        let count = n.min(self.samples_avail()).min(fit);
        if count == 0 {
            return 0;
        }
        let r = self.hp_coeff;
        let mut acc = self.acc;
        let live = self.live.min(count);
        for (&d, o) in self.buf[..live].iter().zip(out.iter_mut().step_by(stride)) {
            acc = acc * r + d as f64;
            *o = (acc * OUT_SCALE) as f32;
        }
        for o in out.iter_mut().step_by(stride).take(count).skip(live) {
            acc *= r;
            *o = (acc * OUT_SCALE) as f32;
        }
        // Keep the decaying state out of the (slow) subnormal range.
        if acc.abs() < 1e-12 {
            acc = 0.0;
        }
        self.acc = acc;
        self.remove(count);
        count
    }

    /// Discards the first `count` samples of the buffer.
    fn remove(&mut self, count: usize) {
        let live = self.live;
        if count >= live {
            self.buf[..live].fill(0.0);
            self.live = 0;
        } else {
            self.buf.copy_within(count..live, 0);
            self.buf[live - count..live].fill(0.0);
            self.live = live - count;
        }
        self.offset -= (count as u64) << FRAC_BITS;
    }

    /// Drop all pending samples and deltas (after a reset or a state load).
    pub fn clear(&mut self) {
        self.clear_signal();
        self.offset = 0;
    }

    /// Start a fresh signal at the same fractional sample phase, dropping
    /// pending samples and filter history. Used when tapping a running chip.
    pub fn clear_signal(&mut self) {
        self.buf[..self.live].fill(0.0);
        self.live = 0;
        self.offset &= (1 << FRAC_BITS) - 1;
        self.acc = 0.0;
    }

    /// Current buffer allocation in samples (for tests).
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.buf.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_rows_sum_to_one() {
        for (p, row) in kernel().iter().enumerate() {
            let s: f64 = row.iter().map(|&c| c as f64).sum();
            assert!((s - 1.0).abs() < 1e-7, "phase {p}: sum {s}");
        }
    }

    #[test]
    fn kernel_end_row_is_row_zero_shifted() {
        let k = kernel();
        for i in 1..TAPS {
            assert!((k[PHASES][i] - k[0][i - 1]).abs() < 1e-6);
        }
        assert!(k[PHASES][0].abs() < 1e-6);
        assert!(k[0][TAPS - 1].abs() < 1e-6);
    }

    #[test]
    fn kernel_is_symmetric() {
        // Phase p and phase PHASES - p are mirror images (the step is
        // antisymmetric about its centre).
        // K[p][k] == K[PHASES - p][TAPS - 1 - k].
        let k = kernel();
        for p in 0..=PHASES {
            for i in 0..TAPS {
                let a = k[p][i];
                let b = k[PHASES - p][TAPS - 1 - i];
                assert!((a - b).abs() < 2e-7, "phase {p} tap {i}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn steady_state_does_not_allocate() {
        let mut b = Blip::new();
        b.set_rates(3_546_900.0, 96_000.0);
        let mut out = vec![0.0f32; 8192];
        let cap = b.capacity();
        for f in 0..500u32 {
            for i in 0..200u32 {
                b.add_delta((i * 353 + f) % 70908, if i % 2 == 0 { 1000 } else { -1000 });
            }
            b.end_frame(70908);
            let n = b.samples_avail();
            b.read_samples(&mut out, n, 1);
        }
        assert_eq!(b.capacity(), cap);
    }
}
