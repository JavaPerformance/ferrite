//! The PAL signal with a modelled colour subcarrier (CRT.md 3.2, 11.3;
//! unit D7): the machine's clocks, the parameters the shaders read
//! (`comp`, `dec`, `rf` and `lev` in `tv.glsl`), and a CPU reference of
//! the encoder and decoder that the tests compare with the GPU.
//!
//! With `signal.subcarrier` on and the PAL TV filter, P1 runs in three
//! steps:
//! - P1a, encode (`composite.frag`, stage 0): the ULA's luma plus U and V
//!   quadrature-modulated on the subcarrier, 4 samples per Spectrum pixel;
//!   on the aerial path a ghost and snow.
//! - P1b, decode (stage 1), per line: luma through a notch (or a comb with
//!   the line two above), colour demodulated and low-passed.
//! - P1, finish (`signal.frag`): the delay line, the hum bar, the TV's
//!   controls, 8 samples per pixel for the tube.
//!
//! **The notch as one kernel.** The decoder's luma is the signal minus its
//! colour re-modulated, then low-passed. The colour is the signal times
//! `2 sin(phi)` and `2 s cos(phi)` through a Gaussian `g_C`; re-modulated,
//! that is the signal through `2 g_C(d) cos(2 pi f0 d)` (the phase is
//! linear along a line, and `s^2 = 1`). Through the luma Gaussian `g_L` too,
//! the product of the two Gaussians' spectra gives
//! `g_L(d) - 2 A g_S(d) cos(2 pi f1 d)`, with `S = sC^2 + sL^2` the
//! variance of `g_S`, `f1 = f0 sC^2 / S` and
//! `A = exp(-2 pi^2 f0^2 sC^2 sL^2 / S)`: one pass over the samples. The
//! notch's DC gain, `1 - 2 exp(-2 pi^2 f0^2 sC^2)`, is divided out.

use super::DisplaySettings;
use super::settings::{Decoder, SignalCfg};
use crate::config::Filter;

/// The PAL colour subcarrier (Hz).
pub const FSC: f64 = 4_433_618.75;
/// Encoded and decoded samples per Spectrum pixel.
pub const SAMPLES: u32 = 4;
/// The 48K's pixel clock (Hz).
const PIXEL_HZ: f64 = 7_000_000.0;

/// How the subcarrier relates to the pixels (CRT.md 3.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clocks {
    /// Subcarrier cycles per Spectrum pixel.
    pub cycles_per_px: f64,
    /// The phase step from one line to the next (cycles).
    pub line_step: f64,
    /// One crystal for both (the 128K family): the pattern stands still.
    pub locked: bool,
}

pub fn clocks(model: zx::Model) -> Clocks {
    use zx::Model::*;
    match model {
        // 17.7345 MHz / 4 for the encoder, / 2.5 for the pixels: 5/8 of a
        // cycle per pixel, 285 whole cycles per line.
        Spectrum128k | SpectrumPlus2 | SpectrumPlus2A | SpectrumPlus3 => {
            Clocks { cycles_per_px: 0.625, line_step: 0.0, locked: true }
        }
        // Two unrelated crystals: 448 pixels per line hold 283.7516 cycles.
        Spectrum16k | Spectrum48k | Pentagon128 | TimexTc2048 => {
            let k = FSC / PIXEL_HZ;
            Clocks { cycles_per_px: k, line_step: (448.0 * k).fract(), locked: false }
        }
    }
}

/// The models whose boards show jail bars on this path (CRT.md 3.1): the
/// 48K's composite and aerial signal, the 128K's and grey +2's RGB.
pub fn has_jail_bars(model: zx::Model, composite: bool) -> bool {
    use zx::Model::*;
    if composite { matches!(model, Spectrum16k | Spectrum48k) } else { matches!(model, Spectrum128k | SpectrumPlus2) }
}

/// The models with the Issue 1-2 colour-bias trimmers.
pub fn has_colour_bias(model: zx::Model) -> bool {
    matches!(model, zx::Model::Spectrum16k | zx::Model::Spectrum48k)
}

/// Aerial snow, ghost, ghost delay and hum for `pal.rf`: the settings, or
/// with all three amounts 0, what the "Aerial interference" slider sets.
pub fn aerial(s: &SignalCfg, rf: f32) -> [f32; 4] {
    if rf <= 0.0 {
        return [0.0; 4];
    }
    let px = if s.ghost_px > 0.0 { s.ghost_px } else { 6.0 };
    if s.noise == 0.0 && s.ghost == 0.0 && s.hum == 0.0 {
        let [noise, ghost, hum] = aerial_macro(rf);
        [noise, ghost, px, hum]
    } else {
        [s.noise.max(0.0), s.ghost.max(0.0), px, s.hum.max(0.0)]
    }
}

