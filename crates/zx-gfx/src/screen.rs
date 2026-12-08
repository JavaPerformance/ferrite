//! The Spectrum screen: memory layout, attributes, `.scr` files, rendering.

use crate::image::Image;
use crate::palette::{ulaplus_rgb, PALETTE};
use crate::Error;

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 192;
/// Bytes of pixel data (0x4000-0x57FF).
pub const BITMAP_SIZE: usize = 6144;
/// Bytes of attributes (0x5800-0x5AFF).
pub const ATTR_SIZE: usize = 768;
/// A `.scr` file: bitmap then attributes.
pub const SCR_SIZE: usize = BITMAP_SIZE + ATTR_SIZE;

/// Offset of pixel line `y` (0..191) from the start of the bitmap.
///
/// The address of a byte is `010 Y7 Y6 Y2 Y1 Y0 | Y5 Y4 Y3 X7 X6 X5 X4 X3`:
/// the screen is in thirds of 64 lines; within a third, the first line of
/// each of the 8 character rows comes first, then the second line of each,
/// and so on.
#[inline]
pub const fn line_offset(y: usize) -> usize {
    ((y & 0xC0) << 5) | ((y & 0x07) << 8) | ((y & 0x38) << 2)
}

/// Offset of the byte holding pixel (x, y) (bit `7 - x % 8`).
#[inline]
pub const fn pixel_offset(x: usize, y: usize) -> usize {
    line_offset(y) | (x >> 3)
}

/// Memory address of the byte holding pixel (x, y).
#[inline]
pub const fn pixel_address(x: usize, y: usize) -> u16 {
    0x4000 + pixel_offset(x, y) as u16
}

/// Inverse of [`pixel_offset`]: bitmap offset -> (byte column 0..31, line 0..191).
#[inline]
pub const fn offset_to_xy(offset: usize) -> (usize, usize) {
    let col = offset & 0x1F;
    let y = ((offset >> 5) & 0xC0) | ((offset >> 8) & 0x07) | ((offset >> 2) & 0x38);
    (col, y)
}

/// Index into the attribute area of character cell (col 0..31, row 0..23).
#[inline]
pub const fn attr_offset(col: usize, row: usize) -> usize {
    row * 32 + col
}

/// Memory address of the attribute of cell (col, row).
#[inline]
pub const fn attr_address(col: usize, row: usize) -> u16 {
    0x5800 + attr_offset(col, row) as u16
}

/// An attribute byte: bits 0-2 ink, 3-5 paper, 6 BRIGHT, 7 FLASH. Under
/// ULAplus, bits 7-6 select the CLUT instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct Attr(pub u8);

impl Attr {
    pub const fn new(ink: u8, paper: u8, bright: bool, flash: bool) -> Attr {
        Attr((ink & 7) | (paper & 7) << 3 | (bright as u8) << 6 | (flash as u8) << 7)
    }
    pub const fn ink(self) -> u8 {
        self.0 & 7
    }
    pub const fn paper(self) -> u8 {
        (self.0 >> 3) & 7
    }
    pub const fn bright(self) -> bool {
        self.0 & 0x40 != 0
    }
    pub const fn flash(self) -> bool {
        self.0 & 0x80 != 0
    }
    /// ULAplus CLUT (0..3).
    pub const fn clut(self) -> u8 {
        self.0 >> 6
    }
    /// Palette index (0..15) of the ink.
    pub const fn ink_index(self) -> u8 {
        self.ink() + if self.bright() { 8 } else { 0 }
    }
    pub const fn paper_index(self) -> u8 {
        self.paper() + if self.bright() { 8 } else { 0 }
    }
    /// (colour of a set pixel, colour of a clear pixel), as palette indices,
    /// with FLASH applied for the given phase.
    pub const fn colours(self, flash_phase: bool) -> (u8, u8) {
        if self.flash() && flash_phase {
            (self.paper_index(), self.ink_index())
        } else {
            (self.ink_index(), self.paper_index())
        }
    }
    /// ULAplus palette entries (ink, paper): CLUT * 16 + ink, CLUT * 16 + 8 + paper.
    pub const fn ulaplus_entries(self) -> (usize, usize) {
        let base = (self.clut() as usize) * 16;
        (base + self.ink() as usize, base + 8 + self.paper() as usize)
    }
}

