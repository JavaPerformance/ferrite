//! Machine targets: what each Spectrum model can show, and the source
//! image derived for it ("author once, derive for each machine").
//!
//! U5.0 derives simply (each colour cell takes the ink its pixels want
//! most; the clash optimiser is U5.2), but the pictures are exact: they
//! are drawn as the emulator's ULA draws them (the standard, Timex
//! hi-colour and ULAplus renderers of `zx_gfx`, checked against the `zx`
//! crate in their tests, and the hi-res renderer here, checked in
//! `tests/ula.rs`).

use zx_gfx::palette::PALETTE;
use zx_gfx::{Attr, Bitmap, Image};

use crate::model::ImageItem;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Target {
    Zx48,
    Zx128,
    /// +2A and +3.
    Plus3,
    /// Timex 8x1 colour cells.
    TimexHiColour,
    /// Timex 512x192, two colours.
    TimexHiRes,
    /// ULAplus: 64 colours from 256, four colour sets.
    UlaPlus,
    Pentagon,
}

impl Target {
    pub const ALL: [Target; 7] =
        [Target::Zx48, Target::Zx128, Target::Plus3, Target::TimexHiColour, Target::TimexHiRes, Target::UlaPlus, Target::Pentagon];

    /// The word in files and tool inputs.
    pub fn word(self) -> &'static str {
        match self {
            Target::Zx48 => "48k",
            Target::Zx128 => "128k",
            Target::Plus3 => "plus3",
            Target::TimexHiColour => "timex-hicolour",
            Target::TimexHiRes => "timex-hires",
            Target::UlaPlus => "ulaplus",
            Target::Pentagon => "pentagon",
        }
    }

    pub fn from_word(w: &str) -> Option<Target> {
        let w = w.to_ascii_lowercase();
        Target::ALL.into_iter().find(|t| t.word() == w).or(match w.as_str() {
            "48" | "zx48" => Some(Target::Zx48),
            "128" | "zx128" | "+2" => Some(Target::Zx128),
            "+3" | "+2a" | "plus2a" => Some(Target::Plus3),
            "timex" | "timex-hc" | "hicolour" | "hicolor" => Some(Target::TimexHiColour),
            "timex-hr" | "hires" => Some(Target::TimexHiRes),
            _ => None,
        })
    }

    /// "48k, 128k, ..." for messages.
    pub fn words() -> String {
        Target::ALL.iter().map(|t| t.word()).collect::<Vec<_>>().join(", ")
    }

    /// The switcher's segment label.
    pub fn label(self) -> &'static str {
        match self {
            Target::Zx48 => "48K",
            Target::Zx128 => "128K",
            Target::Plus3 => "+2A/+3",
            Target::TimexHiColour => "Timex 8×1",
            Target::TimexHiRes => "Timex 512",
            Target::UlaPlus => "ULAplus",
            Target::Pentagon => "Pentagon",
        }
    }

    /// The machine in words.
    pub fn name(self) -> &'static str {
        match self {
            Target::Zx48 => "ZX Spectrum 48K",
            Target::Zx128 => "ZX Spectrum 128K / +2",
            Target::Plus3 => "ZX Spectrum +2A / +3",
            Target::TimexHiColour => "Timex TC2048, hi-colour (8×1 cells)",
            Target::TimexHiRes => "Timex TC2048, hi-res (512×192, two colours)",
            Target::UlaPlus => "ULAplus (64 colours)",
            Target::Pentagon => "Pentagon 128",
        }
    }

    /// Lines in a colour cell (8, or 1 on the Timex hi-colour screen);
    /// None: two colours for the whole screen (hi-res).
    pub fn cell_h(self) -> Option<usize> {
        match self {
            Target::TimexHiColour => Some(1),
            Target::TimexHiRes => None,
            _ => Some(8),
        }
    }

    /// T-states a frame.
    pub fn frame_t(self) -> u32 {
        match self {
            Target::Zx48 | Target::TimexHiColour | Target::TimexHiRes | Target::UlaPlus => 69_888,
            Target::Zx128 | Target::Plus3 => 70_908,
            Target::Pentagon => 71_680,
        }
    }

    /// Screen memory slows the CPU (not on the Pentagon).
    pub fn contended(self) -> bool {
        self != Target::Pentagon
    }

    /// What is different about this machine, in a sentence.
    pub fn note(self) -> &'static str {
        match self {
            Target::Zx48 => "Two colours in each 8×8 cell; 69,888 T a frame.",
            Target::Zx128 => "The 48K's picture; a second screen (bank 7) for double buffering; 70,908 T a frame.",
            Target::Plus3 => "The 128K's picture and timing; contention differs (the CPU waits on other cycles).",
            Target::TimexHiColour => "Two colours in each 8×1 cell: far less clash; 8 times the attribute bytes.",
            Target::TimexHiRes => "512×192 in two colours (ink and its complement) for the whole screen.",
            Target::UlaPlus => "Each 8×8 cell picks two of 64 colours (four sets of 16); falls back to the 15 colours.",
            Target::Pentagon => "The 128K's picture; no contention and 71,680 T a frame (multicolour timing differs).",
        }
    }
}

