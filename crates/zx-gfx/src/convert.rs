//! Image -> Spectrum conversion.
//!
//! Pipeline: fit and resample the image onto the target raster in linear
//! light ([`Prepared`], cacheable while the user only changes quantisation
//! settings); apply brightness/contrast/saturation/gamma; convert every
//! pixel to the perceptual space; for each attribute cell try every
//! allowed (ink, paper) pair and keep the one with the least error; then
//! set the pixels from that pair, plainly, with an ordered (Bayer) pattern
//! or with error diffusion restricted to the pair. See README.md for the
//! details and the reasoning.

use crate::colour::{dist2, luma, oklab, rgb_to_linear, srgb_decode, srgb_encode, ColourSpace};
use crate::image::Image;
use crate::palette::{ulaplus_rgb, PALETTE};
use crate::resample::{resample, Filter, Fit};
use crate::screen::{Attr, Bitmap, HiColourScreen, Screen, UlaPlusScreen, HEIGHT, WIDTH};
use std::time::{Duration, Instant};

/// How pixels are set once a cell's two colours are chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Dither {
    /// Each pixel takes the nearer of the two colours.
    #[default]
    None,
    /// Ordered dithering with a 2x2 / 4x4 / 8x8 Bayer matrix between the
    /// cell's two colours.
    Bayer2,
    Bayer4,
    Bayer8,
    /// Error diffusion (7/16, 3/16, 5/16, 1/16), against the cell's pair.
    FloydSteinberg,
    /// Error diffusion passing on 6/8 of the error (crisper, keeps contrast).
    Atkinson,
}

impl Dither {
    fn bayer_size(self) -> Option<usize> {
        match self {
            Dither::Bayer2 => Some(2),
            Dither::Bayer4 => Some(4),
            Dither::Bayer8 => Some(8),
            _ => None,
        }
    }
}

/// Attribute freedom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Attributes {
    /// Every cell chooses its own ink, paper and bright.
    #[default]
    PerCell,
    /// One ink/paper/bright for the whole picture: no attribute clash at
    /// all (monochrome). `None` chooses the best pair for the image.
    Global(Option<Attr>),
}

/// Which BRIGHT values cells may use (the two colours of a cell share it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum BrightMode {
    #[default]
    PerCell,
    Never,
    Always,
}

/// Which of a cell's two colours becomes the ink (set bits). The picture is
/// the same either way; this decides the bitmap (for sprites drawn with OR,
/// for compression...). Cells of a single colour always have a clear bitmap
/// with that colour as paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum InkRule {
    /// The colour with fewer pixels (ties: the lower colour number).
    #[default]
    Minority,
    /// The darker colour.
    Darker,
    /// The lighter colour.
    Lighter,
}

/// Tone adjustments, applied after resampling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adjust {
    /// Added to the gamma-encoded value; -1..1, 0 = unchanged.
    pub brightness: f32,
    /// Scales the gamma-encoded value around 0.5; 1 = unchanged.
    pub contrast: f32,
    /// Chroma in linear light around the luminance; 0 = grey, 1 = unchanged.
    pub saturation: f32,
    /// Encoded value ^ (1 / gamma); > 1 brightens mid-tones, 1 = unchanged.
    pub gamma: f32,
}

impl Default for Adjust {
    fn default() -> Self {
        Adjust { brightness: 0.0, contrast: 1.0, saturation: 1.0, gamma: 1.0 }
    }
}

impl Adjust {
    pub fn is_identity(&self) -> bool {
        *self == Adjust::default()
    }

    fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let y = luma(c);
        let s = self.saturation;
        let g = 1.0 / self.gamma.max(0.01);
        let f = |v: f32| {
            let e = srgb_encode((y + (v - y) * s).clamp(0.0, 1.0));
            let e = ((e - 0.5) * self.contrast + 0.5 + self.brightness).clamp(0.0, 1.0);
            srgb_decode(if g == 1.0 { e } else { e.powf(g) })
        };
        [f(c[0]), f(c[1]), f(c[2])]
    }
}

/// Conversion settings. `Default` is a good start for photos.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvertOptions {
    pub fit: Fit,
    pub filter: Filter,
    /// Behind transparent pixels and outside the fitted picture.
    pub background: [u8; 3],
    pub adjust: Adjust,
    /// Where colour distances are measured.
    pub colour_space: ColourSpace,
    /// Weight of lightness against chroma in the distance (1 = the space as
    /// is; > 1 keeps more detail, < 1 more colour). Not used with `Srgb`.
    pub luma_weight: f32,
    pub dither: Dither,
    /// How much a cell's choice penalises the visible noise of mixing two
    /// distant colours when dithering: the penalty of a mix t of colours a
    /// and b is `dither_noise * t(1-t) * (ΔL² + 3 ΔC²)` (chroma counts
    /// triple: a red/cyan "grey" looks worse than black/white). 0 = any mix
    /// is as good as a flat colour; 1 = judged at pixel level, i.e. hardly
    /// ever mix. Default 0.2.
    pub dither_noise: f32,
    /// Fraction of the error passed on by error diffusion (0..1).
    pub diffusion: f32,
    /// Alternate the scan direction of error diffusion line by line.
    pub serpentine: bool,
    pub attributes: Attributes,
    pub bright: BrightMode,
    /// Allowed colours (bit n = colour n); 0xFF = all.
    pub colours: u8,
    /// Force this ink colour (0..7) in every cell.
    pub ink: Option<u8>,
    /// Force this paper colour (0..7) in every cell (e.g. black for game screens).
    pub paper: Option<u8>,
    pub ink_rule: InkRule,
    /// ULAplus: palette refinement rounds (each one re-assigns all cells).
    pub ulaplus_iterations: usize,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        ConvertOptions {
            fit: Fit::Contain,
            filter: Filter::Lanczos3,
            background: [0, 0, 0],
            adjust: Adjust::default(),
            colour_space: ColourSpace::Oklab,
            luma_weight: 1.0,
            dither: Dither::None,
            dither_noise: 0.2,
            diffusion: 1.0,
            serpentine: true,
            attributes: Attributes::PerCell,
            bright: BrightMode::PerCell,
            colours: 0xFF,
            ink: None,
            paper: None,
            ink_rule: InkRule::Minority,
            ulaplus_iterations: 8,
        }
    }
}