/// The standard screen as it is in memory at 0x4000.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Screen {
    /// Pixels in the interleaved layout (see [`line_offset`]); bit 7 is the
    /// leftmost pixel of a byte; 1 = ink.
    pub bitmap: [u8; BITMAP_SIZE],
    /// One attribute per 8x8 cell, rows of 32.
    pub attrs: [u8; ATTR_SIZE],
}

impl Default for Screen {
    /// Blank, black ink on white paper (what the ROM's CLS leaves).
    fn default() -> Self {
        Screen::filled(Attr::new(0, 7, false, false))
    }
}

fn render_cell_row(out: &mut [u8], bits: u8, ink: [u8; 3], paper: [u8; 3]) {
    for (j, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let c = if bits & (0x80 >> j) != 0 { ink } else { paper };
        px.copy_from_slice(&[c[0], c[1], c[2], 255]);
    }
}

impl Screen {
    pub fn new() -> Screen {
        Screen::default()
    }

    /// Blank bitmap, every cell `attr`.
    pub fn filled(attr: Attr) -> Screen {
        Screen { bitmap: [0; BITMAP_SIZE], attrs: [attr.0; ATTR_SIZE] }
    }

    #[inline]
    pub fn pixel(&self, x: usize, y: usize) -> bool {
        self.bitmap[pixel_offset(x, y)] & (0x80 >> (x & 7)) != 0
    }

    #[inline]
    pub fn set_pixel(&mut self, x: usize, y: usize, on: bool) {
        let o = pixel_offset(x, y);
        let m = 0x80 >> (x & 7);
        if on {
            self.bitmap[o] |= m;
        } else {
            self.bitmap[o] &= !m;
        }
    }

    /// The byte of pixels at byte column `col` (0..31) of line `y`.
    #[inline]
    pub fn byte(&self, col: usize, y: usize) -> u8 {
        self.bitmap[line_offset(y) | col]
    }

    #[inline]
    pub fn set_byte(&mut self, col: usize, y: usize, v: u8) {
        self.bitmap[line_offset(y) | col] = v;
    }

    #[inline]
    pub fn attr(&self, col: usize, row: usize) -> Attr {
        Attr(self.attrs[attr_offset(col, row)])
    }

    #[inline]
    pub fn set_attr(&mut self, col: usize, row: usize, attr: Attr) {
        self.attrs[attr_offset(col, row)] = attr.0;
    }

    /// Palette index (0..15) shown at (x, y) in the given FLASH phase.
    pub fn colour_index(&self, x: usize, y: usize, flash_phase: bool) -> u8 {
        let (ink, paper) = self.attr(x / 8, y / 8).colours(flash_phase);
        if self.pixel(x, y) { ink } else { paper }
    }

    /// Put an 8x8 glyph (8 bytes, top line first) into cell (col, row).
    pub fn put_glyph(&mut self, col: usize, row: usize, glyph: &[u8; 8], attr: Attr) {
        for (i, &b) in glyph.iter().enumerate() {
            self.set_byte(col, row * 8 + i, b);
        }
        self.set_attr(col, row, attr);
    }

    /// From a linear bitmap (192 lines of 32 bytes, top to bottom) and attributes.
    pub fn from_linear(bitmap: &[u8], attrs: &[u8]) -> Result<Screen, Error> {
        if bitmap.len() != BITMAP_SIZE {
            return Err(Error::Size { what: "linear bitmap", expected: BITMAP_SIZE, got: bitmap.len() });
        }
        if attrs.len() != ATTR_SIZE {
            return Err(Error::Size { what: "attributes", expected: ATTR_SIZE, got: attrs.len() });
        }
        let mut s = Screen::filled(Attr(0));
        for y in 0..HEIGHT {
            s.bitmap[line_offset(y)..line_offset(y) + 32].copy_from_slice(&bitmap[y * 32..y * 32 + 32]);
        }
        s.attrs.copy_from_slice(attrs);
        Ok(s)
    }