/// An image as one machine shows it on a plain background.
#[derive(Clone, Debug, PartialEq)]
pub struct Derived {
    pub target: Target,
    /// Ink bits and attributes, whole cells wide (512-wide pixels doubled
    /// for hi-res).
    pub bitmap: Bitmap,
    /// The image's pixel offset in its first cell (0-7).
    pub x_off: usize,
    pub ulaplus: Option<[u8; 64]>,
    /// Hi-res: the ink colour (0-7); the paper is 7 - ink.
    pub hires_ink: Option<u8>,
}

/// The palette a ULAplus machine shows the standard colours with: CLUT 0
/// normal, CLUT 1 bright (attribute bit 6), 2 and 3 the same (bit 7, FLASH
/// on a standard machine).
pub fn default_ulaplus_palette() -> [u8; 64] {
    let mut p = [0u8; 64];
    for clut in 0..4 {
        let bright = clut & 1 == 1;
        for c in 0..8u8 {
            let rgb = zx_gfx::palette::spectrum_rgb(c, bright);
            let e = zx_gfx::palette::ulaplus_nearest(rgb);
            p[clut * 16 + c as usize] = e;
            p[clut * 16 + 8 + c as usize] = e;
        }
    }
    p
}

/// Most common value (ties: the lowest).
fn majority(counts: &[u32; 16]) -> Option<u8> {
    let mut best: Option<(u32, u8)> = None;
    for (i, &n) in counts.iter().enumerate() {
        if n > 0 && best.is_none_or(|(m, _)| n > m) {
            best = Some((n, i as u8));
        }
    }
    best.map(|(_, i)| i)
}

/// Derive an image for a target, on `paper` (0-7), inks defaulting to
/// `ink` (0-15). `x_off`: where the image starts in its first cell.
pub fn derive(img: &ImageItem, target: Target, ink: u8, paper: u8, x_off: usize) -> Derived {
    let x_off = x_off % 8;
    let (w, h) = (img.width(), img.height());
    let cols = (x_off + w).div_ceil(8);
    let wanted = |x: usize, y: usize| -> Option<(bool, u8)> {
        let c = img.colour_at(x, y, ink, paper)?;
        Some((img.ink_at(x, y), c))
    };
    if target == Target::TimexHiRes {
        let mut counts = [0u32; 16];
        for y in 0..h {
            for x in 0..w {
                if let Some((true, c)) = wanted(x, y) {
                    counts[(c & 7) as usize] += 1;
                }
            }
        }
        let hink = majority(&counts).unwrap_or(ink & 7) & 7;
        let mut b = Bitmap { width: cols * 16, height: h, cell_height: 8, bits: vec![0; cols * 2 * h], attrs: vec![0; cols * 2 * h.div_ceil(8)] };
        for y in 0..h {
            for x in 0..w {
                if img.ink_at(x, y) {
                    let px = 2 * (x_off + x);
                    b.set_pixel(px, y, true);
                    b.set_pixel(px + 1, y, true);
                }
            }
        }
        return Derived { target, bitmap: b, x_off, ulaplus: None, hires_ink: Some(hink) };
    }
    let cell_h = target.cell_h().unwrap_or(8);
    let rows = h.div_ceil(cell_h);
    let mut b = Bitmap { width: cols * 8, height: rows * cell_h, cell_height: cell_h, bits: vec![0; cols * rows * cell_h], attrs: vec![0; cols * rows] };
    for y in 0..h {
        for x in 0..w {
            if img.ink_at(x, y) {
                b.set_pixel(x_off + x, y, true);
            }
        }
    }
    for r in 0..rows {
        for c in 0..cols {
            let (mut inks, mut papers) = ([0u32; 16], [0u32; 16]);
            for y in r * cell_h..((r + 1) * cell_h).min(h) {
                for px in c * 8..c * 8 + 8 {
                    let Some(x) = px.checked_sub(x_off).filter(|&x| x < w) else { continue };
                    match wanted(x, y) {
                        Some((true, col)) => inks[col as usize] += 1,
                        Some((false, col)) => papers[col as usize] += 1,
                        None => {}
                    }
                }
            }
            let i = majority(&inks).unwrap_or(ink);
            let p = majority(&papers).unwrap_or(paper);
            // One BRIGHT bit for the cell: the ink's (else the paper's).
            let bright = if inks.iter().any(|&n| n > 0) { i >= 8 } else { p >= 8 };
            b.attrs[r * cols + c] = Attr::new(i & 7, p & 7, bright, false).0;
        }
    }
    let ulaplus = (target == Target::UlaPlus).then(default_ulaplus_palette);
    Derived { target, bitmap: b, x_off, ulaplus, hires_ink: None }
}