/// The aerial slider's amounts at `rf` (the portable preset's at 0.5).
pub fn aerial_macro(rf: f32) -> [f32; 3] {
    [0.5 * rf, 0.24 * rf, 0.16 * rf]
}

/// The decoder's taps on each side at most (`taps` in `tv.glsl`).
pub const MAX_TAPS: usize = 64;

/// What the shaders read (`comp`, `dec`, `rf`, `lev`, `ker`, `taps` in
/// `tv.glsl`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub comp: [f32; 4],
    pub dec: [f32; 4],
    pub rf: [f32; 4],
    pub lev: [f32; 4],
    /// x: the decoder's taps on each side.
    pub ker: [f32; 4],
    /// Tap `j` (-n..=n) at `j + MAX_TAPS`: x the luma weight (notch or
    /// comb, low-pass and peaking in one), y the colour weight (x2 for the
    /// demodulation), zw cos and sin of the carrier's advance over j
    /// samples.
    pub taps: [[f32; 4]; 2 * MAX_TAPS + 1],
}

impl Default for Params {
    fn default() -> Self {
        Params {
            comp: [0.0; 4],
            dec: [0.0; 4],
            rf: [0.0; 4],
            lev: [0.0; 4],
            ker: [0.0; 4],
            taps: [[0.0; 4]; 2 * MAX_TAPS + 1],
        }
    }
}

/// The colour low-pass's width (Spectrum pixels) for `pal.colour_bleed`.
pub fn chroma_sigma(bleed: f32) -> f64 {
    (1.15 * bleed as f64).max(0.85)
}

/// The decoder's kernel: taps on each side and the table (see `Params`),
/// from the luma and colour widths, the peaking and the carrier's cycles
/// per pixel. The notch is the closed form in the module's notes.
pub fn decoder_taps(sl: f64, sc: f64, sharp: f64, kp: f64, comb: bool) -> (usize, [[f32; 4]; 2 * MAX_TAPS + 1]) {
    use std::f64::consts::{PI, TAU};
    let h = 1.0 / SAMPLES as f64;
    let sw = sl + 0.6;
    let sc2 = sc * sc;
    let k = 2.0 * PI * PI * kp * kp;
    let s2 = sc2 + sl * sl;
    let w2 = sc2 + sw * sw;
    let (ss, sws) = (s2.sqrt(), w2.sqrt());
    let (f1, f1w) = (kp * sc2 / s2, kp * sc2 / w2);
    let a = (-k * sc2 * sl * sl / s2).exp();
    let aw = (-k * sc2 * sw * sw / w2).exp();
    let dc = 1.0 - 2.0 * (-k * sc2).exp();
    let mut reach = if comb { sl.max(sc) } else { ss.max(sc) };
    if sharp > 0.0 {
        reach = reach.max(if comb { sw } else { sws });
    }
    let n = ((10.0 * reach).ceil() as usize).min(MAX_TAPS);
    let gauss = |d: f64, s: f64| (-0.5 * (d / s) * (d / s)).exp();
    let range = || (-(n as i64)..=n as i64).map(|j| j as f64 * h);
    let total = |s: f64| range().map(|d| gauss(d, s)).sum::<f64>();
    let (tl, ts, tc, tw, tsw) = (total(sl), total(ss), total(sc), total(sw), total(sws));
    // The luma kernel: low-pass minus the re-modulated colour (notch), or
    // the low-pass alone (comb, which has already removed the colour).
    let luma = |d: f64, s_l: f64, t_l: f64, s_s: f64, t_s: f64, amp: f64, f: f64| {
        let low = gauss(d, s_l) / t_l;
        if comb { low } else { (low - 2.0 * amp * gauss(d, s_s) * (TAU * f * d).cos() / t_s) / dc }
    };
    let mut taps = [[0.0f32; 4]; 2 * MAX_TAPS + 1];
    for (i, d) in range().enumerate() {
        let y = luma(d, sl, tl, ss, ts, a, f1);
        let yb = if sharp > 0.0 { luma(d, sw, tw, sws, tsw, aw, f1w) } else { y };
        let ph = TAU * kp * d;
        taps[MAX_TAPS - n + i] = [
            ((1.0 + sharp) * y - sharp * yb) as f32,
            (2.0 * gauss(d, sc) / tc) as f32,
            ph.cos() as f32,
            ph.sin() as f32,
        ];
    }
    (n, taps)
}