/// How far the result is from the (resampled, adjusted) source.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ErrorReport {
    /// Mean Oklab ΔE x 100 between source and result after both are blurred
    /// a little (binomial 5-tap, about σ = 1 pixel, in linear light), i.e.
    /// as seen from a normal distance. Dithering lowers this. 0 = exact.
    pub perceived: f32,
    /// Mean per-pixel Oklab ΔE x 100 without the blur.
    pub pixel: f32,
    /// `perceived` per attribute cell, row-major (for clash highlighting).
    pub cells: Vec<f32>,
    /// Cells per row of `cells`.
    pub columns: usize,
    /// Pixel height of a cell (8, or 1 for hi-colour).
    pub cell_height: usize,
}

/// Where the time went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Timings {
    pub resample: Duration,
    pub adjust: Duration,
    /// ULAplus palette optimisation.
    pub palette: Duration,
    /// Choosing each cell's colours.
    pub choose: Duration,
    /// Setting pixels (dithering).
    pub dither: Duration,
    pub metric: Duration,
}

impl Timings {
    pub fn total(&self) -> Duration {
        self.resample + self.adjust + self.palette + self.choose + self.dither + self.metric
    }
}

/// A conversion result.
#[derive(Clone, Debug)]
pub struct Conversion<T> {
    pub result: T,
    pub error: ErrorReport,
    pub timings: Timings,
}

/// The source fitted and resampled onto the target raster, in linear light.
/// Make one per image/fit; convert it again whenever other options change.
#[derive(Clone, Debug)]
pub struct Prepared {
    width: usize,
    height: usize,
    linear: Vec<[f32; 3]>,
    resample_time: Duration,
}

impl Prepared {
    /// Resample onto `width` x `height` (both rounded up to multiples of 8)
    /// using `opts.fit`, `opts.filter` and `opts.background`.
    pub fn new(img: &Image, width: usize, height: usize, opts: &ConvertOptions) -> Prepared {
        let t0 = Instant::now();
        let (w, h) = (width.div_ceil(8) * 8, height.div_ceil(8) * 8);
        let linear = resample(img, w, h, opts.fit, opts.filter, opts.background);
        Prepared { width: w, height: h, linear, resample_time: t0.elapsed() }
    }