impl Derived {
    /// The picture as the machine draws it (one pixel per Spectrum pixel;
    /// hi-res: 512-wide pixels).
    pub fn render(&self) -> Image {
        match self.hires_ink {
            Some(ink) => render_hires(&self.bitmap, ink),
            None => self.bitmap.render(false, self.ulaplus.as_ref()),
        }
    }

    /// Cells (col, row) whose colours differ from another derivation of
    /// the same image (the compare view hatches them). Hi-res compares
    /// its two colours.
    pub fn differing_cells(&self, other: &Derived) -> Vec<(usize, usize)> {
        let (a, b) = (self.render(), other.render());
        let h = self.bitmap.height.min(other.bitmap.height);
        let cols = (self.x_off + self.bitmap.width / if self.hires_ink.is_some() { 2 } else { 1 }).div_ceil(8);
        let mut out = Vec::new();
        for r in 0..h.div_ceil(8) {
            for c in 0..cols {
                let mut differ = false;
                'cell: for y in r * 8..((r + 1) * 8).min(h) {
                    for x in c * 8..c * 8 + 8 {
                        if pixel_rgb(&a, x, y, self) != pixel_rgb(&b, x, y, other) {
                            differ = true;
                            break 'cell;
                        }
                    }
                }
                if differ {
                    out.push((c, r));
                }
            }
        }
        out
    }
}

/// The colour at Spectrum pixel (x, y) of a derived render (the left
/// half of a hi-res pair).
fn pixel_rgb(img: &Image, x: usize, y: usize, d: &Derived) -> Option<[u8; 3]> {
    let x = if d.hires_ink.is_some() { 2 * x } else { x };
    (x < img.width && y < img.height).then(|| img.rgb(x, y))
}

