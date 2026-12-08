//! Fitting and resampling an image onto the target raster.
//!
//! Separable filtering in linear light with premultiplied alpha; when
//! shrinking, the filter is widened by the scale factor so every source
//! pixel contributes (no aliasing). Transparent pixels and areas outside
//! the picture become the background colour.

use crate::colour::rgb_to_linear;
use crate::colour::to_linear;
use crate::image::Image;

/// How the source image is placed on the target.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Fit {
    /// Fill the target exactly, ignoring the aspect ratio.
    Stretch,
    /// As large as fits, aspect ratio kept, centred; the rest is background.
    #[default]
    Contain,
    /// Cover the whole target, aspect ratio kept, centred; the overflow is cropped.
    Cover,
    /// No scaling: centred, cropped or padded.
    Original,
    /// This rectangle of the source (in source pixels; may extend outside
    /// it) fills the target. The UI's crop/zoom tool.
    Region { x: f32, y: f32, width: f32, height: f32 },
}

/// The resampling filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Filter {
    Nearest,
    /// Area average when shrinking.
    Box,
    Triangle,
    /// Cubic, B=0 C=0.5: sharp, slight ringing.
    CatmullRom,
    /// Cubic, B=C=1/3: softer, almost no ringing.
    Mitchell,
    /// Windowed sinc, 3 lobes: the sharpest.
    #[default]
    Lanczos3,
}

impl Filter {
    fn support(self) -> f32 {
        match self {
            Filter::Nearest | Filter::Box => 0.5,
            Filter::Triangle => 1.0,
            Filter::CatmullRom | Filter::Mitchell => 2.0,
            Filter::Lanczos3 => 3.0,
        }
    }

