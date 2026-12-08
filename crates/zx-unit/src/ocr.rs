//! Reading the Spectrum's 32x24 character screen as text, by matching each
//! 8x8 cell against a character set (normal or inverse video).
//!
//! Fonts tried: the 48K ROM character set, the font the CHARS system
//! variable points at (if a program changed it), and any extra font the
//! caller passes (96 glyphs from code 32, 8 bytes each).

use zx::Machine;

static ROM_48: &[u8] = include_bytes!("../../../roms/48.rom");

/// The ROM character set (codes 32-127, 768 bytes).
pub fn rom_font() -> &'static [u8] {
    &ROM_48[0x3D00..0x4000]
}

/// One cell of the displayed screen (8 bytes, top line first).
pub fn cell(screen: &[u8], col: usize, row: usize) -> [u8; 8] {
    let mut c = [0u8; 8];
    for (i, b) in c.iter_mut().enumerate() {
        let y = row * 8 + i;
        let off = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
        *b = screen[off];
    }
    c
}

fn match_cell(cell: &[u8; 8], fonts: &[&[u8]]) -> Option<char> {
    if cell.iter().all(|&b| b == 0) || cell.iter().all(|&b| b == 0xFF) {
        return Some(' ');
    }
    for font in fonts {
        for c in 0..font.len() / 8 {
            let g = &font[c * 8..c * 8 + 8];
            if g == cell || g.iter().zip(cell.iter()).all(|(a, b)| *a == !*b) {
                return Some(match c {
                    95 => '©',
                    _ => (b' ' + c as u8) as char,
                });
            }
        }
    }
    None
}

/// The fonts to try on this machine: ROM, CHARS (if moved), extras.
pub fn fonts_for(m: &Machine, extra: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut fonts = vec![rom_font().to_vec()];
    let chars = (m.peek(23606) as u16 | (m.peek(23607) as u16) << 8).wrapping_add(256);
    if chars != 0x3D00 && chars >= 0x4000 {
        fonts.push((0..768u16).map(|i| m.peek(chars.wrapping_add(i))).collect());
    }
    fonts.extend(extra.iter().cloned());
    fonts
}

/// The 24 lines of the displayed screen (trailing spaces trimmed).
/// Cells that match no character are `?`.
pub fn screen_text(m: &Machine) -> Vec<String> {
    screen_text_with(m, &[])
}

pub fn screen_text_with(m: &Machine, extra_fonts: &[Vec<u8>]) -> Vec<String> {
    let screen = m.save_screen();
    let fonts = fonts_for(m, extra_fonts);
    let refs: Vec<&[u8]> = fonts.iter().map(|f| &f[..]).collect();
    (0..24)
        .map(|row| {
            let s: String = (0..32).map(|col| match_cell(&cell(&screen, col, row), &refs).unwrap_or('?')).collect();
            s.trim_end().to_string()
        })
        .collect()
}

/// The non-empty lines as "row: text", compact for a model.
pub fn format_lines(lines: &[String]) -> String {
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        if !l.trim().is_empty() {
            out.push_str(&format!("{i:2}|{l}\n"));
        }
    }
    if out.is_empty() {
        out.push_str("(screen is blank)\n");
    }
    out
}

pub fn contains(m: &Machine, needle: &str) -> bool {
    screen_text(m).iter().any(|l| l.contains(needle))
}

/// A font (96 characters from code 32, 8 bytes each) at `addr`.
pub fn font_at(m: &Machine, addr: u16) -> Vec<u8> {
    (0..768u16).map(|i| m.peek(addr.wrapping_add(i))).collect()
}

/// The characters 32-127 of Game Kit glyph planes at `addr` (line n of
/// glyph g at addr + n*256 + g), as a font.
pub fn glyph_planes(m: &Machine, addr: u16) -> Vec<u8> {
    let mut font = Vec::with_capacity(768);
    for code in 32..128u16 {
        for line in 0..8u16 {
            font.push(m.peek(addr.wrapping_add(line * 256 + code)));
        }
    }
    font
}
