//! Screen layout, .scr files, palette rendering, Timex and ULAplus screens.

mod common;

use common::rom;
use zx_gfx::palette::{spectrum_rgb, ulaplus_nearest, ulaplus_rgb, PALETTE};
use zx_gfx::{
    attr_address, line_offset, offset_to_xy, pixel_address, pixel_offset, Attr, Font, HiColourScreen, Image, Screen,
    UlaPlusScreen,
};

/// The address formula written bit by bit, as in the hardware manual:
/// 0 1 0 Y7 Y6 Y2 Y1 Y0 | Y5 Y4 Y3 X7 X6 X5 X4 X3.
fn manual_address(x: usize, y: usize) -> u16 {
    let bit = |v: usize, n: usize| ((v >> n) & 1) as u16;
    let mut a = 0b010u16 << 13;
    a |= bit(y, 7) << 12 | bit(y, 6) << 11;
    a |= bit(y, 2) << 10 | bit(y, 1) << 9 | bit(y, 0) << 8;
    a |= bit(y, 5) << 7 | bit(y, 4) << 6 | bit(y, 3) << 5;
    a |= (x as u16 >> 3) & 0x1F;
    a
}

#[test]
fn layout_matches_the_spectrum_formula() {
    let mut seen = vec![false; 6144];
    for y in 0..192 {
        for x in 0..256 {
            assert_eq!(pixel_address(x, y), manual_address(x, y), "({x},{y})");
            let o = pixel_offset(x, y);
            if x % 8 == 0 {
                assert!(!seen[o], "offset {o} used twice");
                seen[o] = true;
                assert_eq!(offset_to_xy(o), (x / 8, y));
            }
        }
    }
    assert!(seen.iter().all(|&s| s), "every byte of the bitmap is used");
    // Well-known addresses.
    assert_eq!(pixel_address(0, 0), 0x4000);
    assert_eq!(pixel_address(0, 1), 0x4100);
    assert_eq!(pixel_address(0, 8), 0x4020);
    assert_eq!(pixel_address(0, 64), 0x4800);
    assert_eq!(pixel_address(0, 128), 0x5000);
    assert_eq!(pixel_address(255, 191), 0x57FF);
    assert_eq!(attr_address(0, 0), 0x5800);
    assert_eq!(attr_address(31, 23), 0x5AFF);
}

/// The classic Z80 "next line down" routine (INC H; if H & 7 = 0 then
/// L += 32 and, without carry, H -= 8) walks lines 0..191 in order.
#[test]
fn layout_matches_the_down_hl_routine() {
    let mut hl: u16 = 0x4000;
    for y in 0..192 {
        assert_eq!(hl, 0x4000 + line_offset(y) as u16, "line {y}");
        let (mut h, mut l) = ((hl >> 8) as u8, hl as u8);
        h = h.wrapping_add(1);
        if h & 7 == 0 {
            let (nl, carry) = l.overflowing_add(32);
            l = nl;
            if !carry {
                h = h.wrapping_sub(8);
            }
        }
        hl = (h as u16) << 8 | l as u16;
    }
}

/// The ROM's character set printed on a screen in assorted colours.
fn charset_screen() -> Screen {
    let font = Font::from_rom(&rom("48.rom")).unwrap();
    let mut s = Screen::new();
    for i in 0..768 {
        let code = 32 + (i % 96) as u8;
        let a = Attr::new((i % 8) as u8, ((i / 8 + 3) % 8) as u8, i % 3 == 0, i % 7 == 0);
        font.print(&mut s, i % 32, i / 32, &[code], a);
    }
    s
}

#[test]
fn scr_round_trip() {
    let s = charset_screen();
    let scr = s.to_scr();
    assert_eq!(scr.len(), 6912);
    let back = Screen::from_scr(&scr).unwrap();
    assert_eq!(back, s);
    assert_eq!(back.to_scr(), scr);
    // The glyph bytes land where the formula says.
    let font = Font::from_rom(&rom("48.rom")).unwrap();
    let a_glyph = font.glyph(b'A').unwrap();
    let i = (b'A' - 32) as usize; // cell index of the first 'A'
    for (line, &b) in a_glyph.iter().enumerate() {
        let addr = pixel_address((i % 32) * 8, (i / 32) * 8 + line) as usize - 0x4000;
        assert_eq!(scr[addr], b);
    }
    assert!(Screen::from_scr(&scr[..6911]).is_err());
    // A linear bitmap goes back and forth.
    let lin = s.to_linear();
    assert_eq!(Screen::from_linear(&lin, &s.attrs).unwrap(), s);
    assert_eq!(&lin[32 * 9..32 * 10], &scr[line_offset(9)..line_offset(9) + 32]);
}

