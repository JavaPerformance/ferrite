//! Reading 1-bpp graphics out of colour images: which colour is ink, which
//! is transparent, which is "mask" (opaque paper).

use crate::image::Image;
use crate::palette::nearest_spectrum;
use crate::screen::Attr;
use std::collections::HashMap;

/// What an image pixel becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PixelClass {
    /// Set pixel (and opaque).
    Ink,
    /// Clear but part of the sprite (inside the mask).
    Paper,
    /// Outside the sprite (mask clear).
    Transparent,
}

/// How to read sprites, tiles and fonts out of an image.
///
/// A pixel whose alpha is below 128 is transparent. Otherwise its colour is
/// looked up in `ink`, `paper` and `transparent` (in that order, each
/// within `tolerance` per channel); colours in none of the lists get the
/// class `other`, or, when `other` is `None`, the most common such colour
/// in the region is paper and every other one ink (so black-on-white and
/// white-on-black art both work without configuration).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelRules {
    /// Sprite colours (set pixels).
    pub ink: Vec<[u8; 3]>,
    /// Mask colours: inside the sprite but not set (e.g. a black outline
    /// drawn in a separate colour so it becomes part of the mask only).
    pub paper: Vec<[u8; 3]>,
    /// Transparent colours (a key colour such as magenta).
    pub transparent: Vec<[u8; 3]>,
    pub other: Option<PixelClass>,
    /// Allowed per-channel difference when matching a listed colour.
    pub tolerance: u8,
    /// Image pixels per Spectrum pixel (2 for a double-size screenshot);
    /// the centre pixel of each block is read.
    pub scale: usize,
    /// Give sprites/tiles per-cell attributes: the nearest Spectrum colours
    /// to the most common ink and paper colours of each 8x8 cell.
    pub attributes: bool,
}

impl Default for PixelRules {
    fn default() -> Self {
        PixelRules {
            ink: vec![],
            paper: vec![],
            transparent: vec![],
            other: None,
            tolerance: 0,
            scale: 1,
            attributes: false,
        }
    }
}

impl PixelRules {
    pub fn new() -> PixelRules {
        PixelRules::default()
    }
    pub fn ink(mut self, c: [u8; 3]) -> Self {
        self.ink.push(c);
        self
    }
    pub fn paper(mut self, c: [u8; 3]) -> Self {
        self.paper.push(c);
        self
    }
    pub fn transparent(mut self, c: [u8; 3]) -> Self {
        self.transparent.push(c);
        self
    }
    pub fn other(mut self, class: PixelClass) -> Self {
        self.other = Some(class);
        self
    }
    pub fn scale(mut self, s: usize) -> Self {
        self.scale = s.max(1);
        self
    }
    pub fn tolerance(mut self, t: u8) -> Self {
        self.tolerance = t;
        self
    }
    pub fn with_attributes(mut self) -> Self {
        self.attributes = true;
        self
    }

    fn matches(&self, list: &[[u8; 3]], c: [u8; 3]) -> bool {
        let t = self.tolerance as i32;
        list.iter().any(|l| (0..3).all(|i| (l[i] as i32 - c[i] as i32).abs() <= t))
    }

    /// The image pixel standing for Spectrum pixel (x, y) of a region whose
    /// top-left image pixel is (ox, oy); None outside the image.
    fn sample(&self, img: &Image, ox: usize, oy: usize, x: usize, y: usize) -> Option<[u8; 4]> {
        let s = self.scale.max(1);
        let (ix, iy) = (ox + x * s + s / 2, oy + y * s + s / 2);
        (ix < img.width && iy < img.height).then(|| img.get(ix, iy))
    }

    /// Classify a `w` x `h` (Spectrum pixels) region whose top-left image
    /// pixel is (ox, oy). Returns the classes and the RGB of every pixel
    /// (pixels outside the image are transparent).
    pub fn classify(&self, img: &Image, ox: usize, oy: usize, w: usize, h: usize) -> (Vec<PixelClass>, Vec<[u8; 3]>) {
        let mut rgb = Vec::with_capacity(w * h);
        let mut classes = Vec::with_capacity(w * h);
        let mut unlisted: HashMap<[u8; 3], (usize, usize)> = HashMap::new();
        for y in 0..h {
            for x in 0..w {
                let p = self.sample(img, ox, oy, x, y);
                let (class, c) = match p {
                    None => (Some(PixelClass::Transparent), [0, 0, 0]),
                    Some(p) if p[3] < 128 => (Some(PixelClass::Transparent), [p[0], p[1], p[2]]),
                    Some(p) => {
                        let c = [p[0], p[1], p[2]];
                        let class = if self.matches(&self.ink, c) {
                            Some(PixelClass::Ink)
                        } else if self.matches(&self.paper, c) {
                            Some(PixelClass::Paper)
                        } else if self.matches(&self.transparent, c) {
                            Some(PixelClass::Transparent)
                        } else {
                            self.other
                        };
                        if class.is_none() {
                            let n = unlisted.len();
                            unlisted.entry(c).or_insert((0, n)).0 += 1;
                        }
                        (class, c)
                    }
                };
                classes.push(class);
                rgb.push(c);
            }
        }
        // Most common unlisted colour = paper; ties go to the one seen first.
        let paper = unlisted.iter().max_by(|a, b| a.1 .0.cmp(&b.1 .0).then(b.1 .1.cmp(&a.1 .1))).map(|(c, _)| *c);
        let classes = classes
            .iter()
            .zip(&rgb)
            .map(|(cl, c)| {
                cl.unwrap_or(if Some(*c) == paper { PixelClass::Paper } else { PixelClass::Ink })
            })
            .collect();
        (classes, rgb)
    }
}

/// Per-cell attributes from classified pixels: nearest Spectrum colours to
/// the most common ink and paper colours of each 8x8 cell (black where a
/// cell has none). BRIGHT follows the ink, or the paper if the ink is black.
pub(crate) fn cell_attributes(classes: &[PixelClass], rgb: &[[u8; 3]], w: usize, h: usize) -> Vec<u8> {
    let (cols, rows) = (w.div_ceil(8), h.div_ceil(8));
    let mut out = Vec::with_capacity(cols * rows);
    for cy in 0..rows {
        for cx in 0..cols {
            let mut ink: HashMap<[u8; 3], usize> = HashMap::new();
            let mut paper: HashMap<[u8; 3], usize> = HashMap::new();
            for y in cy * 8..(cy * 8 + 8).min(h) {
                for x in cx * 8..(cx * 8 + 8).min(w) {
                    match classes[y * w + x] {
                        PixelClass::Ink => *ink.entry(rgb[y * w + x]).or_default() += 1,
                        PixelClass::Paper => *paper.entry(rgb[y * w + x]).or_default() += 1,
                        PixelClass::Transparent => {}
                    }
                }
            }
            let top = |m: &HashMap<[u8; 3], usize>| {
                m.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(c, _)| nearest_spectrum(*c)).unwrap_or(0)
            };
            let (i, p) = (top(&ink), top(&paper));
            let bright = if i & 7 != 0 { i >= 8 } else { p >= 8 };
            out.push(Attr::new(i & 7, p & 7, bright, false).0);
        }
    }
    out
}
