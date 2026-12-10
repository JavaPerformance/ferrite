//! Asset emitters: glyph planes, pre-shifted sprite frames, note tables,
//! all as Ferrite assembler source for the kit's formats.

use std::fmt::Write;

use zx_gfx::export::{sprite_bytes, Layout};
use zx_gfx::{MaskKind, Sprite};

/// 256 glyphs (8 bytes each) -> the kit's glyph planes: line n of glyph
/// g at n*256 + g. `label` is put at the start (which must be page
/// aligned: the including file sets the ORG).
pub fn glyph_planes_asm(label: &str, glyphs: &[[u8; 8]; 256]) -> String {
    let mut out = format!("; glyph planes: line n of glyph g at {label} + n*256 + g\n{label}:\n");
    for line in 0..8 {
        for chunk in 0..16 {
            let bytes: Vec<String> = (0..16).map(|i| format!("${:02X}", glyphs[chunk * 16 + i][line])).collect();
            let _ = writeln!(out, "        db {}", bytes.join(","));
        }
    }
    out
}

/// Sprite art: 16 rows of up to 16 characters ('#' ink, anything else
/// paper); the mask is generated (`MaskKind::Outline`: a black outline).
pub fn sprite_from_art(rows: &[&str]) -> Sprite {
    let rows: Vec<String> = rows.iter().map(|r| r.replace(['.', ' '], " ").to_string()).collect();
    let refs: Vec<&str> = rows.iter().map(|s| s.as_str()).collect();
    let mut s = Sprite::from_ascii(&refs);
    // Force 16x16.
    if s.width != 16 || s.height != 16 {
        let mut t = Sprite::new(16, 16);
        for y in 0..s.height.min(16) {
            for x in 0..s.width.min(16) {
                t.set_pixel(x, y, s.pixel(x, y));
            }
        }
        s = t;
    }
    s.mask = None;
    s.generate_mask(MaskKind::Outline);
    s
}

/// One sprite frame for the kit: a table of 8 words (x & 7 -> copy)
/// and the copies (16 lines x 3 (mask, data) pairs). `shifts` = 8 or 4.
pub fn sprite_frame_asm(label: &str, s: &Sprite, shifts: usize) -> String {
    assert_eq!((s.width, s.height), (16, 16), "{label}: kit sprites are 16x16");
    let copies = s.preshifts(shifts);
    let mut out = String::new();
    let names: Vec<String> = (0..8).map(|x| format!("{label}_{}", (x * shifts / 8) * 8 / shifts)).collect();
    let _ = writeln!(out, "{label}:\n        dw {}", names.join(","));
    for (i, c) in copies.iter().enumerate() {
        let shift = i * 8 / shifts;
        let bytes = sprite_bytes(c, &Layout::MASKED);
        assert_eq!(bytes.len(), 96);
        let _ = writeln!(out, "{label}_{shift}:");
        for row in bytes.chunks(12) {
            let b: Vec<String> = row.iter().map(|v| format!("${v:02X}")).collect();
            let _ = writeln!(out, "        db {}", b.join(","));
        }
    }
    out
}

/// An animation frame's hotspot and hitbox (games/kit/sprite_frames.asm).
pub use zx_gfx::anim::Geom as FrameGeom;

/// The bytes an animation frame takes (table, header and copies).
pub fn sprite2_frame_bytes(s: &Sprite, shifts: usize) -> usize {
    zx_gfx::anim::frame_bytes(s, shifts)
}

/// One animation frame (games/kit/sprite_frames.asm): `zx_gfx::anim::frame_asm`.
pub fn sprite2_frame_asm(label: &str, s: &Sprite, geom: FrameGeom, shifts: usize) -> String {
    zx_gfx::anim::frame_asm(label, s, geom, shifts)
}

