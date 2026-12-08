//! Fonts: 8x8 characters, 8 bytes each (top line first), like the ROM's
//! character set (96 characters from code 32 at 0x3D00) and the UDGs (21
//! characters from code 144).

use crate::image::Image;
use crate::import::{PixelClass, PixelRules};
use crate::screen::{Attr, Screen};
use crate::sprite::Sprite;
use crate::Error;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Font {
    /// Code of the first glyph.
    pub first: u8,
    pub glyphs: Vec<[u8; 8]>,
}

/// Where the glyphs are in an image: `columns` per row, left to right, top
/// to bottom, starting at image pixel (x, y), with `gap_x`/`gap_y`
/// Spectrum pixels between cells. The image scale comes from
/// [`PixelRules::scale`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontLayout {
    pub x: usize,
    pub y: usize,
    pub columns: usize,
    pub count: usize,
    pub first: u8,
    pub gap_x: usize,
    pub gap_y: usize,
}

impl Default for FontLayout {
    /// The full character set, 16 per row.
    fn default() -> Self {
        FontLayout { x: 0, y: 0, columns: 16, count: 96, first: 32, gap_x: 0, gap_y: 0 }
    }
}

impl FontLayout {
    /// Image pixel of the top-left of glyph `i` at `scale`.
    fn origin(&self, i: usize, scale: usize) -> (usize, usize) {
        let cols = self.columns.max(1);
        (self.x + (i % cols) * (8 + self.gap_x) * scale, self.y + (i / cols) * (8 + self.gap_y) * scale)
    }
}

impl Font {
    /// Where the 48K ROM keeps its character set.
    pub const ROM_OFFSET: usize = 0x3D00;

    /// `count` blank glyphs from code `first`.
    pub fn blank(first: u8, count: usize) -> Font {
        Font { first, glyphs: vec![[0; 8]; count] }
    }

    /// 21 blank UDGs (codes 144-164, "A"-"U" in graphics mode).
    pub fn udg() -> Font {
        Font::blank(144, 21)
    }

    /// The 96-character set from a 48K ROM image (or any ROM with the font
    /// at 0x3D00).
    pub fn from_rom(rom: &[u8]) -> Result<Font, Error> {
        if rom.len() < 0x4000 {
            return Err(Error::Size { what: "ROM", expected: 0x4000, got: rom.len() });
        }
        Ok(Font::from_bytes(32, &rom[Self::ROM_OFFSET..0x4000]))
    }

    /// Glyphs from bytes (8 per glyph; a partial last glyph is dropped).
    pub fn from_bytes(first: u8, bytes: &[u8]) -> Font {
        Font { first, glyphs: bytes.as_chunks::<8>().0.to_vec() }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.glyphs.iter().flatten().copied().collect()
    }

    pub fn glyph(&self, code: u8) -> Option<&[u8; 8]> {
        self.glyphs.get((code as usize).checked_sub(self.first as usize)?)
    }

    pub fn glyph_mut(&mut self, code: u8) -> Option<&mut [u8; 8]> {
        self.glyphs.get_mut((code as usize).checked_sub(self.first as usize)?)
    }

    /// A glyph as an 8x8 sprite.
    pub fn to_sprite(&self, code: u8) -> Option<Sprite> {
        self.glyph(code).map(|g| Sprite { width: 8, height: 8, data: g.to_vec(), mask: None, attrs: None })
    }

    /// Read glyphs from an image; `rules` decide which pixels are ink
    /// (by default the most common colour of each glyph cell is paper).
    pub fn from_image(img: &Image, layout: &FontLayout, rules: &PixelRules) -> Font {
        let scale = rules.scale.max(1);
        let mut glyphs = Vec::with_capacity(layout.count);
        // Decide the paper colour once for the whole sheet, so a glyph that
        // is mostly ink (a block graphic) is not read inverted.
        let (x1, y1) = layout.origin(layout.count.saturating_sub(1), scale);
        let (w, h) = ((x1 + 8 * scale - layout.x).div_ceil(scale), (y1 + 8 * scale - layout.y).div_ceil(scale));
        let (classes, _) = rules.classify(img, layout.x, layout.y, w, h);
        for i in 0..layout.count {
            let (ox, oy) = layout.origin(i, scale);
            let (gx, gy) = ((ox - layout.x) / scale, (oy - layout.y) / scale);
            let mut g = [0u8; 8];
            for (y, row) in g.iter_mut().enumerate() {
                for x in 0..8 {
                    if classes[(gy + y) * w + gx + x] == PixelClass::Ink {
                        *row |= 0x80 >> x;
                    }
                }
            }
            glyphs.push(g);
        }
        Font { first: layout.first, glyphs }
    }

    /// Draw the glyphs in `layout` (the inverse of [`Font::from_image`]),
    /// `scale` image pixels per Spectrum pixel.
    pub fn render_sheet(&self, layout: &FontLayout, scale: usize, ink: [u8; 4], paper: [u8; 4]) -> Image {
        let scale = scale.max(1);
        let n = self.glyphs.len().min(layout.count);
        let cols = layout.columns.max(1).min(n.max(1));
        let rows = n.div_ceil(cols);
        let w = layout.x + (cols * (8 + layout.gap_x) - layout.gap_x) * scale;
        let h = layout.y + (rows * (8 + layout.gap_y) - layout.gap_y) * scale;
        let mut img = Image::filled(w, h, paper);
        for (i, g) in self.glyphs.iter().take(n).enumerate() {
            let (ox, oy) = layout.origin(i, scale);
            for (y, &row) in g.iter().enumerate() {
                for x in 0..8 {
                    if row & (0x80 >> x) != 0 {
                        img.fill_rect(ox + x * scale, oy + y * scale, scale, scale, ink);
                    }
                }
            }
        }
        img
    }

    /// Print text on a screen from cell (col, row), wrapping at the right
    /// edge like PRINT; characters without a glyph print as '?'.
    pub fn print(&self, screen: &mut Screen, col: usize, row: usize, text: &[u8], attr: Attr) {
        for (pos, &c) in (row * 32 + col..768).zip(text) {
            let g = self.glyph(c).or_else(|| self.glyph(b'?')).copied().unwrap_or([0; 8]);
            screen.put_glyph(pos % 32, pos / 32, &g, attr);
        }
    }
}