    /// For a full screen (256x192).
    pub fn screen(img: &Image, opts: &ConvertOptions) -> Prepared {
        Prepared::new(img, WIDTH, HEIGHT, opts)
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// The resampled pixels, linear-light RGB, row-major.
    pub fn linear(&self) -> &[[f32; 3]] {
        &self.linear
    }

    /// Any-size bitmap with 8x8 attribute cells (standard Spectrum rules).
    pub fn to_bitmap(&self, opts: &ConvertOptions) -> Conversion<Bitmap> {
        self.standard(opts, 8)
    }

    /// A standard screen; the raster must be 256x192.
    pub fn to_screen(&self, opts: &ConvertOptions) -> Conversion<Screen> {
        assert!(self.width == WIDTH && self.height == HEIGHT, "Prepared::to_screen needs a 256x192 raster");
        let c = self.standard(opts, 8);
        Conversion { result: Screen::from_bitmap(&c.result).expect("256x192"), error: c.error, timings: c.timings }
    }

    /// Timex hi-colour (8x1 cells); the raster must be 256x192.
    pub fn to_hicolour(&self, opts: &ConvertOptions) -> Conversion<HiColourScreen> {
        assert!(self.width == WIDTH && self.height == HEIGHT, "Prepared::to_hicolour needs a 256x192 raster");
        let c = self.standard(opts, 1);
        Conversion { result: HiColourScreen::from_bitmap(&c.result).expect("256x192"), error: c.error, timings: c.timings }
    }

    /// ULAplus: optimise a 64-colour palette and per-cell CLUT/ink/paper;
    /// the raster must be 256x192. `attributes`, `bright`, `colours`, `ink`,
    /// `paper` and `ink_rule` do not apply.
    pub fn to_ulaplus(&self, opts: &ConvertOptions) -> Conversion<UlaPlusScreen> {
        assert!(self.width == WIDTH && self.height == HEIGHT, "Prepared::to_ulaplus needs a 256x192 raster");
        let mut timings = Timings { resample: self.resample_time, ..Timings::default() };
        let work = self.work(opts, &mut timings);
        let t0 = Instant::now();
        let palette = optimise_ulaplus(&work, opts);
        timings.palette = t0.elapsed();
        let entries: Vec<Entry> = palette.iter().map(|&v| Entry::new(ulaplus_rgb(v), &work)).collect();
        let pairs = ulaplus_pairs();
        let target = Target { cell_h: 8, entries: &entries, pairs: &pairs, symmetric: false, global: false };
        let (bitmap, result_lin) = quantise(&work, &target, opts, &mut timings, &|i, p| {
            ((i & 7) | (p & 7) << 3 | (i >> 4) << 6) as u8
        });
        let t1 = Instant::now();
        let error = error_report(&work, &result_lin, 8);
        timings.metric = t1.elapsed();
        Conversion {
            result: UlaPlusScreen { screen: Screen::from_bitmap(&bitmap).expect("256x192"), palette },
            error,
            timings,
        }
    }

    fn standard(&self, opts: &ConvertOptions, cell_h: usize) -> Conversion<Bitmap> {
        let mut timings = Timings { resample: self.resample_time, ..Timings::default() };
        let work = self.work(opts, &mut timings);
        let entries: Vec<Entry> = PALETTE.iter().map(|&c| Entry::new(c, &work)).collect();
        let (pairs, symmetric, global) = match opts.attributes {
            Attributes::Global(Some(a)) => {
                (vec![Pair { a: a.ink_index() as usize, b: a.paper_index() as usize }], false, true)
            }
            Attributes::Global(None) => {
                let (p, s) = spectrum_pairs(opts);
                (p, s, true)
            }
            Attributes::PerCell => {
                let (p, s) = spectrum_pairs(opts);
                (p, s, false)
            }
        };
        let target = Target { cell_h, entries: &entries, pairs: &pairs, symmetric, global };
        let (bitmap, result_lin) = quantise(&work, &target, opts, &mut timings, &|i, p| {
            ((i & 7) | (p & 7) << 3 | (i >> 3) << 6) as u8
        });
        let t1 = Instant::now();
        let error = error_report(&work, &result_lin, cell_h);
        timings.metric = t1.elapsed();
        Conversion { result: bitmap, error, timings }
    }

    /// Clash-aware dithering chosen per cell (U5.1): the picture is
    /// quantised plainly, with an ordered 4x4 pattern and with error
    /// diffusion, and every attribute cell keeps the one that is closest
    /// to the source as seen from a distance, plus `dither_noise` times its
    /// pixel-level error (the visible noise). Every cell still has one ink
    /// and one paper (`cell_h` 8: the 48K's rules; 1: Timex 8x1), so there
    /// is no clash by construction; the choice is what each cell's two
    /// colours do. Returns the result and the method of each cell.
    pub fn to_bitmap_auto(&self, opts: &ConvertOptions, cell_h: usize) -> (Conversion<Bitmap>, Vec<Dither>) {
        const CANDIDATES: [Dither; 3] = [Dither::None, Dither::Bayer4, Dither::FloydSteinberg];
        let cell_h = if cell_h == 1 { 1 } else { 8 };
        let mut timings = Timings { resample: self.resample_time, ..Timings::default() };
        let work = self.work(opts, &mut timings);
        let entries: Vec<Entry> = PALETTE.iter().map(|&c| Entry::new(c, &work)).collect();
        let (pairs, symmetric, global) = match opts.attributes {
            Attributes::Global(Some(a)) => (vec![Pair { a: a.ink_index() as usize, b: a.paper_index() as usize }], false, true),
            Attributes::Global(None) => {
                let (p, s) = spectrum_pairs(opts);
                (p, s, true)
            }
            Attributes::PerCell => {
                let (p, s) = spectrum_pairs(opts);
                (p, s, false)
            }
        };
        let target = Target { cell_h, entries: &entries, pairs: &pairs, symmetric, global };
        let attr_of = |i: usize, p: usize| ((i & 7) | (p & 7) << 3 | (i >> 3) << 6) as u8;
        let runs: Vec<(Bitmap, Vec<[f32; 3]>, Vec<f32>)> = CANDIDATES
            .iter()
            .map(|&d| {
                let o = ConvertOptions { dither: d, ..opts.clone() };
                let (bm, lin) = quantise(&work, &target, &o, &mut timings, &attr_of);
                let score = cell_scores(&work, &lin, cell_h, opts.dither_noise);
                (bm, lin, score)
            })
            .collect();
        let (w, h) = (work.w, work.h);
        let cols = w / 8;
        let rows = h / cell_h;
        let mut bm = runs[0].0.clone();
        let mut lin = runs[0].1.clone();
        let mut methods = vec![Dither::None; cols * rows];
        for cy in 0..rows {
            for cx in 0..cols {
                let c = cy * cols + cx;
                // Ties keep the simpler method (the earlier candidate).
                let best = (0..runs.len()).fold(0, |b, k| if runs[k].2[c] < runs[b].2[c] { k } else { b });
                methods[c] = CANDIDATES[best];
                if best == 0 {
                    continue;
                }
                let src = &runs[best];
                bm.attrs[c] = src.0.attrs[c];
                for y in cy * cell_h..(cy + 1) * cell_h {
                    bm.bits[y * cols + cx] = src.0.bits[y * cols + cx];
                    for x in cx * 8..cx * 8 + 8 {
                        lin[y * w + x] = src.1[y * w + x];
                    }
                }
            }
        }
        let t1 = Instant::now();
        let error = error_report(&work, &lin, cell_h);
        timings.metric = t1.elapsed();
        (Conversion { result: bm, error, timings }, methods)
    }

    fn work(&self, opts: &ConvertOptions, timings: &mut Timings) -> Work {
        let t0 = Instant::now();
        let lin: Vec<[f32; 3]> = if opts.adjust.is_identity() {
            self.linear.clone()
        } else {
            self.linear.iter().map(|&c| opts.adjust.apply(c)).collect()
        };
        let space = opts.colour_space;
        let lw = if space == ColourSpace::Srgb { 1.0 } else { opts.luma_weight };
        let pc = lin.iter().map(|&c| percept(space, lw, c)).collect();
        timings.adjust = t0.elapsed();
        Work { w: self.width, h: self.height, lin, pc, space, lw }
    }
}

/// Convert to a standard screen (256x192, 8x8 attributes).
pub fn convert(img: &Image, opts: &ConvertOptions) -> Conversion<Screen> {
    Prepared::screen(img, opts).to_screen(opts)
}

/// Convert to a Timex hi-colour screen (8x1 attributes).
pub fn convert_hicolour(img: &Image, opts: &ConvertOptions) -> Conversion<HiColourScreen> {
    Prepared::screen(img, opts).to_hicolour(opts)
}

/// Convert to a ULAplus screen (64-colour palette chosen for the image).
pub fn convert_ulaplus(img: &Image, opts: &ConvertOptions) -> Conversion<UlaPlusScreen> {
    Prepared::screen(img, opts).to_ulaplus(opts)
}

/// Convert to a bitmap of any size (rounded up to multiples of 8) with 8x8
/// cells: sprite sheets, tile sets. With `Fit::Region { x: 0, y: 0, width,
/// height }` and the image's own size the pixels map 1:1.
pub fn convert_bitmap(img: &Image, width: usize, height: usize, opts: &ConvertOptions) -> Conversion<Bitmap> {
    Prepared::new(img, width, height, opts).to_bitmap(opts)
}

// ------------------------------------------------------------------ internals

struct Work {
    w: usize,
    h: usize,
    lin: Vec<[f32; 3]>,
    pc: Vec<[f32; 3]>,
    space: ColourSpace,
    lw: f32,
}

#[inline]
fn percept(space: ColourSpace, lw: f32, c: [f32; 3]) -> [f32; 3] {
    let mut p = space.from_linear(c);
    p[0] *= lw;
    p
}

/// A palette colour in both spaces.
#[derive(Clone, Copy, Debug)]
struct Entry {
    lin: [f32; 3],
    pc: [f32; 3],
}

impl Entry {
    fn new(rgb: [u8; 3], work: &Work) -> Entry {
        let lin = rgb_to_linear(rgb);
        Entry { lin, pc: percept(work.space, work.lw, lin) }
    }
}

/// Candidate colours of a cell: entry `a` for set bits (ink), `b` for clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pair {
    a: usize,
    b: usize,
}