/// An XOR object's graphic for `spr_xor8` (games/kit/sprite_frames.asm): one
/// byte a line (up to 8 pixels, bit 7 the left), as the line count, the
/// table of the 8 copies (x & 7) and the copies, the lines as 2 bytes each.
pub fn xor8_asm(label: &str, lines: &[u8]) -> String {
    assert!((1..=32).contains(&lines.len()), "{label}: 1-32 lines");
    let mut out = format!("{label}:\n        db {}\n", lines.len());
    let copies: Vec<String> = (0..8).map(|i| format!("{label}_{i}")).collect();
    let _ = writeln!(out, "        dw {}", copies.join(","));
    for shift in 0..8 {
        let _ = writeln!(out, "{label}_{shift}:");
        let b: Vec<String> = lines
            .iter()
            .flat_map(|&l| {
                let w = (l as u16) << 8 >> shift;
                [format!("${:02X}", w >> 8), format!("${:02X}", w & 0xFF)]
            })
            .collect();
        let _ = writeln!(out, "        db {}", b.join(","));
    }
    out
}

/// Bytes as `db` lines.
pub fn bytes_asm(label: &str, bytes: &[u8]) -> String {
    let mut out = format!("{label}:\n");
    for row in bytes.chunks(16) {
        let b: Vec<String> = row.iter().map(|v| format!("${v:02X}")).collect();
        let _ = writeln!(out, "        db {}", b.join(","));
    }
    out
}

/// AY periods (1.7734 MHz clock, 128K) for notes 0..96 (0 = C1), and the
/// beeper lead's (period, flags) for the kit's beeper_idle loop.
pub fn note_tables_asm() -> String {
    let mut out = String::from("; note 0 = C1 (32.70 Hz), equal temperament, A4 = 440 Hz\nMUS_NOTES:\n");
    let freq = |n: usize| 440.0 * 2f64.powf((n as f64 - 45.0) / 12.0); // n=45 -> A4
    let mut ay = Vec::new();
    for n in 0..96 {
        let p = (1_773_400.0 / (16.0 * freq(n))).round().clamp(1.0, 4095.0) as u16;
        ay.push(p);
    }
    for row in ay.chunks(12) {
        let b: Vec<String> = row.iter().map(|v| format!("{v}")).collect();
        let _ = writeln!(out, "        dw {}", b.join(","));
    }
    out.push_str("; beeper: half period 13*p+74 T (flags 0) or 51*p+74 T (flags 2) at 3.5 MHz\nBEEP_NOTES:\n");
    for n in 0..96 {
        let half = 3_500_000.0 / (2.0 * freq(n));
        let hi = ((half - 74.0) / 13.0).round();
        let (p, f) = if (1.0..=255.0).contains(&hi) {
            (hi as u8, 0)
        } else {
            (((half - 74.0) / 51.0).round().clamp(1.0, 255.0) as u8, 2)
        };
        let _ = writeln!(out, "        db {p},{f}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_assemble_to_tables() {
        let s = sprite_from_art(&["  ####  ", " ###### ", "########"]);
        let src = format!(" org $9000\n{}", sprite_frame_asm("ball", &s, 4));
        let a = z80_asm::assemble(&src).unwrap();
        let t = a.symbol("ball").unwrap();
        // shift 1 uses copy 0, shift 2 copy 2
        let w = |i: u16| a.bytes_at(t + 2 * i).unwrap() as u16 | (a.bytes_at(t + 2 * i + 1).unwrap() as u16) << 8;
        assert_eq!(w(0), a.symbol("ball_0").unwrap());
        assert_eq!(w(1), a.symbol("ball_0").unwrap());
        assert_eq!(w(2), a.symbol("ball_2").unwrap());
        assert_eq!(w(7), a.symbol("ball_6").unwrap());
        assert_eq!(a.symbol("ball_2").unwrap() - a.symbol("ball_0").unwrap(), 96);
        let src = note_tables_asm();
        z80_asm::assemble(&src).unwrap();
    }
}