    fn eval(self, x: f32) -> f32 {
        let x = x.abs();
        match self {
            Filter::Nearest | Filter::Box => {
                if x <= 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            Filter::Triangle => (1.0 - x).max(0.0),
            Filter::CatmullRom => cubic(x, 0.0, 0.5),
            Filter::Mitchell => cubic(x, 1.0 / 3.0, 1.0 / 3.0),
            Filter::Lanczos3 => {
                if x < 1e-6 {
                    1.0
                } else if x < 3.0 {
                    let p = std::f32::consts::PI * x;
                    3.0 * p.sin() * (p / 3.0).sin() / (p * p)
                } else {
                    0.0
                }
            }
        }
    }
}

/// Mitchell-Netravali cubic.
fn cubic(x: f32, b: f32, c: f32) -> f32 {
    if x < 1.0 {
        ((12.0 - 9.0 * b - 6.0 * c) * x * x * x + (-18.0 + 12.0 * b + 6.0 * c) * x * x + (6.0 - 2.0 * b)) / 6.0
    } else if x < 2.0 {
        ((-b - 6.0 * c) * x * x * x + (6.0 * b + 30.0 * c) * x * x + (-12.0 * b - 48.0 * c) * x + (8.0 * b + 24.0 * c))
            / 6.0
    } else {
        0.0
    }
}

/// Taps for one output sample: (first source index, weights), or None
/// when the sample lies outside the source (background).
struct Taps {
    start: Vec<usize>,
    len: Vec<usize>,
    weights: Vec<f32>,
    offset: Vec<usize>,
    inside: Vec<bool>,
}

/// Weights mapping `n_out` samples onto source span [s0, s0 + span) of a
/// source `n_src` long.
fn taps(n_src: usize, s0: f32, span: f32, n_out: usize, filter: Filter) -> Taps {
    let mut t = Taps { start: vec![], len: vec![], weights: vec![], offset: vec![], inside: vec![] };
    let scale = span / n_out as f32;
    let identity = (scale - 1.0).abs() < 1e-6 && s0.fract() == 0.0;
    let fs = scale.max(1.0);
    let support = filter.support() * fs;
    for i in 0..n_out {
        let c = s0 + (i as f32 + 0.5) * scale;
        t.inside.push(c >= 0.0 && c < n_src as f32);
        t.offset.push(t.weights.len());
        if identity || filter == Filter::Nearest {
            let j = (c.floor().max(0.0) as usize).min(n_src - 1);
            t.start.push(j);
            t.len.push(1);
            t.weights.push(1.0);
            continue;
        }
        let lo = (c - support).floor() as i64;
        let hi = (c + support).ceil() as i64;
        // Taps outside the source repeat the edge pixel: gather into the
        // clamped indices so the weight list stays contiguous.
        let first = lo.clamp(0, n_src as i64 - 1) as usize;
        let last = hi.clamp(0, n_src as i64 - 1) as usize;
        let base = t.weights.len();
        t.weights.resize(base + (last - first + 1), 0.0);
        let mut sum = 0.0;
        for j in lo..=hi {
            let w = filter.eval((j as f32 + 0.5 - c) / fs);
            if w == 0.0 {
                continue;
            }
            let k = j.clamp(0, n_src as i64 - 1) as usize - first;
            t.weights[base + k] += w;
            sum += w;
        }
        if sum.abs() < 1e-8 {
            let j = (c.floor().max(0.0) as usize).min(n_src - 1);
            t.weights.truncate(base);
            t.start.push(j);
            t.len.push(1);
            t.weights.push(1.0);
            continue;
        }
        for w in &mut t.weights[base..] {
            *w /= sum;
        }
        t.start.push(first);
        t.len.push(last - first + 1);
    }
    t
}

/// Where the source goes: source rectangle (x, y, w, h) and destination
/// rectangle in target pixels.
fn placement(sw: usize, sh: usize, tw: usize, th: usize, fit: Fit) -> ([f32; 4], [usize; 4]) {
    let (swf, shf, twf, thf) = (sw as f32, sh as f32, tw as f32, th as f32);
    match fit {
        Fit::Stretch => ([0.0, 0.0, swf, shf], [0, 0, tw, th]),
        Fit::Contain => {
            let s = (twf / swf).min(thf / shf);
            let dw = ((swf * s).round() as usize).clamp(1, tw);
            let dh = ((shf * s).round() as usize).clamp(1, th);
            ([0.0, 0.0, swf, shf], [(tw - dw) / 2, (th - dh) / 2, dw, dh])
        }
        Fit::Cover => {
            let s = (twf / swf).max(thf / shf);
            let (w, h) = (twf / s, thf / s);
            ([(swf - w) / 2.0, (shf - h) / 2.0, w, h], [0, 0, tw, th])
        }
        Fit::Original => {
            let (sx, dx, w) = if sw >= tw { ((sw - tw) / 2, 0, tw) } else { (0, (tw - sw) / 2, sw) };
            let (sy, dy, h) = if sh >= th { ((sh - th) / 2, 0, th) } else { (0, (th - sh) / 2, sh) };
            ([sx as f32, sy as f32, w as f32, h as f32], [dx, dy, w, h])
        }
        Fit::Region { x, y, width, height } => ([x, y, width.max(1e-3), height.max(1e-3)], [0, 0, tw, th]),
    }
}

/// Resample `img` onto a `tw` x `th` raster; returns linear RGB.
pub(crate) fn resample(img: &Image, tw: usize, th: usize, fit: Fit, filter: Filter, background: [u8; 3]) -> Vec<[f32; 3]> {
    let bg = rgb_to_linear(background);
    let mut out = vec![bg; tw * th];
    if img.width == 0 || img.height == 0 || tw == 0 || th == 0 {
        return out;
    }
    let (src, dst) = placement(img.width, img.height, tw, th, fit);
    let [dx, dy, dw, dh] = dst;
    let hx = taps(img.width, src[0], src[2], dw, filter);
    let vy = taps(img.height, src[1], src[3], dh, filter);
    // Source rows the vertical taps need.
    let r0 = vy.start.iter().copied().min().unwrap_or(0);
    let r1 = (0..dh).map(|k| vy.start[k] + vy.len[k]).max().unwrap_or(0);
    // Horizontal pass: premultiplied linear RGBA, dw columns per source row.
    let mut mid = vec![[0f32; 4]; dw * (r1 - r0)];
    let mut row = vec![[0f32; 4]; img.width];
    for r in r0..r1 {
        for (x, p) in row.iter_mut().enumerate() {
            let s = img.get(x, r);
            let a = s[3] as f32 / 255.0;
            *p = [to_linear(s[0]) * a, to_linear(s[1]) * a, to_linear(s[2]) * a, a];
        }
        let m = &mut mid[(r - r0) * dw..(r - r0 + 1) * dw];
        for (i, o) in m.iter_mut().enumerate() {
            if !hx.inside[i] {
                continue;
            }
            let w = &hx.weights[hx.offset[i]..hx.offset[i] + hx.len[i]];
            let mut acc = [0f32; 4];
            for (k, &wk) in w.iter().enumerate() {
                let p = row[hx.start[i] + k];
                acc[0] += p[0] * wk;
                acc[1] += p[1] * wk;
                acc[2] += p[2] * wk;
                acc[3] += p[3] * wk;
            }
            *o = acc;
        }
    }
    for k in 0..dh {
        if !vy.inside[k] {
            continue;
        }
        let w = &vy.weights[vy.offset[k]..vy.offset[k] + vy.len[k]];
        let orow = &mut out[(dy + k) * tw + dx..(dy + k) * tw + dx + dw];
        for (i, o) in orow.iter_mut().enumerate() {
            let mut acc = [0f32; 4];
            for (j, &wj) in w.iter().enumerate() {
                let p = mid[(vy.start[k] + j - r0) * dw + i];
                acc[0] += p[0] * wj;
                acc[1] += p[1] * wj;
                acc[2] += p[2] * wj;
                acc[3] += p[3] * wj;
            }
            let a = acc[3].clamp(0.0, 1.0);
            if a >= 1.0 && (acc[3] - 1.0).abs() < 1e-6 {
                *o = [acc[0].clamp(0.0, 1.0), acc[1].clamp(0.0, 1.0), acc[2].clamp(0.0, 1.0)];
            } else {
                *o = [
                    (acc[0] + (1.0 - a) * bg[0]).clamp(0.0, 1.0),
                    (acc[1] + (1.0 - a) * bg[1]).clamp(0.0, 1.0),
                    (acc[2] + (1.0 - a) * bg[2]).clamp(0.0, 1.0),
                ];
            }
        }
    }
    out
}