struct Target<'a> {
    cell_h: usize,
    entries: &'a [Entry],
    pairs: &'a [Pair],
    /// Ink and paper may be swapped (inverting the cell's bits).
    symmetric: bool,
    /// One pair for the whole picture.
    global: bool,
}

fn spectrum_pairs(opts: &ConvertOptions) -> (Vec<Pair>, bool) {
    let brights: &[usize] = match opts.bright {
        BrightMode::PerCell => &[0, 8],
        BrightMode::Never => &[0],
        BrightMode::Always => &[8],
    };
    let mask = if opts.colours == 0 { 0xFF } else { opts.colours };
    let allowed: Vec<usize> = (0..8).filter(|c| mask & (1 << c) != 0).collect();
    let mut pairs = Vec::new();
    let symmetric = opts.ink.is_none() && opts.paper.is_none();
    for &b in brights {
        match (opts.ink, opts.paper) {
            (None, None) => {
                for (k, &i) in allowed.iter().enumerate() {
                    for &p in &allowed[k + 1..] {
                        pairs.push(Pair { a: b + i, b: b + p });
                    }
                }
                if allowed.len() == 1 {
                    pairs.push(Pair { a: b + allowed[0], b: b + allowed[0] });
                }
            }
            (Some(i), None) => {
                for &p in &allowed {
                    pairs.push(Pair { a: b + (i & 7) as usize, b: b + p });
                }
            }
            (None, Some(p)) => {
                for &i in &allowed {
                    pairs.push(Pair { a: b + i, b: b + (p & 7) as usize });
                }
            }
            (Some(i), Some(p)) => pairs.push(Pair { a: b + (i & 7) as usize, b: b + (p & 7) as usize }),
        }
    }
    (pairs, symmetric)
}

fn ulaplus_pairs() -> Vec<Pair> {
    let mut v = Vec::with_capacity(256);
    for clut in 0..4 {
        for i in 0..8 {
            for p in 0..8 {
                v.push(Pair { a: clut * 16 + i, b: clut * 16 + 8 + p });
            }
        }
    }
    v
}

/// Weight of chroma against lightness differences in the dither noise penalty.
const CHROMA_NOISE: f32 = 3.0;

/// Per-pair tables for judging dithered mixes: the perceptual coordinates
/// of `levels + 1` linear-light mixes from a to b, and the noise penalty
/// of each mix.
struct MixTable {
    levels: usize,
    dir: Vec<[f32; 3]>,
    inv: Vec<f32>,
    tab: Vec<([f32; 3], f32)>,
}

impl MixTable {
    fn new(work: &Work, entries: &[Entry], pairs: &[Pair], levels: usize, noise: f32) -> MixTable {
        let mut t = MixTable { levels, dir: vec![], inv: vec![], tab: vec![] };
        for p in pairs {
            let (a, b) = (entries[p.a], entries[p.b]);
            let dir = [b.lin[0] - a.lin[0], b.lin[1] - a.lin[1], b.lin[2] - a.lin[2]];
            let len2 = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
            t.dir.push(dir);
            t.inv.push(if len2 > 1e-12 { 1.0 / len2 } else { 0.0 });
            // Chroma noise (two hues side by side, e.g. a red/cyan grey)
            // looks worse than lightness noise of the same size.
            let kappa = if work.space == ColourSpace::Srgb { 1.0 } else { CHROMA_NOISE };
            let spread = (a.pc[0] - b.pc[0]).powi(2) + kappa * ((a.pc[1] - b.pc[1]).powi(2) + (a.pc[2] - b.pc[2]).powi(2));
            for k in 0..=levels {
                let f = k as f32 / levels as f32;
                let m = [a.lin[0] + dir[0] * f, a.lin[1] + dir[1] * f, a.lin[2] + dir[2] * f];
                let pc = if k == 0 {
                    a.pc
                } else if k == levels {
                    b.pc
                } else {
                    percept(work.space, work.lw, m)
                };
                t.tab.push((pc, noise * f * (1.0 - f) * spread));
            }
        }
        t
    }
}