#[test]
fn palette_rendering() {
    assert_eq!(PALETTE[0], [0, 0, 0]);
    assert_eq!(PALETTE[8], [0, 0, 0]);
    assert_eq!(spectrum_rgb(1, false), [0, 0, 0xD7]);
    assert_eq!(spectrum_rgb(2, false), [0xD7, 0, 0]);
    assert_eq!(spectrum_rgb(4, true), [0, 0xFF, 0]);
    assert_eq!(spectrum_rgb(6, true), [0xFF, 0xFF, 0]);
    assert_eq!(spectrum_rgb(7, false), [0xD7, 0xD7, 0xD7]);
    let mut s = Screen::new();
    for (k, &(ink, paper, bright, flash)) in
        [(2u8, 5u8, false, false), (1, 6, true, false), (7, 0, true, true), (3, 4, false, true)].iter().enumerate()
    {
        s.set_attr(k, 0, Attr::new(ink, paper, bright, flash));
        s.set_byte(k, 0, 0xF0);
    }
    for phase in [false, true] {
        let img = s.render(phase);
        for k in 0..4 {
            let a = s.attr(k, 0);
            let (mut i, mut p) = (spectrum_rgb(a.ink(), a.bright()), spectrum_rgb(a.paper(), a.bright()));
            if a.flash() && phase {
                std::mem::swap(&mut i, &mut p);
            }
            assert_eq!(img.rgb(k * 8, 0), i, "cell {k} ink, flash phase {phase}");
            assert_eq!(img.rgb(k * 8 + 7, 0), p, "cell {k} paper");
            assert_eq!(img.get(k * 8 + 7, 0)[3], 255);
        }
    }
    // ARGB form for the zx framebuffer.
    let argb = s.render_argb(false);
    assert_eq!(argb[0], 0xFFD7_0000);
}

#[test]
fn timex_hicolour_screen() {
    let mut h = HiColourScreen::default();
    for y in 0..192 {
        for col in 0..32 {
            h.set_attr(col, y, Attr::new((y % 8) as u8, ((y / 8) % 8) as u8, col % 2 == 1, false));
        }
    }
    h.set_pixel(3, 5, true);
    assert!(h.pixel(3, 5));
    // The attribute of byte (col, y) lives at the same offset as the bitmap byte.
    assert_eq!(h.attrs[pixel_offset(8, 13)], h.attr(1, 13).0);
    let bytes = h.to_bytes();
    assert_eq!(bytes.len(), 12288);
    assert_eq!(HiColourScreen::from_bytes(&bytes).unwrap(), h);
    let img = h.render(false);
    for y in 0..192 {
        let a = h.attr(0, y);
        let expect_paper = spectrum_rgb(a.paper(), a.bright());
        assert_eq!(img.rgb(7, y), expect_paper, "line {y}");
    }
    assert_eq!(img.rgb(3, 5), spectrum_rgb(5, false));
    assert_eq!(HiColourScreen::from_bitmap(&h.to_bitmap()).unwrap(), h);
}

#[test]
fn ulaplus_screen_and_colours() {
    assert_eq!(ulaplus_rgb(0), [0, 0, 0]);
    assert_eq!(ulaplus_rgb(0xFF), [255, 255, 255]);
    assert_eq!(ulaplus_rgb(0b1110_0000), [0, 255, 0]);
    assert_eq!(ulaplus_rgb(0b0001_1100), [255, 0, 0]);
    assert_eq!(ulaplus_rgb(0b0000_0011), [0, 0, 255]);
    assert_eq!(ulaplus_rgb(0b0000_0001), [0, 0, 0b011 << 5 | 0b011 << 2 | 1]);
    for v in 0..=255u8 {
        assert_eq!(ulaplus_nearest(ulaplus_rgb(v)), v, "every GRB332 value is its own nearest");
    }
    let mut u = UlaPlusScreen { screen: Screen::new(), palette: [0; 64] };
    for (i, p) in u.palette.iter_mut().enumerate() {
        *p = (i * 4 + 3) as u8;
    }
    u.screen.set_attr(0, 0, Attr(0b10_011_101)); // CLUT 2, paper 3, ink 5
    u.screen.set_byte(0, 0, 0x80);
    let img = u.render();
    assert_eq!(img.rgb(0, 0), ulaplus_rgb(u.palette[2 * 16 + 5]));
    assert_eq!(img.rgb(1, 0), ulaplus_rgb(u.palette[2 * 16 + 8 + 3]));
    assert_eq!(u.rgb_at(1, 0), img.rgb(1, 0));
    let bytes = u.to_bytes();
    assert_eq!(bytes.len(), 6976);
    assert_eq!(UlaPlusScreen::from_bytes(&bytes).unwrap(), u);
}

#[test]
fn png_round_trip() {
    let img = charset_screen().render(true);
    let png = img.encode_png();
    assert_eq!(&png[1..4], b"PNG");
    assert_eq!(Image::decode_png(&png).unwrap(), img);
    assert!(Image::decode_png(b"not a png").is_err());
}