    /// The bitmap as 192 lines of 32 bytes, top to bottom.
    pub fn to_linear(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(BITMAP_SIZE);
        for y in 0..HEIGHT {
            out.extend_from_slice(&self.bitmap[line_offset(y)..line_offset(y) + 32]);
        }
        out
    }

    /// Load a `.scr` (6912 bytes; longer files, e.g. ULAplus ones, are
    /// accepted and the rest ignored).
    pub fn from_scr(data: &[u8]) -> Result<Screen, Error> {
        if data.len() < SCR_SIZE {
            return Err(Error::Size { what: ".scr", expected: SCR_SIZE, got: data.len() });
        }
        let mut s = Screen::filled(Attr(0));
        s.bitmap.copy_from_slice(&data[..BITMAP_SIZE]);
        s.attrs.copy_from_slice(&data[BITMAP_SIZE..SCR_SIZE]);
        Ok(s)
    }

    /// The 6912 bytes of a `.scr` (= memory 0x4000-0x5AFF).
    pub fn to_scr(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(SCR_SIZE);
        v.extend_from_slice(&self.bitmap);
        v.extend_from_slice(&self.attrs);
        v
    }

    /// 256x192 RGBA with the standard palette.
    pub fn render(&self, flash_phase: bool) -> Image {
        let mut img = Image::new(WIDTH, HEIGHT);
        for y in 0..HEIGHT {
            for col in 0..32 {
                let (ink, paper) = self.attr(col, y / 8).colours(flash_phase);
                let o = (y * WIDTH + col * 8) * 4;
                render_cell_row(
                    &mut img.data[o..o + 32],
                    self.byte(col, y),
                    PALETTE[ink as usize],
                    PALETTE[paper as usize],
                );
            }
        }
        img
    }

    /// 256x192 0xFFRRGGBB pixels (the `zx` crate's framebuffer format).
    pub fn render_argb(&self, flash_phase: bool) -> Vec<u32> {
        self.render(flash_phase).to_argb()
    }

    /// As a generic [`Bitmap`] (linear rows, 8x8 cells).
    pub fn to_bitmap(&self) -> Bitmap {
        Bitmap { width: WIDTH, height: HEIGHT, cell_height: 8, bits: self.to_linear(), attrs: self.attrs.to_vec() }
    }

    /// From a 256x192 bitmap with 8x8 cells.
    pub fn from_bitmap(b: &Bitmap) -> Result<Screen, Error> {
        if b.width != WIDTH || b.height != HEIGHT || b.cell_height != 8 {
            return Err(Error::Invalid(format!(
                "a Screen needs a 256x192 bitmap with 8x8 cells, not {}x{} with 8x{}",
                b.width, b.height, b.cell_height
            )));
        }
        Screen::from_linear(&b.bits, &b.attrs)
    }
}

/// Timex hi-colour (SCLD mode 2): the normal bitmap at 0x4000 and one
/// attribute per 8x1 pixels at 0x6000, in the same interleaved order (the
/// attribute of the bitmap byte at offset `o` is at `0x6000 + o`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HiColourScreen {
    pub bitmap: [u8; BITMAP_SIZE],
    pub attrs: [u8; BITMAP_SIZE],
}

impl Default for HiColourScreen {
    fn default() -> Self {
        HiColourScreen { bitmap: [0; BITMAP_SIZE], attrs: [0x38; BITMAP_SIZE] }
    }
}

impl HiColourScreen {
    /// File size: bitmap then attributes (12288 bytes).
    pub const FILE_SIZE: usize = 2 * BITMAP_SIZE;

    #[inline]
    pub fn pixel(&self, x: usize, y: usize) -> bool {
        self.bitmap[pixel_offset(x, y)] & (0x80 >> (x & 7)) != 0
    }

    #[inline]
    pub fn set_pixel(&mut self, x: usize, y: usize, on: bool) {
        let o = pixel_offset(x, y);
        let m = 0x80 >> (x & 7);
        if on {
            self.bitmap[o] |= m;
        } else {
            self.bitmap[o] &= !m;
        }
    }