/// Fraction of the way from `a` to `a + dir` of the projection of `p`.
#[inline]
fn project(p: [f32; 3], a: [f32; 3], dir: [f32; 3], inv: f32) -> f32 {
    (((p[0] - a[0]) * dir[0] + (p[1] - a[1]) * dir[1] + (p[2] - a[2]) * dir[2]) * inv).clamp(0.0, 1.0)
}

fn bayer(n: usize) -> Vec<f32> {
    let mut m = vec![0usize];
    let mut size = 1;
    while size < n {
        let mut next = vec![0; size * size * 4];
        for y in 0..size {
            for x in 0..size {
                let v = 4 * m[y * size + x];
                next[y * 2 * size + x] = v;
                next[y * 2 * size + x + size] = v + 2;
                next[(y + size) * 2 * size + x] = v + 3;
                next[(y + size) * 2 * size + x + size] = v + 1;
            }
        }
        m = next;
        size *= 2;
    }
    m.iter().map(|&v| (v as f32 + 0.5) / (n * n) as f32).collect()
}

/// Choose each cell's pair, set the pixels, build the bitmap. Returns the
/// bitmap and the result's linear colours (for the error metric).
fn quantise(
    work: &Work,
    t: &Target,
    opts: &ConvertOptions,
    timings: &mut Timings,
    attr_of: &dyn Fn(usize, usize) -> u8,
) -> (Bitmap, Vec<[f32; 3]>) {
    let t0 = Instant::now();
    let chosen = choose(work, t, opts);
    timings.choose = t0.elapsed();
    let t1 = Instant::now();
    let sel = set_pixels(work, t, &chosen, opts);
    let out = assemble(work, t, &chosen, &sel, opts, attr_of);
    timings.dither = t1.elapsed();
    out
}

fn mix_levels(d: Dither) -> Option<usize> {
    match d {
        Dither::None => None,
        Dither::Bayer2 => Some(4),
        Dither::Bayer4 => Some(16),
        Dither::Bayer8 => Some(64),
        Dither::FloydSteinberg | Dither::Atkinson => Some(32),
    }
}

/// Index into `t.pairs` for every cell.
fn choose(work: &Work, t: &Target, opts: &ConvertOptions) -> Vec<usize> {
    let cols = work.w / 8;
    let rows = work.h / t.cell_h;
    let n = 8 * t.cell_h;
    let ne = t.entries.len();
    let np = t.pairs.len();
    let mix = mix_levels(opts.dither).map(|l| MixTable::new(work, t.entries, t.pairs, l, opts.dither_noise));
    let mut lin = [[0f32; 3]; 64];
    let mut pc = [[0f32; 3]; 64];
    let mut d = vec![0f32; ne * 64];
    let mut errs = vec![0f32; np];
    let mut totals = vec![0f64; np];
    let mut chosen = vec![0usize; cols * rows];
    for cy in 0..rows {
        for cx in 0..cols {
            for yy in 0..t.cell_h {
                let base = (cy * t.cell_h + yy) * work.w + cx * 8;
                lin[yy * 8..yy * 8 + 8].copy_from_slice(&work.lin[base..base + 8]);
                pc[yy * 8..yy * 8 + 8].copy_from_slice(&work.pc[base..base + 8]);
            }
            match &mix {
                None => {
                    for e in 0..ne {
                        let ep = t.entries[e].pc;
                        for k in 0..n {
                            d[e * 64 + k] = dist2(pc[k], ep);
                        }
                    }
                    for (pi, p) in t.pairs.iter().enumerate() {
                        let da = &d[p.a * 64..p.a * 64 + n];
                        let db = &d[p.b * 64..p.b * 64 + n];
                        errs[pi] = da.iter().zip(db).map(|(x, y)| x.min(*y)).sum();
                    }
                }
                Some(m) => {
                    let lv = m.levels as f32;
                    for (pi, p) in t.pairs.iter().enumerate() {
                        let a = t.entries[p.a].lin;
                        let (dir, inv) = (m.dir[pi], m.inv[pi]);
                        let tab = &m.tab[pi * (m.levels + 1)..(pi + 1) * (m.levels + 1)];
                        let mut s = 0.0;
                        for k in 0..n {
                            let f = project(lin[k], a, dir, inv);
                            let (mp, noise) = tab[(f * lv + 0.5) as usize];
                            s += dist2(pc[k], mp) + noise;
                        }
                        errs[pi] = s;
                    }
                }
            }
            if t.global {
                for (tot, e) in totals.iter_mut().zip(&errs) {
                    *tot += *e as f64;
                }
            } else {
                let mut best = 0;
                for pi in 1..np {
                    if errs[pi] < errs[best] {
                        best = pi;
                    }
                }
                chosen[cy * cols + cx] = best;
            }
        }
    }
    if t.global {
        let mut best = 0;
        for pi in 1..np {
            if totals[pi] < totals[best] {
                best = pi;
            }
        }
        chosen.fill(best);
    }
    chosen
}

