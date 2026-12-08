//! The Spectrum palette and ULAplus colours.

use crate::colour::{dist2, oklab, rgb_to_linear};
use std::sync::OnceLock;

pub const BLACK: u8 = 0;
pub const BLUE: u8 = 1;
pub const RED: u8 = 2;
pub const MAGENTA: u8 = 3;
pub const GREEN: u8 = 4;
pub const CYAN: u8 = 5;
pub const YELLOW: u8 = 6;
pub const WHITE: u8 = 7;

pub const COLOUR_NAMES: [&str; 8] = ["black", "blue", "red", "magenta", "green", "cyan", "yellow", "white"];

/// Normal colours use 0xD7 per channel, bright ones 0xFF (the values the
/// `zx` crate's ULA renders). Index = colour + 8 * bright; entries 0 and 8
/// are both black.
pub const PALETTE: [[u8; 3]; 16] = {
    let mut p = [[0u8; 3]; 16];
    let mut i = 0;
    while i < 16 {
        let v = if i >= 8 { 0xFF } else { 0xD7 };
        let c = i & 7;
        p[i] = [if c & 2 != 0 { v } else { 0 }, if c & 4 != 0 { v } else { 0 }, if c & 1 != 0 { v } else { 0 }];
        i += 1;
    }
    p
};

/// RGB of colour 0..7, normal or bright.
#[inline]
pub fn spectrum_rgb(colour: u8, bright: bool) -> [u8; 3] {
    PALETTE[(colour & 7) as usize + if bright { 8 } else { 0 }]
}

/// The nearest Spectrum colour (palette index 0..15, Oklab distance;
/// black is always 0).
pub fn nearest_spectrum(rgb: [u8; 3]) -> u8 {
    let p = oklab(rgb_to_linear(rgb));
    let mut best = (f32::MAX, 0u8);
    for (i, c) in PALETTE.iter().enumerate() {
        if i == 8 {
            continue;
        }
        let d = dist2(p, oklab(rgb_to_linear(*c)));
        if d < best.0 {
            best = (d, i as u8);
        }
    }
    best.1
}

/// A ULAplus palette entry (GRB 3:3:2: G in bits 7-5, R in 4-2, B in 1-0)
/// to RGB, expanded exactly as the `zx` crate draws it: 3-bit channels are
/// `v<<5 | v<<2 | v>>1`, blue's two bits become three with the low bit set
/// when either is.
pub fn ulaplus_rgb(grb: u8) -> [u8; 3] {
    let g = (grb >> 5) & 7;
    let r = (grb >> 2) & 7;
    let b2 = grb & 3;
    let b = (b2 << 1) | (b2 != 0) as u8;
    let x = |v: u8| (v << 5) | (v << 2) | (v >> 1);
    [x(r), x(g), x(b)]
}

/// The ULAplus GRB332 value whose colour is nearest to `rgb` (Oklab).
pub fn ulaplus_nearest(rgb: [u8; 3]) -> u8 {
    let p = oklab(rgb_to_linear(rgb));
    let table = ulaplus_oklab();
    let mut best = (f32::MAX, 0u8);
    for (i, c) in table.iter().enumerate() {
        let d = dist2(p, *c);
        if d < best.0 {
            best = (d, i as u8);
        }
    }
    best.1
}

pub(crate) fn ulaplus_oklab() -> &'static [[f32; 3]; 256] {
    static T: OnceLock<[[f32; 3]; 256]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [[0.0; 3]; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = oklab(rgb_to_linear(ulaplus_rgb(i as u8)));
        }
        t
    })
}

/// A ULAplus palette that looks like the standard Spectrum one: CLUT 0 is
/// normal ink/paper, CLUT 1 bright, CLUT 2 normal with FLASH set, CLUT 3
/// bright with FLASH (the usual default so old programs look right).
pub fn ulaplus_default_palette() -> [u8; 64] {
    let mut p = [0u8; 64];
    for clut in 0..4 {
        let bright = clut & 1 != 0;
        for i in 0..16 {
            p[clut * 16 + i] = ulaplus_nearest(spectrum_rgb((i & 7) as u8, bright));
        }
    }
    p
}