/// The luma low-pass's width (Spectrum pixels): from `luma_mhz`, or the
/// older fixed sharpness softened by the aerial.
pub fn luma_sigma(s: &SignalCfg, rf: f32) -> f32 {
    let sigma = if s.luma_mhz > 0.0 { 0.1325 * 7.0 / s.luma_mhz } else { 0.38 + 0.25 * rf.max(0.0) };
    sigma.max(0.05)
}

/// The parameters for frame `frames` (counted from the history's start).
pub fn params(ds: &DisplaySettings, frames: u64) -> Params {
    let s = &ds.signal;
    let pal = ds.filter == Filter::Pal;
    let tube = pal || ds.filter == Filter::Crt;
    let c = clocks(ds.model);
    let frame_phase = if c.locked { 0.0 } else { (frames as f64 * s.crawl_step as f64).rem_euclid(1.0) };
    let rate = ds.model.cpu_hz() / ds.model.frame_tstates() as f64;
    let hum_phase = (frames as f64 * (rate - 50.0) / rate).rem_euclid(1.0);
    let jail = if tube && has_jail_bars(ds.model, pal) { s.jail_bars.max(0.0) } else { 0.0 };
    let bias = if pal && has_colour_bias(ds.model) { s.uv_bias } else { 0.0 };
    let level = if tube { s.normal_level.clamp(0.0, 1.0) } else { 0.0 };
    let comb = s.decoder == Decoder::Comb && !c.locked;
    let sl = luma_sigma(s, ds.pal.rf);
    let sharp = s.sharpness.max(0.0);
    let (n, taps) = if pal && s.subcarrier {
        decoder_taps(sl as f64, chroma_sigma(ds.pal.colour_bleed), sharp as f64, c.cycles_per_px, comb)
    } else {
        (0, [[0.0; 4]; 2 * MAX_TAPS + 1])
    };
    Params {
        // x: 1 modelled, 2 modelled and crawling (P2 averages the 25 Hz
        // colour flicker as the eye does).
        comp: [
            if pal && s.subcarrier { if c.locked { 1.0 } else { 2.0 } } else { 0.0 },
            c.cycles_per_px as f32,
            c.line_step as f32,
            frame_phase as f32,
        ],
        // A comb needs the broadcast quarter-line offset: on the 128K's
        // locked lines it would cancel the colour, so TVs fell back to the
        // notch.
        dec: [comb as u32 as f32, s.delay_line as u32 as f32, sl, sharp],
        rf: if pal { aerial(s, ds.pal.rf) } else { [0.0; 4] },
        lev: [hum_phase as f32, jail, bias, level],
        ker: [n as f32, 0.0, 0.0, 0.0],
        taps,
    }
}

/// The CPU reference of P1a, P1b and the finishing step, in f64, for the
/// tests: the same steps as `composite.frag` and `signal.frag`.
#[cfg(test)]
pub mod reference {
    use super::Params;
    use std::f64::consts::TAU;