/// 1 where the pixel takes the pair's `a` (ink) colour.
fn set_pixels(work: &Work, t: &Target, chosen: &[usize], opts: &ConvertOptions) -> Vec<u8> {
    let (w, h) = (work.w, work.h);
    let cols = w / 8;
    let cell = |x: usize, y: usize| chosen[(y / t.cell_h) * cols + x / 8];
    let mut sel = vec![0u8; w * h];
    match opts.dither {
        Dither::None => {
            for y in 0..h {
                for x in 0..w {
                    let p = t.pairs[cell(x, y)];
                    let c = work.pc[y * w + x];
                    sel[y * w + x] = (dist2(c, t.entries[p.a].pc) <= dist2(c, t.entries[p.b].pc)) as u8;
                }
            }
        }
        Dither::Bayer2 | Dither::Bayer4 | Dither::Bayer8 => {
            let n = opts.dither.bayer_size().unwrap();
            let m = bayer(n);
            for y in 0..h {
                for x in 0..w {
                    let p = t.pairs[cell(x, y)];
                    let (a, b) = (t.entries[p.a].lin, t.entries[p.b].lin);
                    let dir = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let len2 = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
                    let f = if len2 > 1e-12 { project(work.lin[y * w + x], a, dir, 1.0 / len2) } else { 0.0 };
                    sel[y * w + x] = (f <= m[(y % n) * n + x % n]) as u8;
                }
            }
        }
        Dither::FloydSteinberg | Dither::Atkinson => {
            const FS: [(isize, usize, f32); 4] =
                [(1, 0, 7.0 / 16.0), (-1, 1, 3.0 / 16.0), (0, 1, 5.0 / 16.0), (1, 1, 1.0 / 16.0)];
            const AT: [(isize, usize, f32); 6] =
                [(1, 0, 0.125), (2, 0, 0.125), (-1, 1, 0.125), (0, 1, 0.125), (1, 1, 0.125), (0, 2, 0.125)];
            let kernel: &[(isize, usize, f32)] = if opts.dither == Dither::Atkinson { &AT } else { &FS };
            let strength = opts.diffusion.clamp(0.0, 1.0);
            let mut buf = work.lin.clone();
            for y in 0..h {
                let rev = opts.serpentine && y % 2 == 1;
                for i in 0..w {
                    let x = if rev { w - 1 - i } else { i };
                    let p = t.pairs[cell(x, y)];
                    let (a, b) = (t.entries[p.a].lin, t.entries[p.b].lin);
                    let dir = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let len2 = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
                    // Only the part of the error the pair can express is
                    // kept: the target is projected onto the segment a-b,
                    // and the error is the distance along it.
                    let f = if len2 > 1e-12 { project(buf[y * w + x], a, dir, 1.0 / len2) } else { 0.0 };
                    let pick_b = f > 0.5;
                    sel[y * w + x] = (!pick_b) as u8;
                    let e = (f - if pick_b { 1.0 } else { 0.0 }) * strength;
                    if e == 0.0 {
                        continue;
                    }
                    let err = [dir[0] * e, dir[1] * e, dir[2] * e];
                    for &(dx, dy, wt) in kernel {
                        let xx = x as isize + if rev { -dx } else { dx };
                        let yy = y + dy;
                        if xx < 0 || xx >= w as isize || yy >= h {
                            continue;
                        }
                        let q = &mut buf[yy * w + xx as usize];
                        q[0] += err[0] * wt;
                        q[1] += err[1] * wt;
                        q[2] += err[2] * wt;
                    }
                }
            }
        }
    }
    sel
}

/// Orientation (which colour is ink), bitmap and attributes.
fn assemble(
    work: &Work,
    t: &Target,
    chosen: &[usize],
    sel: &[u8],
    opts: &ConvertOptions,
    attr_of: &dyn Fn(usize, usize) -> u8,
) -> (Bitmap, Vec<[f32; 3]>) {
    let (w, h) = (work.w, work.h);
    let cols = w / 8;
    let rows = h / t.cell_h;
    let n = 8 * t.cell_h;
    let mut bm = Bitmap::new(w, h, t.cell_h, Attr(0));
    let mut result = vec![[0f32; 3]; w * h];
    let prefer_swap = |a: usize, b: usize, ones: usize, total: usize| -> bool {
        let (la, lb) = (luma(t.entries[a].lin), luma(t.entries[b].lin));
        match opts.ink_rule {
            InkRule::Minority => 2 * ones > total || (2 * ones == total && a > b),
            InkRule::Darker => la > lb,
            InkRule::Lighter => la < lb,
        }
    };
    // One orientation for the whole picture in global mode.
    let global_swap = if t.global && t.symmetric {
        let p = t.pairs[chosen[0]];
        let ones = sel.iter().filter(|&&s| s != 0).count();
        prefer_swap(p.a, p.b, ones, sel.len())
    } else {
        false
    };
    for cy in 0..rows {
        for cx in 0..cols {
            let p = t.pairs[chosen[cy * cols + cx]];
            let px = |k: usize| (cy * t.cell_h + k / 8) * w + cx * 8 + k % 8;
            let ones = (0..n).filter(|&k| sel[px(k)] != 0).count();
            let swap = if t.global {
                global_swap
            } else if t.symmetric {
                if ones == n {
                    true
                } else if ones == 0 {
                    false
                } else {
                    prefer_swap(p.a, p.b, ones, n)
                }
            } else {
                false
            };
            let (ink, paper) = if swap { (p.b, p.a) } else { (p.a, p.b) };
            bm.attrs[cy * cols + cx] = attr_of(ink, paper);
            for k in 0..n {
                let i = px(k);
                let is_a = sel[i] != 0;
                let on = is_a != swap;
                if on {
                    bm.bits[(i / w) * cols + (i % w) / 8] |= 0x80 >> (i % 8);
                }
                result[i] = t.entries[if is_a { p.a } else { p.b }].lin;
            }
        }
    }
    (bm, result)
}

