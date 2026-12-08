//! Helpers shared by the integration tests.
#![allow(dead_code)]

use zx_sound::Blip;

/// Tiny deterministic PRNG.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// Uniform in [-1, 1).
    pub fn signed(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

pub fn blip(clock: f64, rate: f64) -> Blip {
    let mut b = Blip::new();
    b.set_rates(clock, rate);
    b
}

/// Reads everything available, appending to `out`.
pub fn drain(b: &mut Blip, out: &mut Vec<f32>) {
    let n = b.samples_avail();
    let start = out.len();
    out.resize(start + n, 0.0);
    assert_eq!(b.read_samples(&mut out[start..], n, 1), n);
    assert_eq!(b.samples_avail(), 0);
}

/// Least-squares fit of `a cos(w n) + b sin(w n) + c`, with `n` counted
/// from `n0` for `y[0]`; returns [a, b, c].
pub fn fit3(y: &[f32], w: f64, n0: usize) -> [f64; 3] {
    let mut m = [[0.0f64; 3]; 3];
    let mut v = [0.0f64; 3];
    for (i, &s) in y.iter().enumerate() {
        let ph = w * (n0 + i) as f64;
        let b = [ph.cos(), ph.sin(), 1.0];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += b[i] * b[j];
            }
            v[i] += b[i] * s as f64;
        }
    }
    solve3(m, v)
}

/// Least-squares fit of a sinusoid at `w` plus DC; returns
/// (amplitude, residual RMS).
pub fn fit_sine(y: &[f32], w: f64) -> (f64, f64) {
    let x = fit3(y, w, 0);
    let mut err = 0.0;
    for (n, &s) in y.iter().enumerate() {
        let f = x[0] * (w * n as f64).cos() + x[1] * (w * n as f64).sin() + x[2];
        err += (s as f64 - f).powi(2);
    }
    (
        (x[0] * x[0] + x[1] * x[1]).sqrt(),
        (err / y.len() as f64).sqrt(),
    )
}

/// Like [`fit_sine`] but first refines the angular frequency `w` from the
/// phase drift between the two halves of `y`; returns (amplitude, residual
/// RMS, refined w).
pub fn fit_sine_refined(y: &[f32], mut w: f64) -> (f64, f64, f64) {
    let half = y.len() / 2;
    for _ in 0..4 {
        let a = fit3(&y[..half], w, 0);
        let b = fit3(&y[half..2 * half], w, half);
        let mut d = b[1].atan2(b[0]) - a[1].atan2(a[0]);
        while d > std::f64::consts::PI {
            d -= 2.0 * std::f64::consts::PI;
        }
        while d < -std::f64::consts::PI {
            d += 2.0 * std::f64::consts::PI;
        }
        // y = A cos((w + dw) n - p) = A cos(w n - (p - dw n)): the fitted
        // phase atan2(b, a) = p - dw n drifts by -dw per sample.
        w -= d / half as f64;
    }
    let (a, r) = fit_sine(y, w);
    (a, r, w)
}

fn solve3(mut m: [[f64; 3]; 3], mut v: [f64; 3]) -> [f64; 3] {
    for c in 0..3 {
        let p = (c..3)
            .max_by(|&a, &b| m[a][c].abs().total_cmp(&m[b][c].abs()))
            .unwrap();
        m.swap(c, p);
        v.swap(c, p);
        for r in 0..3 {
            if r != c {
                let f = m[r][c] / m[c][c];
                let pivot = m[c];
                for (x, p) in m[r].iter_mut().zip(pivot) {
                    *x -= f * p;
                }
                v[r] -= f * v[c];
            }
        }
    }
    [v[0] / m[0][0], v[1] / m[1][1], v[2] / m[2][2]]
}

/// Magnitude of the DFT of `y` at `freq` (cycles per sample), Hann window,
/// normalised so a full-scale sine gives 1.
pub fn goertzel(y: &[f32], freq: f64) -> f64 {
    let n = y.len() as f64;
    let (mut re, mut im, mut wsum) = (0.0, 0.0, 0.0);
    for (i, &s) in y.iter().enumerate() {
        let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n).cos();
        let ph = 2.0 * std::f64::consts::PI * freq * i as f64;
        re += s as f64 * w * ph.cos();
        im += s as f64 * w * ph.sin();
        wsum += w;
    }
    2.0 * (re * re + im * im).sqrt() / wsum
}

pub fn db(x: f64) -> f64 {
    20.0 * x.log10()
}