/// Hi-res as the ULA draws it: ink from the SCLD colour bits at normal
/// intensity, paper its complement.
pub fn render_hires(b: &Bitmap, ink: u8) -> Image {
    let (i, p) = (PALETTE[(ink & 7) as usize], PALETTE[(7 - (ink & 7)) as usize]);
    let mut img = Image::new(b.width, b.height);
    for y in 0..b.height {
        for x in 0..b.width {
            let c = if b.pixel(x, y) { i } else { p };
            img.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    img
}

/// A derived image placed on a whole screen, as the machine's memory
/// holds it: what a live preview pokes, and what the ULA tests compare.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Bytes for $4000-$5AFF.
    pub screen0: Vec<u8>,
    /// Bytes for $6000-$77FF (Timex hi-colour attributes, hi-res's odd
    /// columns); empty otherwise.
    pub screen1: Vec<u8>,
    /// The Timex SCLD port ($FF) value: 2 hi-colour, 6 hi-res + ink << 3.
    pub scld: Option<u8>,
    pub ulaplus: Option<[u8; 64]>,
}

impl Derived {
    /// On a screen of `paper` at character cell (col, row).
    pub fn place(&self, col: usize, row: usize, paper: u8) -> Placed {
        let bg = Attr::new(7, paper & 7, false, false).0;
        if let Some(ink) = self.hires_ink {
            // Hi-res: even columns from $4000, odd ones from $6000.
            let (mut s0, mut s1) = (vec![0u8; 6912], vec![0u8; 6144]);
            for y in 0..self.bitmap.height.min(192 - row * 8) {
                for bc in 0..self.bitmap.stride() {
                    let hc = 2 * col + bc; // hi-res byte column (0-63)
                    if hc >= 64 {
                        continue;
                    }
                    let off = zx_gfx::line_offset(row * 8 + y) + hc / 2;
                    let v = self.bitmap.bits[y * self.bitmap.stride() + bc];
                    if hc.is_multiple_of(2) {
                        s0[off] = v;
                    } else {
                        s1[off] = v;
                    }
                }
            }
            for a in &mut s0[6144..] {
                *a = bg;
            }
            return Placed { screen0: s0, screen1: s1, scld: Some(6 | (ink & 7) << 3), ulaplus: None };
        }
        if self.bitmap.cell_height == 1 {
            let mut hc = zx_gfx::HiColourScreen { attrs: [bg; 6144], ..Default::default() };
            for y in 0..self.bitmap.height.min(192 - row * 8) {
                for c in 0..self.bitmap.stride().min(32 - col) {
                    let off = zx_gfx::line_offset(row * 8 + y) + col + c;
                    hc.bitmap[off] = self.bitmap.bits[y * self.bitmap.stride() + c];
                    hc.attrs[off] = self.bitmap.attrs[y * self.bitmap.stride() + c];
                }
            }
            let mut s0 = hc.bitmap.to_vec();
            s0.extend(std::iter::repeat_n(bg, 768));
            return Placed { screen0: s0, screen1: hc.attrs.to_vec(), scld: Some(2), ulaplus: None };
        }
        let mut s = zx_gfx::Screen::filled(Attr(bg));
        for y in 0..self.bitmap.height.min(192 - row * 8) {
            for c in 0..self.bitmap.stride().min(32 - col) {
                s.set_byte(col + c, row * 8 + y, self.bitmap.bits[y * self.bitmap.stride() + c]);
            }
        }
        for r in 0..self.bitmap.cell_rows().min(24 - row) {
            for c in 0..self.bitmap.stride().min(32 - col) {
                s.set_attr(col + c, row + r, Attr(self.bitmap.attrs[r * self.bitmap.stride() + c]));
            }
        }
        Placed { screen0: s.to_scr(), screen1: Vec::new(), scld: None, ulaplus: self.ulaplus }
    }
}

impl Placed {
    /// The whole screen as the ULA draws it (256 wide; 512 for hi-res).
    pub fn render(&self) -> Image {
        match self.scld {
            Some(m) if m & 7 == 6 => {
                let mut b = Bitmap::new(512, 192, 8, Attr(0));
                for y in 0..192 {
                    for hc in 0..64 {
                        let off = zx_gfx::line_offset(y) + hc / 2;
                        b.bits[y * 64 + hc] = if hc % 2 == 0 { self.screen0[off] } else { self.screen1[off] };
                    }
                }
                render_hires(&b, (m >> 3) & 7)
            }
            Some(2) => {
                let mut hc = zx_gfx::HiColourScreen::default();
                hc.bitmap.copy_from_slice(&self.screen0[..6144]);
                hc.attrs.copy_from_slice(&self.screen1);
                hc.render(false)
            }
            _ => {
                let s = zx_gfx::Screen::from_scr(&self.screen0).expect("6912 bytes");
                match &self.ulaplus {
                    Some(p) => zx_gfx::UlaPlusScreen { screen: s, palette: *p }.render(),
                    None => s.render(false),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zx_gfx::Sprite;

    fn two_colour() -> ImageItem {
        // Left half red ink, right half (a layer) cyan ink, in one cell.
        let mut img = ImageItem::from_sprite("t", Sprite::from_ascii(&["####....", "####...."]), false);
        img.layers[0].ink = Some(2);
        let mut l = crate::model::Layer::empty("cyan", 8, 2);
        for y in 0..2 {
            for x in 4..7 {
                l.sprite.set_pixel(x, y, true);
                l.sprite.set_opaque(x, y, true);
            }
        }
        l.ink = Some(5);
        img.layers.push(l);
        img
    }

    #[test]
    fn cells_follow_the_target() {
        let img = two_colour();
        let d48 = derive(&img, Target::Zx48, 7, 0, 0);
        assert_eq!(d48.bitmap.cell_height, 8);
        // 8 red ink pixels beat 6 cyan ones: the cell is red.
        assert_eq!(Attr(d48.bitmap.attrs[0]).ink(), 2);
        let dt = derive(&img, Target::TimexHiColour, 7, 0, 0);
        assert_eq!(dt.bitmap.cell_height, 1);
        assert_eq!(dt.bitmap.attrs.len(), 2);
        let hr = derive(&img, Target::TimexHiRes, 7, 0, 0);
        assert_eq!(hr.bitmap.width, 16);
        assert!(hr.bitmap.pixel(0, 0) && hr.bitmap.pixel(1, 0) && !hr.bitmap.pixel(14, 0));
        // An offset moves the image within its first cell.
        let off = derive(&img, Target::Zx48, 7, 0, 3);
        assert_eq!(off.bitmap.width, 16);
        assert!(off.bitmap.pixel(3, 0) && !off.bitmap.pixel(2, 0));
        for t in Target::ALL {
            assert_eq!(Target::from_word(t.word()), Some(t));
            let p = derive(&img, t, 7, 0, 0).place(4, 2, 1);
            let r = p.render();
            assert_eq!(r.height, 192);
        }
    }

    #[test]
    fn ulaplus_default_looks_standard() {
        let p = default_ulaplus_palette();
        // Bright white and black are exact; the others are the nearest of 256.
        assert_eq!(zx_gfx::palette::ulaplus_rgb(p[16 + 7]), [255, 255, 255]);
        assert_eq!(zx_gfx::palette::ulaplus_rgb(p[0]), [0, 0, 0]);
        // Ink and paper entries of a set agree (colour c is c either way).
        for c in 0..8 {
            assert_eq!(p[c], p[8 + c]);
            assert_eq!(p[32 + c], p[c]);
        }
    }
}