/// Binomial [1 4 6 4 1] / 16 blur, separable, edges clamped.
fn blur(src: &[[f32; 3]], w: usize, h: usize) -> Vec<[f32; 3]> {
    const K: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
    let mut tmp = vec![[0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 3];
            for (j, &k) in K.iter().enumerate() {
                let xx = (x as isize + j as isize - 2).clamp(0, w as isize - 1) as usize;
                let p = src[y * w + xx];
                acc[0] += p[0] * k;
                acc[1] += p[1] * k;
                acc[2] += p[2] * k;
            }
            tmp[y * w + x] = acc;
        }
    }
    let mut out = vec![[0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 3];
            for (j, &k) in K.iter().enumerate() {
                let yy = (y as isize + j as isize - 2).clamp(0, h as isize - 1) as usize;
                let p = tmp[yy * w + x];
                acc[0] += p[0] * k;
                acc[1] += p[1] * k;
                acc[2] += p[2] * k;
            }
            out[y * w + x] = acc;
        }
    }
    out
}

/// Each cell's error as seen from a distance plus `noise` times its error
/// pixel by pixel (the auto dither's score).
fn cell_scores(work: &Work, result: &[[f32; 3]], cell_h: usize, noise: f32) -> Vec<f32> {
    let (w, h) = (work.w, work.h);
    let cols = w / 8;
    let bs = blur(&work.lin, w, h);
    let br = blur(result, w, h);
    let mut cells = vec![0f32; cols * (h / cell_h)];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let d = dist2(oklab(bs[i]), oklab(br[i])).sqrt();
            let dp = dist2(oklab(work.lin[i]), oklab(result[i])).sqrt();
            cells[(y / cell_h) * cols + x / 8] += d + noise * dp;
        }
    }
    cells
}

fn error_report(work: &Work, result: &[[f32; 3]], cell_h: usize) -> ErrorReport {
    let (w, h) = (work.w, work.h);
    let cols = w / 8;
    let rows = h / cell_h;
    let bs = blur(&work.lin, w, h);
    let br = blur(result, w, h);
    let reuse = work.space == ColourSpace::Oklab && work.lw == 1.0;
    let mut cells = vec![0f32; cols * rows];
    let (mut perceived, mut pixel) = (0f64, 0f64);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let d = if bs[i] == br[i] { 0.0 } else { dist2(oklab(bs[i]), oklab(br[i])).sqrt() * 100.0 };
            let src_ok = if reuse { work.pc[i] } else { oklab(work.lin[i]) };
            let dp = if work.lin[i] == result[i] { 0.0 } else { dist2(src_ok, oklab(result[i])).sqrt() * 100.0 };
            perceived += d as f64;
            pixel += dp as f64;
            cells[(y / cell_h) * cols + x / 8] += d;
        }
    }
    let n = (8 * cell_h) as f32;
    for c in &mut cells {
        *c /= n;
    }
    let total = (w * h) as f64;
    ErrorReport {
        perceived: (perceived / total) as f32,
        pixel: (pixel / total) as f32,
        cells,
        columns: cols,
        cell_height: cell_h,
    }
}

// ------------------------------------------------------------------ ULAplus

/// Weighted k-means with deterministic farthest-point seeding.
fn kmeans<const D: usize>(pts: &[[f32; D]], wts: &[f32], k: usize, iters: usize) -> (Vec<[f32; D]>, Vec<usize>) {
    let d2 = |a: &[f32; D], b: &[f32; D]| a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>();
    if pts.is_empty() {
        return (vec![[0.0; D]; k], vec![]);
    }
    let mut centres: Vec<[f32; D]> = Vec::with_capacity(k);
    let first = (0..pts.len()).fold(0, |b, i| if wts[i] > wts[b] { i } else { b });
    centres.push(pts[first]);
    let mut mind: Vec<f32> = pts.iter().map(|p| d2(p, &centres[0])).collect();
    while centres.len() < k {
        let far = (0..pts.len()).fold(0, |b, i| if wts[i] * mind[i] > wts[b] * mind[b] { i } else { b });
        let c = pts[far];
        centres.push(c);
        for (i, p) in pts.iter().enumerate() {
            mind[i] = mind[i].min(d2(p, &c));
        }
    }
    let mut assign = vec![0usize; pts.len()];
    for _ in 0..iters {
        let mut changed = false;
        for (i, p) in pts.iter().enumerate() {
            let mut best = (f32::MAX, 0);
            for (j, c) in centres.iter().enumerate() {
                let d = d2(p, c);
                if d < best.0 {
                    best = (d, j);
                }
            }
            if assign[i] != best.1 {
                assign[i] = best.1;
                changed = true;
            }
        }
        let mut sums = vec![[0f64; D]; k];
        let mut ws = vec![0f64; k];
        for (i, p) in pts.iter().enumerate() {
            let j = assign[i];
            ws[j] += wts[i] as f64;
            for c in 0..D {
                sums[j][c] += (p[c] * wts[i]) as f64;
            }
        }
        for j in 0..k {
            if ws[j] > 0.0 {
                for c in 0..D {
                    centres[j][c] = (sums[j][c] / ws[j]) as f32;
                }
            }
        }
        if !changed {
            break;
        }
    }
    (centres, assign)
}

