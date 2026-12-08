//! Sprites: 1 bpp graphics with an optional mask and attributes.

use crate::image::Image;
use crate::import::{cell_attributes, PixelClass, PixelRules};
use crate::screen::{Bitmap, Screen};
use crate::Error;

/// A sprite of any size. Rows are `stride()` bytes, bit 7 is the leftmost
/// pixel; bits past `width` are 0.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Sprite {
    pub width: usize,
    pub height: usize,
    /// 1 = ink.
    pub data: Vec<u8>,
    /// 1 = opaque (part of the sprite), same layout as `data`. Exports can
    /// write it inverted, as the AND mask most routines use.
    pub mask: Option<Vec<u8>>,
    /// One attribute per 8x8 cell (`cell_columns()` x `cell_rows()`).
    pub attrs: Option<Vec<u8>>,
}

/// How [`Sprite::generate_mask`] derives the mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaskKind {
    /// Opaque exactly where ink is set.
    Ink,
    /// Ink plus the paper it encloses (paper not 4-connected to the edge).
    Filled,
    /// `Filled` grown by one pixel all round: the sprite gets a paper
    /// outline that keeps it readable on any background.
    Outline,
}

impl Sprite {
    /// Blank (all paper, no mask, no attributes).
    pub fn new(width: usize, height: usize) -> Sprite {
        Sprite { width, height, data: vec![0; width.div_ceil(8) * height], mask: None, attrs: None }
    }

    /// Bytes per row.
    pub fn stride(&self) -> usize {
        self.width.div_ceil(8)
    }

    pub fn cell_columns(&self) -> usize {
        self.width.div_ceil(8)
    }

    pub fn cell_rows(&self) -> usize {
        self.height.div_ceil(8)
    }

    #[inline]
    pub fn pixel(&self, x: usize, y: usize) -> bool {
        self.data[y * self.stride() + x / 8] & (0x80 >> (x & 7)) != 0
    }

    #[inline]
    pub fn set_pixel(&mut self, x: usize, y: usize, on: bool) {
        let i = y * self.stride() + x / 8;
        set_bit(&mut self.data, i, x, on);
    }

    /// Part of the sprite? (Always true without a mask.)
    #[inline]
    pub fn opaque(&self, x: usize, y: usize) -> bool {
        match &self.mask {
            Some(m) => m[y * self.stride() + x / 8] & (0x80 >> (x & 7)) != 0,
            None => true,
        }
    }

    /// Set a mask bit (creates an all-opaque mask first if there is none).
    pub fn set_opaque(&mut self, x: usize, y: usize, on: bool) {
        let stride = self.stride();
        let (w, h) = (self.width, self.height);
        let m = self.mask.get_or_insert_with(|| full_mask(w, h));
        set_bit(m, y * stride + x / 8, x, on);
    }

    /// Attribute of the cell containing pixel (x, y), if there are attributes.
    pub fn attr_at(&self, x: usize, y: usize) -> Option<u8> {
        self.attrs.as_ref().map(|a| a[(y / 8) * self.cell_columns() + x / 8])
    }

    /// From ASCII art: `#`, `X`, `1` or `*` = ink; `.` or `0` = paper;
    /// space = transparent (a mask is made only if there is any). Short
    /// rows are padded with transparent pixels.
    pub fn from_ascii(rows: &[&str]) -> Sprite {
        let width = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
        let mut s = Sprite::new(width, rows.len());
        let mut any_transparent = false;
        let mut mask = full_mask(width, rows.len());
        let stride = s.stride();
        for (y, r) in rows.iter().enumerate() {
            let chars: Vec<char> = r.chars().collect();
            for x in 0..width {
                match chars.get(x).copied().unwrap_or(' ') {
                    '#' | 'X' | '1' | '*' => s.set_pixel(x, y, true),
                    '.' | '0' => {}
                    _ => {
                        any_transparent = true;
                        set_bit(&mut mask, y * stride + x / 8, x, false);
                    }
                }
            }
        }
        if any_transparent {
            s.mask = Some(mask);
        }
        s
    }