    /// Attribute of byte column `col` on line `y`.
    #[inline]
    pub fn attr(&self, col: usize, y: usize) -> Attr {
        Attr(self.attrs[line_offset(y) | col])
    }

    #[inline]
    pub fn set_attr(&mut self, col: usize, y: usize, a: Attr) {
        self.attrs[line_offset(y) | col] = a.0;
    }

    /// 12288 bytes (bitmap, attributes); a 13th mode byte, as some tools
    /// write, is ignored.
    pub fn from_bytes(data: &[u8]) -> Result<HiColourScreen, Error> {
        if data.len() < Self::FILE_SIZE {
            return Err(Error::Size { what: "hi-colour screen", expected: Self::FILE_SIZE, got: data.len() });
        }
        let mut s = HiColourScreen::default();
        s.bitmap.copy_from_slice(&data[..BITMAP_SIZE]);
        s.attrs.copy_from_slice(&data[BITMAP_SIZE..2 * BITMAP_SIZE]);
        Ok(s)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = self.bitmap.to_vec();
        v.extend_from_slice(&self.attrs);
        v
    }

    pub fn render(&self, flash_phase: bool) -> Image {
        let mut img = Image::new(WIDTH, HEIGHT);
        for y in 0..HEIGHT {
            for col in 0..32 {
                let (ink, paper) = self.attr(col, y).colours(flash_phase);
                let o = (y * WIDTH + col * 8) * 4;
                render_cell_row(
                    &mut img.data[o..o + 32],
                    self.bitmap[line_offset(y) | col],
                    PALETTE[ink as usize],
                    PALETTE[paper as usize],
                );
            }
        }
        img
    }

    pub fn to_bitmap(&self) -> Bitmap {
        let mut attrs = Vec::with_capacity(BITMAP_SIZE);
        let mut bits = Vec::with_capacity(BITMAP_SIZE);
        for y in 0..HEIGHT {
            bits.extend_from_slice(&self.bitmap[line_offset(y)..line_offset(y) + 32]);
            attrs.extend_from_slice(&self.attrs[line_offset(y)..line_offset(y) + 32]);
        }
        Bitmap { width: WIDTH, height: HEIGHT, cell_height: 1, bits, attrs }
    }

    pub fn from_bitmap(b: &Bitmap) -> Result<HiColourScreen, Error> {
        if b.width != WIDTH || b.height != HEIGHT || b.cell_height != 1 {
            return Err(Error::Invalid("a HiColourScreen needs a 256x192 bitmap with 8x1 cells".into()));
        }
        let mut s = HiColourScreen::default();
        for y in 0..HEIGHT {
            s.bitmap[line_offset(y)..line_offset(y) + 32].copy_from_slice(&b.bits[y * 32..y * 32 + 32]);
            s.attrs[line_offset(y)..line_offset(y) + 32].copy_from_slice(&b.attrs[y * 32..y * 32 + 32]);
        }
        Ok(s)
    }
}

/// A screen for ULAplus: the standard bitmap and attributes, whose bits 7-6
/// choose one of four 16-entry CLUTs (8 inks then 8 papers) of `palette`
/// (GRB 3:3:2 values, see [`crate::palette::ulaplus_rgb`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UlaPlusScreen {
    pub screen: Screen,
    pub palette: [u8; 64],
}

impl UlaPlusScreen {
    /// The usual ULAplus `.scr`: 6912 bytes of screen + 64 palette bytes.
    pub const FILE_SIZE: usize = SCR_SIZE + 64;

    pub fn from_bytes(data: &[u8]) -> Result<UlaPlusScreen, Error> {
        if data.len() < Self::FILE_SIZE {
            return Err(Error::Size { what: "ULAplus screen", expected: Self::FILE_SIZE, got: data.len() });
        }
        let mut palette = [0; 64];
        palette.copy_from_slice(&data[SCR_SIZE..SCR_SIZE + 64]);
        Ok(UlaPlusScreen { screen: Screen::from_scr(data)?, palette })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = self.screen.to_scr();
        v.extend_from_slice(&self.palette);
        v
    }