    /// A frame and the parameters it is decoded with.
    pub struct Input<'a> {
        /// 0xFFRRGGBB.
        pub px: &'a [u32],
        pub w: usize,
        pub h: usize,
        pub p: Params,
        /// `pal.colour_bleed`.
        pub bleed: f64,
        /// The frame counter the snow uses (`tv.path.y`).
        pub frame: u32,
        /// The TV's controls (`tv.ctl`).
        pub ctl: [f64; 4],
    }

    const NORMAL: f64 = 215.0 / 255.0;
    const UV_SIGMA: f64 = 0.71;

    /// erf, Abramowitz and Stegun 7.1.26 (as the shader).
    fn erf(x: f64) -> f64 {
        let a = x.abs();
        let t = 1.0 / (1.0 + 0.3275911 * a);
        let poly = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;
        x.signum() * (1.0 - poly * (-a * a).exp())
    }
    const N: usize = 352 * super::SAMPLES as usize;

    fn levels(c: f64, n: f64) -> f64 {
        if n <= 0.0 {
            c
        } else if c < NORMAL {
            c * (n / NORMAL)
        } else {
            n + (c - NORMAL) * ((1.0 - n) / (1.0 - NORMAL))
        }
    }

    fn rgb2yuv(c: [f64; 3]) -> [f64; 3] {
        let y = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        [y, 0.492 * (c[2] - y), 0.877 * (c[0] - y)]
    }

    fn yuv2rgb(c: [f64; 3]) -> [f64; 3] {
        [c[0] + 1.140 * c[2], c[0] - 0.395 * c[1] - 0.581 * c[2], c[0] + 2.032 * c[1]]
    }

    fn switch(row: i64) -> f64 {
        if row & 1 == 0 { 1.0 } else { -1.0 }
    }

    fn pcg(v: u32) -> u32 {
        let s = v.wrapping_mul(747796405).wrapping_add(2891336453);
        let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277803737);
        (w >> 22) ^ w
    }

    impl Input<'_> {
        fn line_phase(&self, row: i64) -> f64 {
            (row as f64 * self.p.comp[2] as f64 + self.p.comp[3] as f64).rem_euclid(1.0)
        }

        fn jail(&self, t: f64) -> f64 {
            1.0 - self.p.lev[1] as f64 * 0.1 * (0.5 + 0.5 * (TAU * t / 8.0).cos())
        }

        fn snow(&self, t: f64, row: i64) -> f64 {
            let u = t * 2.0;
            let i = u.floor();
            let f = u - i;
            let k = pcg((row as u32) ^ pcg(self.frame));
            let a = pcg(k.wrapping_add((i as i32 + 64) as u32)) as f32 as f64 / 4294967296.0;
            let b = pcg(k.wrapping_add((i as i32 + 65) as u32)) as f32 as f64 / 4294967296.0;
            a + (b - a) * (f * f * (3.0 - 2.0 * f)) - 0.5
        }

        fn ula_yuv(&self, x: i64, row: i64) -> [f64; 3] {
            let x = x.clamp(0, self.w as i64 - 1) as usize;
            let y = row.clamp(0, self.h as i64 - 1) as usize;
            let p = self.px[y * self.w + x];
            let n = self.p.lev[3] as f64;
            rgb2yuv([16, 8, 0].map(|s| levels(((p >> s) & 255) as f64 / 255.0, n)))
        }

        fn ula(&self, t: f64, row: i64) -> f64 {
            let hs = self.w as f64 / 352.0;
            let x = (t * hs).floor() as i64;
            let mut yuv = self.ula_yuv(x, row);
            // U and V low-passed by the encoder (`UV_SIGMA`).
            let r = (2.5 * UV_SIGMA * hs).ceil() as i64;
            let k = 1.0 / (UV_SIGMA * std::f64::consts::SQRT_2);
            let (mut u, mut v, mut sum) = (0.0, 0.0, 0.0);
            for j in x - r..=x + r {
                let w = 0.5 * (erf(((j + 1) as f64 / hs - t) * k) - erf((j as f64 / hs - t) * k));
                let c = self.ula_yuv(j, row);
                u += w * c[1];
                v += w * c[2];
                sum += w;
            }
            yuv[1] = u / sum;
            yuv[2] = v / sum;
            let ph = TAU * (self.line_phase(row) + t * self.p.comp[1] as f64).rem_euclid(1.0);
            let (sp, cp) = ph.sin_cos();
            let leak = self.p.lev[2] as f64 * (-0.08 * sp + 0.04 * cp);
            yuv[0] * self.jail(t) + yuv[1] * sp + switch(row) * yuv[2] * cp + leak
        }

        /// P1a: line `row`'s encoded samples.
        pub fn encode(&self, row: i64) -> Vec<f64> {
            let [noise, ghost, ghost_px, _] = self.p.rf.map(|v| v as f64);
            (0..N)
                .map(|i| {
                    let t = (i as f64 + 0.5) * 0.25;
                    let mut v = self.ula(t, row);
                    if ghost > 0.0 {
                        v = (v + ghost * self.ula(t - ghost_px, row)) / (1.0 + ghost);
                    }
                    if noise > 0.0 {
                        v += noise * 0.2 * self.snow(t, row);
                    }
                    v
                })
                .collect()
        }

        /// P1b: line `row`'s decoded (Y, U, V) samples.
        pub fn decode(&self, row: i64) -> Vec<[f64; 3]> {
            let clamp = |r: i64| r.clamp(0, self.h as i64 - 1);
            let line = self.encode(clamp(row));
            let comb = self.p.dec[0] > 0.5;
            let above = if comb { self.encode(clamp(row - 2)) } else { Vec::new() };
            let at = |l: &[f64], i: i64| if (0..N as i64).contains(&i) { l[i as usize] } else { 0.0 };
            let kp = self.p.comp[1] as f64;
            let sl = self.p.dec[2] as f64;
            let sc = super::chroma_sigma(self.bleed as f32);
            let sharp = self.p.dec[3] as f64;
            let sw = sl + 0.6;
            let sc2 = sc * sc;
            let k = 2.0 * std::f64::consts::PI * std::f64::consts::PI * kp * kp;
            let s2 = sc2 + sl * sl;
            let w2 = sc2 + sw * sw;
            let (ss, sws) = (s2.sqrt(), w2.sqrt());
            let (f1, f1w) = (kp * sc2 / s2, kp * sc2 / w2);
            let a = (-k * sc2 * sl * sl / s2).exp();
            let aw = (-k * sc2 * sw * sw / w2).exp();
            let dc = 1.0 - 2.0 * (-k * sc2).exp();
            let mut reach = if comb { sl.max(sc) } else { ss.max(sc) };
            if sharp > 0.0 {
                reach = reach.max(if comb { sw } else { sws });
            }
            let n = ((10.0 * reach).ceil() as i64).min(64);
            let gauss = |d: f64, s: f64| (-0.5 * (d / s) * (d / s)).exp();
            let lp = self.line_phase(row);
            (0..N as i64)
                .map(|i| {
                    let (mut yl, mut wl, mut yn, mut wn, mut yw, mut ww, mut ywn, mut wwn, mut wc) =
                        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
                    let (mut u, mut v) = (0.0, 0.0);
                    for j in -n..=n {
                        let d = j as f64 * 0.25;
                        let c = at(&line, i + j);
                        let (y, ch) = if comb {
                            let c2 = at(&above, i + j);
                            (0.5 * (c + c2), 0.5 * (c - c2))
                        } else {
                            (c, c)
                        };
                        let ph = TAU * (lp + ((i + j) as f64 + 0.5) * 0.25 * kp).rem_euclid(1.0);
                        let w_c = gauss(d, sc);
                        u += ch * ph.sin() * w_c;
                        v += ch * ph.cos() * w_c;
                        wc += w_c;
                        let w_l = gauss(d, sl);
                        yl += y * w_l;
                        wl += w_l;
                        if !comb {
                            let w_s = gauss(d, ss);
                            yn += c * w_s * (TAU * f1 * d).cos();
                            wn += w_s;
                        }
                        if sharp > 0.0 {
                            let w_w = gauss(d, sw);
                            yw += y * w_w;
                            ww += w_w;
                            if !comb {
                                let w_sw = gauss(d, sws);
                                ywn += c * w_sw * (TAU * f1w * d).cos();
                                wwn += w_sw;
                            }
                        }
                    }
                    let mut y = yl / wl;
                    let mut yb = if sharp > 0.0 { yw / ww } else { y };
                    if !comb {
                        y = (y - 2.0 * a * yn / wn) / dc;
                        if sharp > 0.0 {
                            yb = (yb - 2.0 * aw * ywn / wwn) / dc;
                        }
                    }
                    y += sharp * (y - yb);
                    [y, 2.0 * u / wc, 2.0 * v / wc * switch(row)]
                })
                .collect()
        }

        fn tube_light(&self, c: [f64; 3]) -> [f64; 3] {
            let [b, k, sat, gamma] = self.ctl;
            let mut c = c;
            if sat != 1.0 {
                let y = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
                c = c.map(|v| (y + (v - y) * sat).clamp(0.0, 1.0));
            }
            if b != 0.0 || k != 1.0 {
                c = c.map(|v| (v * k + b).clamp(0.0, 1.0));
            }
            c.map(|v| v.powf(gamma))
        }

        /// The finished line `row` (linear light), 8 samples per pixel.
        pub fn finish(&self, row: i64) -> Vec<[f64; 3]> {
            let clamp = |r: i64| r.clamp(0, self.h as i64 - 1);
            let this = self.decode(clamp(row));
            let above = if self.p.dec[1] > 0.5 { self.decode(clamp(row - 1)) } else { Vec::new() };
            let at = |l: &[[f64; 3]], u: f64| {
                let x = u - 0.5;
                let i = x.floor();
                let f = x - i;
                let w = [
                    ((-0.5 * f + 1.0) * f - 0.5) * f,
                    (1.5 * f - 2.5) * f * f + 1.0,
                    ((-1.5 * f + 2.0) * f + 0.5) * f,
                    (0.5 * f - 0.5) * f * f,
                ];
                let mut s = [0.0; 3];
                for (k, wk) in w.iter().enumerate() {
                    let p = (i as i64 - 1 + k as i64).clamp(0, N as i64 - 1) as usize;
                    for c in 0..3 {
                        s[c] += wk * l[p][c];
                    }
                }
                s
            };
            let hum = self.p.rf[3] as f64;
            (0..N * 2)
                .map(|o| {
                    let u = (o as f64 + 0.5) * 0.5;
                    let mut yuv = at(&this, u);
                    if !above.is_empty() {
                        let b = at(&above, u);
                        yuv[1] = 0.5 * (yuv[1] + b[1]);
                        yuv[2] = 0.5 * (yuv[2] + b[2]);
                    }
                    if hum > 0.0 {
                        let f =
                            1.0 - hum * 0.5 * (0.5 + 0.5 * (TAU * (row as f64 / 312.0 - self.p.lev[0] as f64)).cos());
                        yuv = yuv.map(|v| v * f);
                    }
                    self.tube_light(yuv2rgb(yuv).map(|v| v.clamp(0.0, 1.0)))
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_follow_the_crystals() {
        let c48 = clocks(zx::Model::Spectrum48k);
        assert!(!c48.locked);
        // 283.7516 cycles per line: the broadcast quarter-cycle offset.
        assert!((c48.line_step - 0.7516).abs() < 1e-4, "{}", c48.line_step);
        assert!((c48.cycles_per_px * 352.0 / 0.5 - 445.9).abs() < 0.1);
        let c128 = clocks(zx::Model::Spectrum128k);
        assert!(c128.locked && c128.line_step == 0.0);
        // 8 pixels are 5 whole cycles: the pattern repeats every 8 pixels.
        assert_eq!(c128.cycles_per_px * 8.0, 5.0);
    }

    #[test]
    fn faults_only_where_the_models_had_them() {
        use zx::Model::*;
        assert!(has_jail_bars(Spectrum48k, true) && !has_jail_bars(Spectrum48k, false));
        assert!(has_jail_bars(Spectrum128k, false) && !has_jail_bars(Spectrum128k, true));
        assert!(!has_jail_bars(SpectrumPlus2A, false) && !has_jail_bars(SpectrumPlus3, true));
        assert!(has_colour_bias(Spectrum48k) && !has_colour_bias(Spectrum128k));
    }

    #[test]
    fn the_aerial_slider_is_a_macro() {
        let mut s = SignalCfg::default();
        assert_eq!(aerial(&s, 0.0), [0.0; 4]);
        // All three 0: they follow `rf`; at 0.5 the portable preset's values.
        let [noise, ghost, px, hum] = aerial(&s, 0.5);
        assert!((noise - 0.25).abs() < 1e-6 && (ghost - 0.12).abs() < 1e-6 && (hum - 0.08).abs() < 1e-6 && px == 6.0);
        s.noise = 0.12;
        s.ghost = 0.06;
        s.ghost_px = 5.0;
        assert_eq!(aerial(&s, 0.25), [0.12, 0.06, 5.0, 0.0]);
        // Composite (no aerial): none, whatever the settings.
        assert_eq!(aerial(&s, 0.0), [0.0; 4]);
    }

    #[test]
    fn the_48k_crawls_and_the_128k_stands_still() {
        let mut cfg = crate::config::Config::default();
        cfg.video.filter = Filter::Pal;
        cfg.video.signal.subcarrier = true;
        let ds = super::super::display_settings(&cfg, zx::Model::Spectrum48k);
        let phases: Vec<f32> = (0..4).map(|f| params(&ds, f).comp[3]).collect();
        assert!((phases[1] - 0.48).abs() < 1e-6 && (phases[2] - 0.96).abs() < 1e-6, "{phases:?}");
        // 50 frames are 24 whole cycles (0 and 1 are the same phase).
        let back = params(&ds, 50).comp[3];
        assert!(back.min(1.0 - back) < 1e-5, "{back}");
        let ds = super::super::display_settings(&cfg, zx::Model::Spectrum128k);
        assert!((0..4).all(|f| params(&ds, f).comp[3] == 0.0));
        // The comb falls back to the notch on the 128K.
        cfg.video.signal.decoder = Decoder::Comb;
        assert_eq!(params(&super::super::display_settings(&cfg, zx::Model::Spectrum128k), 0).dec[0], 0.0);
        assert_eq!(params(&super::super::display_settings(&cfg, zx::Model::Spectrum48k), 0).dec[0], 1.0);
    }
}