    /// ASCII art: `#` ink, `.` paper, space transparent.
    pub fn to_ascii(&self) -> Vec<String> {
        (0..self.height)
            .map(|y| {
                (0..self.width)
                    .map(|x| {
                        if !self.opaque(x, y) {
                            ' '
                        } else if self.pixel(x, y) {
                            '#'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// Read a sprite from an image region of `width` x `height` Spectrum
    /// pixels whose top-left image pixel is (x, y). A mask is made if any
    /// pixel is transparent; attributes if `rules.attributes`.
    pub fn from_image(img: &Image, x: usize, y: usize, width: usize, height: usize, rules: &PixelRules) -> Sprite {
        let (classes, rgb) = rules.classify(img, x, y, width, height);
        let mut s = Sprite::new(width, height);
        let mut mask = full_mask(width, height);
        let stride = s.stride();
        let mut any_transparent = false;
        for yy in 0..height {
            for xx in 0..width {
                match classes[yy * width + xx] {
                    PixelClass::Ink => s.set_pixel(xx, yy, true),
                    PixelClass::Paper => {}
                    PixelClass::Transparent => {
                        any_transparent = true;
                        set_bit(&mut mask, yy * stride + xx / 8, xx, false);
                    }
                }
            }
        }
        if any_transparent {
            s.mask = Some(mask);
        }
        if rules.attributes {
            s.attrs = Some(cell_attributes(&classes, &rgb, width, height));
        }
        s
    }

    /// A region of a bitmap, with its attributes (x, y, width and height
    /// multiples of 8 keep the cells aligned; otherwise each sprite cell
    /// takes the attribute under its top-left pixel).
    pub fn from_bitmap(bm: &Bitmap, x: usize, y: usize, width: usize, height: usize) -> Result<Sprite, Error> {
        if x + width > bm.width || y + height > bm.height {
            return Err(Error::Invalid(format!(
                "region {width}x{height} at ({x},{y}) is outside the {}x{} bitmap",
                bm.width, bm.height
            )));
        }
        let mut s = Sprite::new(width, height);
        for yy in 0..height {
            for xx in 0..width {
                if bm.pixel(x + xx, y + yy) {
                    s.set_pixel(xx, yy, true);
                }
            }
        }
        let mut attrs = Vec::with_capacity(s.cell_columns() * s.cell_rows());
        for cy in 0..s.cell_rows() {
            for cx in 0..s.cell_columns() {
                attrs.push(bm.attr_at(x + cx * 8, y + cy * 8).0);
            }
        }
        s.attrs = Some(attrs);
        Ok(s)
    }

    /// A region of a screen (see [`Sprite::from_bitmap`]).
    pub fn from_screen(screen: &Screen, x: usize, y: usize, width: usize, height: usize) -> Result<Sprite, Error> {
        Sprite::from_bitmap(&screen.to_bitmap(), x, y, width, height)
    }

    /// Replace the mask with one derived from the ink.
    pub fn generate_mask(&mut self, kind: MaskKind) {
        let (w, h) = (self.width, self.height);
        let mut opaque: Vec<bool> = (0..w * h).map(|i| self.pixel(i % w, i / w)).collect();
        if kind != MaskKind::Ink {
            // Flood the paper from the edges (4-connected, so diagonal
            // lines hold); what it cannot reach is enclosed.
            let mut outside = vec![false; w * h];
            let mut stack = Vec::new();
            for x in 0..w {
                stack.push((x, 0));
                stack.push((x, h.saturating_sub(1)));
            }
            for y in 0..h {
                stack.push((0, y));
                stack.push((w.saturating_sub(1), y));
            }
            while let Some((x, y)) = stack.pop() {
                if w == 0 || h == 0 || outside[y * w + x] || opaque[y * w + x] {
                    continue;
                }
                outside[y * w + x] = true;
                if x > 0 {
                    stack.push((x - 1, y));
                }
                if x + 1 < w {
                    stack.push((x + 1, y));
                }
                if y > 0 {
                    stack.push((x, y - 1));
                }
                if y + 1 < h {
                    stack.push((x, y + 1));
                }
            }
            for i in 0..w * h {
                opaque[i] = !outside[i];
            }
            if kind == MaskKind::Outline {
                let base = opaque.clone();
                for y in 0..h {
                    for x in 0..w {
                        if base[y * w + x] {
                            continue;
                        }
                        let near = (y.saturating_sub(1)..=(y + 1).min(h - 1))
                            .any(|yy| (x.saturating_sub(1)..=(x + 1).min(w - 1)).any(|xx| base[yy * w + xx]));
                        opaque[y * w + x] = near;
                    }
                }
            }
        }
        let stride = self.stride();
        let mut m = vec![0u8; stride * h];
        for y in 0..h {
            for x in 0..w {
                if opaque[y * w + x] {
                    set_bit(&mut m, y * stride + x / 8, x, true);
                }
            }
        }
        self.mask = Some(m);
    }

    /// Add a border of transparent (or, without a mask, paper) pixels;
    /// attributes are kept only if `left` and `top` are multiples of 8
    /// (new cells get the attribute 0).
    pub fn padded(&self, left: usize, top: usize, right: usize, bottom: usize) -> Sprite {
        let mut s = Sprite::new(self.width + left + right, self.height + top + bottom);
        if self.mask.is_some() {
            s.mask = Some(vec![0; s.stride() * s.height]);
        }
        for y in 0..self.height {
            for x in 0..self.width {
                s.set_pixel(x + left, y + top, self.pixel(x, y));
                if self.mask.is_some() {
                    s.set_opaque(x + left, y + top, self.opaque(x, y));
                }
            }
        }
        if let (Some(a), true) = (&self.attrs, left.is_multiple_of(8) && top.is_multiple_of(8)) {
            let mut na = vec![0u8; s.cell_columns() * s.cell_rows()];
            for cy in 0..self.cell_rows() {
                for cx in 0..self.cell_columns() {
                    na[(cy + top / 8) * s.cell_columns() + cx + left / 8] = a[cy * self.cell_columns() + cx];
                }
            }
            s.attrs = Some(na);
        }
        s
    }

    /// Pre-shifted copy: one byte wider, the graphic moved right by `shift`
    /// (0..7) pixels. Every shift, 0 included, has the same width, so a
    /// routine can pick copy `x & 7` and draw it at byte `x / 8`. The mask
    /// shifts with it (the new pixels are transparent). Attributes: copy
    /// cell j takes the source cell j (the last for the extra column).
    pub fn preshift(&self, shift: usize) -> Sprite {
        let s = shift % 8;
        let (stride, h) = (self.stride(), self.height);
        let ns = stride + 1;
        let shift_rows = |src: &[u8]| -> Vec<u8> {
            let mut out = vec![0u8; ns * h];
            for y in 0..h {
                let row = &src[y * stride..(y + 1) * stride];
                for j in 0..ns {
                    let cur = if j < stride { row[j] } else { 0 } as u16;
                    let prev = if j > 0 { row[j - 1] } else { 0 } as u16;
                    out[y * ns + j] = (((prev << 8 | cur) >> s) & 0xFF) as u8;
                }
            }
            out
        };
        let attrs = self.attrs.as_ref().filter(|_| stride > 0).map(|a| {
            let mut na = Vec::with_capacity(ns * self.cell_rows());
            for cy in 0..self.cell_rows() {
                for j in 0..ns {
                    na.push(a[cy * stride + j.min(stride - 1)]);
                }
            }
            na
        });
        Sprite {
            width: ns * 8,
            height: h,
            data: shift_rows(&self.data),
            mask: self.mask.as_ref().map(|m| shift_rows(m)),
            attrs,
        }
    }

    /// `count` pre-shifted copies: 8 (every pixel), 4 (every 2 pixels) or 2
    /// (every 4); shifts are `i * 8 / count`.
    pub fn preshifts(&self, count: usize) -> Vec<Sprite> {
        let count = count.clamp(1, 8);
        (0..count).map(|i| self.preshift(i * 8 / count)).collect()
    }

    fn remap(&self, w: usize, h: usize, f: impl Fn(usize, usize) -> (usize, usize), cells: Option<Vec<u8>>) -> Sprite {
        let mut s = Sprite::new(w, h);
        if self.mask.is_some() {
            s.mask = Some(vec![0; s.stride() * h]);
        }
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = f(x, y);
                s.set_pixel(x, y, self.pixel(sx, sy));
                if self.mask.is_some() {
                    s.set_opaque(x, y, self.opaque(sx, sy));
                }
            }
        }
        s.attrs = cells;
        s
    }

    fn remap_cells(&self, cols: usize, rows: usize, f: impl Fn(usize, usize) -> (usize, usize)) -> Option<Vec<u8>> {
        let sc = self.cell_columns();
        self.attrs.as_ref().map(|a| {
            let mut v = Vec::with_capacity(cols * rows);
            for cy in 0..rows {
                for cx in 0..cols {
                    let (sx, sy) = f(cx, cy);
                    v.push(a[sy * sc + sx]);
                }
            }
            v
        })
    }

    /// Mirror left-right. Attribute cells are mirrored as a grid (exact when
    /// the width is a multiple of 8).
    pub fn flip_h(&self) -> Sprite {
        let (w, h, c, r) = (self.width, self.height, self.cell_columns(), self.cell_rows());
        let cells = self.remap_cells(c, r, |x, y| (c - 1 - x, y));
        self.remap(w, h, |x, y| (w - 1 - x, y), cells)
    }

    /// Mirror top-bottom.
    pub fn flip_v(&self) -> Sprite {
        let (w, h, c, r) = (self.width, self.height, self.cell_columns(), self.cell_rows());
        let cells = self.remap_cells(c, r, |x, y| (x, r - 1 - y));
        self.remap(w, h, |x, y| (x, h - 1 - y), cells)
    }

    pub fn rotate_180(&self) -> Sprite {
        self.flip_h().flip_v()
    }

    /// Rotate 90° clockwise (width and height swap).
    pub fn rotate_cw(&self) -> Sprite {
        let (w, h, c, r) = (self.width, self.height, self.cell_columns(), self.cell_rows());
        let cells = self.remap_cells(r, c, |x, y| (y, r - 1 - x));
        self.remap(h, w, |x, y| (y, h - 1 - x), cells)
    }

    /// Rotate 90° anticlockwise.
    pub fn rotate_ccw(&self) -> Sprite {
        let (w, h, c, r) = (self.width, self.height, self.cell_columns(), self.cell_rows());
        let cells = self.remap_cells(r, c, |x, y| (c - 1 - y, x));
        self.remap(h, w, |x, y| (w - 1 - y, x), cells)
    }
}

fn full_mask(width: usize, height: usize) -> Vec<u8> {
    let stride = width.div_ceil(8);
    let mut m = vec![0u8; stride * height];
    for y in 0..height {
        for x in 0..width {
            m[y * stride + x / 8] |= 0x80 >> (x & 7);
        }
    }
    m
}

#[inline]
fn set_bit(buf: &mut [u8], i: usize, x: usize, on: bool) {
    let m = 0x80 >> (x & 7);
    if on {
        buf[i] |= m;
    } else {
        buf[i] &= !m;
    }
}

/// Bits reversed (for drawing mirrored sprites from one copy, via a
/// 256-byte table).
pub const fn mirror_byte(b: u8) -> u8 {
    b.reverse_bits()
}