    /// RGB of the colour shown at (x, y).
    pub fn rgb_at(&self, x: usize, y: usize) -> [u8; 3] {
        let (i, p) = self.screen.attr(x / 8, y / 8).ulaplus_entries();
        ulaplus_rgb(self.palette[if self.screen.pixel(x, y) { i } else { p }])
    }

    pub fn render(&self) -> Image {
        let mut img = Image::new(WIDTH, HEIGHT);
        for y in 0..HEIGHT {
            for col in 0..32 {
                let (i, p) = self.screen.attr(col, y / 8).ulaplus_entries();
                let o = (y * WIDTH + col * 8) * 4;
                render_cell_row(
                    &mut img.data[o..o + 32],
                    self.screen.byte(col, y),
                    ulaplus_rgb(self.palette[i]),
                    ulaplus_rgb(self.palette[p]),
                );
            }
        }
        img
    }
}

/// A 1-bpp picture of any size with attribute cells: what the converter
/// produces before it is packed into a screen, sprite sheet or tile set.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Bitmap {
    /// Pixels; a multiple of 8.
    pub width: usize,
    /// Pixels; a multiple of `cell_height`.
    pub height: usize,
    /// 8 (standard cells) or 1 (Timex hi-colour 8x1 cells).
    pub cell_height: usize,
    /// Row-major, `width / 8` bytes per line, bit 7 leftmost, 1 = ink.
    pub bits: Vec<u8>,
    /// `(width / 8) * (height / cell_height)` attributes, row-major.
    pub attrs: Vec<u8>,
}

impl Bitmap {
    /// All paper, every cell `attr`.
    pub fn new(width: usize, height: usize, cell_height: usize, attr: Attr) -> Bitmap {
        assert!(width.is_multiple_of(8) && cell_height > 0 && height.is_multiple_of(cell_height), "bitmap size");
        Bitmap {
            width,
            height,
            cell_height,
            bits: vec![0; width / 8 * height],
            attrs: vec![attr.0; width / 8 * (height / cell_height)],
        }
    }

    /// Bytes per line (= cell columns).
    pub fn stride(&self) -> usize {
        self.width / 8
    }

    pub fn cell_rows(&self) -> usize {
        self.height / self.cell_height
    }

    #[inline]
    pub fn pixel(&self, x: usize, y: usize) -> bool {
        self.bits[y * self.stride() + x / 8] & (0x80 >> (x & 7)) != 0
    }

    #[inline]
    pub fn set_pixel(&mut self, x: usize, y: usize, on: bool) {
        let i = y * self.stride() + x / 8;
        let m = 0x80 >> (x & 7);
        if on {
            self.bits[i] |= m;
        } else {
            self.bits[i] &= !m;
        }
    }

    /// Attribute of the cell containing pixel (x, y).
    #[inline]
    pub fn attr_at(&self, x: usize, y: usize) -> Attr {
        Attr(self.attrs[(y / self.cell_height) * self.stride() + x / 8])
    }

    /// Render with the standard palette, or with ULAplus CLUTs when a
    /// palette is given.
    pub fn render(&self, flash_phase: bool, ulaplus: Option<&[u8; 64]>) -> Image {
        let mut img = Image::new(self.width, self.height);
        let stride = self.stride();
        for y in 0..self.height {
            for col in 0..stride {
                let a = Attr(self.attrs[(y / self.cell_height) * stride + col]);
                let (ink, paper) = match ulaplus {
                    Some(p) => {
                        let (i, q) = a.ulaplus_entries();
                        (ulaplus_rgb(p[i]), ulaplus_rgb(p[q]))
                    }
                    None => {
                        let (i, q) = a.colours(flash_phase);
                        (PALETTE[i as usize], PALETTE[q as usize])
                    }
                };
                let o = (y * self.width + col * 8) * 4;
                render_cell_row(&mut img.data[o..o + 32], self.bits[y * stride + col], ink, paper);
            }
        }
        img
    }
}