/// Choose a 64-entry ULAplus palette for the picture: per-cell two-colour
/// clustering, cells grouped into the 4 CLUTs, 8 inks + 8 papers per CLUT,
/// then alternating refinement (assign every cell its best CLUT/ink/paper,
/// move every entry to the GRB332 colour nearest the mean of its pixels).
fn optimise_ulaplus(work: &Work, opts: &ConvertOptions) -> [u8; 64] {
    let (w, h) = (work.w, work.h);
    let cols = w / 8;
    let ncell = cols * (h / 8);
    let grb: Vec<Entry> = (0..=255u8).map(|v| Entry::new(ulaplus_rgb(v), work)).collect();
    let nearest = |p: [f32; 3]| -> u8 {
        let mut best = (f32::MAX, 0u8);
        for (v, e) in grb.iter().enumerate() {
            let d = dist2(p, e.pc);
            if d < best.0 {
                best = (d, v as u8);
            }
        }
        best.1
    };
    let cell_px = |c: usize, k: usize| ((c / cols) * 8 + k / 8) * w + (c % cols) * 8 + k % 8;

    // 1. Two clusters per cell: (dark, light) centroids and their sizes.
    let mut feats = Vec::with_capacity(ncell);
    let mut dark = Vec::with_capacity(ncell);
    let mut light = Vec::with_capacity(ncell);
    for c in 0..ncell {
        let px: Vec<usize> = (0..64).map(|k| cell_px(c, k)).collect();
        let lum = |i: usize| luma(work.lin[i]);
        let lo = *px.iter().min_by(|&&a, &&b| lum(a).total_cmp(&lum(b))).unwrap();
        let hi = *px.iter().max_by(|&&a, &&b| lum(a).total_cmp(&lum(b))).unwrap();
        let (mut c0, mut c1) = (work.pc[lo], work.pc[hi]);
        let (mut n0, mut n1) = (0usize, 0usize);
        for _ in 0..4 {
            let (mut s0, mut s1) = ([0f32; 3], [0f32; 3]);
            n0 = 0;
            n1 = 0;
            for &i in &px {
                let p = work.pc[i];
                if dist2(p, c0) <= dist2(p, c1) {
                    n0 += 1;
                    (0..3).for_each(|j| s0[j] += p[j]);
                } else {
                    n1 += 1;
                    (0..3).for_each(|j| s1[j] += p[j]);
                }
            }
            if n0 > 0 {
                c0 = s0.map(|v| v / n0 as f32);
            }
            if n1 > 0 {
                c1 = s1.map(|v| v / n1 as f32);
            }
        }
        if n1 == 0 {
            c1 = c0;
        }
        feats.push([c0[0], c0[1], c0[2], c1[0], c1[1], c1[2]]);
        dark.push((c0, n0.max(1) as f32));
        light.push((c1, n1.max(1) as f32));
    }

    // 2. Cells into 4 groups (CLUTs); 3. 8 inks and 8 papers per group.
    let ones = vec![1f32; ncell];
    let (_, groups) = kmeans(&feats, &ones, 4, 12);
    let mut palette = [0u8; 64];
    for g in 0..4 {
        for (role, set) in [(0usize, &dark), (8usize, &light)] {
            let members: Vec<usize> = (0..ncell).filter(|&c| groups[c] == g).collect();
            let pts: Vec<[f32; 3]> = members.iter().map(|&c| set[c].0).collect();
            let wts: Vec<f32> = members.iter().map(|&c| set[c].1).collect();
            let (centres, _) = kmeans(&pts, &wts, 8, 10);
            for (i, c) in centres.iter().enumerate() {
                palette[g * 16 + role + i] = nearest(*c);
            }
        }
    }

    // 4. Refinement.
    let pairs = ulaplus_pairs();
    let plain = ConvertOptions { dither: Dither::None, ..opts.clone() };
    let mut best = (f64::MAX, palette);
    for _ in 0..opts.ulaplus_iterations.max(1) {
        let entries: Vec<Entry> = palette.iter().map(|&v| grb[v as usize]).collect();
        let t = Target { cell_h: 8, entries: &entries, pairs: &pairs, symmetric: false, global: false };
        let chosen = choose(work, &t, &plain);
        let mut sums = vec![[0f64; 3]; 64];
        let mut counts = vec![0usize; 64];
        let mut total = 0f64;
        let mut worst: Vec<(f32, usize)> = Vec::with_capacity(w * h);
        for (c, &pi) in chosen.iter().enumerate() {
            let p = pairs[pi];
            for k in 0..64 {
                let i = cell_px(c, k);
                let (da, db) = (dist2(work.pc[i], entries[p.a].pc), dist2(work.pc[i], entries[p.b].pc));
                let (e, d) = if da <= db { (p.a, da) } else { (p.b, db) };
                total += d as f64;
                counts[e] += 1;
                (0..3).for_each(|j| sums[e][j] += work.pc[i][j] as f64);
                worst.push((d, i));
            }
        }
        if total < best.0 {
            best = (total, palette);
        }
        // Unused entries take the colours of the worst-matched pixels.
        worst.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut seeds = worst.iter().map(|&(_, i)| nearest(work.pc[i]));
        let mut next = palette;
        for e in 0..64 {
            next[e] = if counts[e] > 0 {
                let n = counts[e] as f64;
                nearest([(sums[e][0] / n) as f32, (sums[e][1] / n) as f32, (sums[e][2] / n) as f32])
            } else {
                seeds.next().unwrap_or(palette[e])
            };
        }
        if next == palette {
            break;
        }
        palette = next;
    }
    best.1
}
