//! Glimmerwood's title logo (built from glyphs, so the game prints it
//! like text) and the loading screen (painted procedurally, converted to
//! a Spectrum screen with zx-gfx).

use std::collections::HashMap;
use std::fmt::Write;


/// First glyph code used by the logo.
pub const LOGO_BASE: u8 = 170;
pub const LOGO_TEXT: &str = "GLIMMERWOOD";

/// The logo's pixels: the font scaled 2x across, 3x down, with a shadow
/// line under each stroke. Returns (width in cells, 3 rows of cells).
fn logo_bitmap() -> (usize, Vec<Vec<bool>>) {
    let font = crate::font::font();
    let cells = LOGO_TEXT.len() * 2;
    let (w, h) = (cells * 8, 24);
    let mut px = vec![vec![false; w]; h];
    for (i, ch) in LOGO_TEXT.bytes().enumerate() {
        let g = font.glyph(ch).unwrap();
        for (y, row) in g.iter().enumerate().take(7) {
            for x in 0..8 {
                if row & (0x80 >> x) != 0 {
                    for dy in 0..3 {
                        for dx in 0..2 {
                            let (px_x, px_y) = (i * 16 + x * 2 + dx, y * 3 + dy + 1);
                            if px_y < h {
                                px[px_y][px_x] = true;
                            }
                        }
                    }
                }
            }
        }
    }
    // Carve a highlight line through the upper strokes (a "glint").
    for y in [4usize] {
        for x in 0..w {
            if px[y][x] && px[y - 1][x] && px[y + 1][x] && x % 4 != 3 {
                px[y][x] = false;
            }
        }
    }
    (cells, px)
}

/// Logo glyphs (deduplicated 8x8 cells) and the 3 rows of codes.
pub fn logo() -> (Vec<[u8; 8]>, Vec<Vec<u8>>) {
    let (cells, px) = logo_bitmap();
    let mut glyphs: Vec<[u8; 8]> = Vec::new();
    let mut rows = Vec::new();
    for cy in 0..3 {
        let mut row = Vec::new();
        for cx in 0..cells {
            let mut g = [0u8; 8];
            for (y, b) in g.iter_mut().enumerate() {
                for x in 0..8 {
                    if px[cy * 8 + y][cx * 8 + x] {
                        *b |= 0x80 >> x;
                    }
                }
            }
            let code = if g == [0; 8] {
                b' '
            } else {
                let i = glyphs.iter().position(|e| *e == g).unwrap_or_else(|| {
                    glyphs.push(g);
                    glyphs.len() - 1
                });
                LOGO_BASE + i as u8
            };
            row.push(code);
        }
        rows.push(row);
    }
    assert!(LOGO_BASE as usize + glyphs.len() <= 256, "logo needs {} glyphs", glyphs.len());
    (glyphs, rows)
}

/// `logo_text`: print_str text drawing the logo at column 5, rows 2-4 in
/// three colours (bright yellow, yellow, bright red: a warm glow).
pub fn logo_asm() -> String {
    let (_, rows) = logo();
    let col = (32 - rows[0].len()) / 2;
    let attrs = [0x46u8, 0x06, 0x42];
    let mut out = String::from("logo_text:\n");
    for (r, row) in rows.iter().enumerate() {
        let codes: Vec<String> = row.iter().map(|c| c.to_string()).collect();
        let _ = writeln!(out, "        db 1,{col},{},2,{},{}", r + 2, attrs[r], codes.join(","));
    }
    out.push_str("        db 0\n");
    out
}

// ----------------------------------------------------------- loading screen

fn rnd(seed: &mut u32) -> f64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed % 10000) as f64 / 10000.0
}

/// The loading screen, composed cell by cell in Spectrum terms (each cell
/// one ink and one paper, so nothing clashes): a starry sky with the moon,
/// the logo, Pip, the hedges and three lantern-lit pools of light, as in
/// the game.
pub fn loading_screen() -> Vec<u8> {
    use zx_gfx::{Attr, Screen};
    const B: u8 = 0x40;
    let a = |ink: u8, paper: u8, bright: bool| Attr(ink | paper << 3 | if bright { B } else { 0 });
    let mut scr = Screen::new();
    let mut seed = 0x2468_ace1u32;
    // sky: black, stars (white, some bright)
    for row in 0..24 {
        for col in 0..32 {
            scr.set_attr(col, row, a(1, 0, false));
        }
    }
    for _ in 0..60 {
        let x = (rnd(&mut seed) * 256.0) as usize;
        let y = 32 + (rnd(&mut seed) * 70.0) as usize;
        scr.set_pixel(x, y, true);
        let (c, r) = (x / 8, y / 8);
        scr.set_attr(c, r, a(if rnd(&mut seed) < 0.5 { 7 } else { 5 }, 0, rnd(&mut seed) < 0.6));
    }
    // the moon, upper right: bright white disc with craters (paper holes)
    let (mx, my, mr) = (212.0, 52.0, 15.0f64);
    for y in 30..80 {
        for x in 190..236 {
            let d = ((x as f64 - mx).powi(2) + (y as f64 - my).powi(2)).sqrt();
            let crater = ((x as f64 - 206.0).powi(2) + (y as f64 - 47.0).powi(2)).sqrt() < 3.5
                || ((x as f64 - 218.0).powi(2) + (y as f64 - 58.0).powi(2)).sqrt() < 2.5
                || ((x as f64 - 214.0).powi(2) + (y as f64 - 44.0).powi(2)).sqrt() < 1.6;
            if d < mr && !crater {
                scr.set_pixel(x, y, true);
            } else if d < mr + 1.0 {
                scr.set_pixel(x, y, (x + y) % 2 == 0);
            } else {
                scr.set_pixel(x, y, false);
            }
        }
    }
    for row in 3..10 {
        for col in 23..30 {
            scr.set_attr(col, row, a(7, 0, true));
        }
    }
    // the logo (the title's glyphs), rows 1-3, yellow / yellow / red
    let (lg, rows) = logo();
    let base = LOGO_BASE as usize;
    let col0 = (32 - rows[0].len()) / 2;
    let attrs = [a(6, 0, true), a(6, 0, false), a(2, 0, true)];
    for (r, row) in rows.iter().enumerate() {
        for (c, &code) in row.iter().enumerate() {
            let g = if code == b' ' { [0u8; 8] } else { lg[code as usize - base] };
            scr.put_glyph(col0 + c, r + 1, &g, attrs[r]);
        }
    }
    // rolling ground from row 15: a hill line, solid below, in blue (dark)
    let horizon = |x: usize| -> usize { (128.0 - 6.0 * (x as f64 / 31.0).sin() - 4.0 * (x as f64 / 13.0 + 1.0).sin()) as usize };
    for x in 0..256 {
        let h = horizon(x);
        for y in h..192 {
            let on = y == h || y == h + 1 || (y > h + 1 && (x * 7 + y * 13) % 23 == 0);
            scr.set_pixel(x, y, on);
        }
    }
    for row in 15..24 {
        for col in 0..32 {
            scr.set_attr(col, row, a(1, 0, false));
        }
    }
    // a hedge band along the bottom (the game's hedge tiles)
    let tiles = crate::art::tiles();
    let hedge = |m: u8| tiles.iter().find(|t| t.name == format!("hedge{m}")).unwrap().bytes;
    for col in 0..32 {
        let m = if col == 0 { 2 } else if col == 31 { 8 } else { 10 };
        scr.put_glyph(col, 22, &hedge(m | 4), a(4, 0, false));
        scr.put_glyph(col, 23, &hedge(m | 1), a(4, 0, false));
    }
    // three lanterns with pools of light, like the game's (red-cored)
    let lamp = |n: &str| tiles.iter().find(|t| t.name == n).unwrap().bytes;
    let pat = crate::showcase::light_pattern();
    let pal = crate::art::palette();
    for &(lc, lr) in &[(4usize, 17usize), (15, 16), (26, 18)] {
        for (dy, prow) in pat.iter().enumerate() {
            for (dx, &lv) in prow.iter().enumerate() {
                let (c, r) = (lc as i32 + dx as i32 - 4, lr as i32 + dy as i32 - 4);
                if lv == 0 || c < 0 || c > 31 || !(16..22).contains(&r) {
                    continue;
                }
                let (c, r) = (c as usize, r as usize);
                let attr = pal[0][lv as usize];
                scr.set_attr(c, r, Attr(attr));
                // grass dots, more in the light
                for y in r * 8..r * 8 + 8 {
                    for x in c * 8..c * 8 + 8 {
                        if y >= horizon(x) + 2 && (x * 5 + y * 3) % 11 == 0 {
                            scr.set_pixel(x, y, true);
                        }
                    }
                }
            }
        }
        for (i, n) in ["lit_tl", "lit_tr", "lit_bl", "lit_br"].iter().enumerate() {
            let (c, r) = (lc + i % 2, lr + i / 2);
            let class = if i < 2 { 6 } else { 5 };
            scr.put_glyph(c, r, &lamp(n), Attr(pal[class][3]));
        }
    }
    // Pip, twice size, flying over the middle lantern, in bright white
    let pip = crate::art::sprite(&crate::art::SPRITES[0]);
    let (px, py) = (104usize, 84usize);
    for y in 0..16 {
        for x in 0..16 {
            if pip.opaque(x, y) {
                for (ddx, ddy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    scr.set_pixel(px + x * 2 + ddx, py + y * 2 + ddy, pip.pixel(x, y));
                }
            }
        }
    }
    for r in py / 8..(py + 32) / 8 + 1 {
        for c in px / 8..(px + 32) / 8 + 1 {
            scr.set_attr(c, r, a(7, 0, true));
        }
    }
    // a gloom lurking in the dark between the pools: dark blue, twice size
    let gloom = crate::art::sprite(&crate::art::SPRITES[4]);
    let (gx, gy) = (164usize, 108usize);
    for y in 0..16 {
        for x in 0..16 {
            if gloom.opaque(x, y) {
                for (ddx, ddy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    scr.set_pixel(gx + x * 2 + ddx, gy + y * 2 + ddy, gloom.pixel(x, y));
                }
            }
        }
    }
    for r in gy / 8..(gy + 32) / 8 {
        for c in gx / 8..(gx + 32) / 8 {
            scr.set_attr(c, r, a(3, 0, false));
        }
    }
    // a few fireflies: bright yellow dots with a cross of light
    for &(fx, fy) in &[(40usize, 70usize), (70, 100), (180, 90), (150, 60), (230, 105), (20, 100)] {
        for (dx, dy) in [(0i32, 0i32), (-1, 0), (1, 0), (0, -1), (0, 1)] {
            scr.set_pixel((fx as i32 + dx) as usize, (fy as i32 + dy) as usize, true);
        }
        scr.set_attr(fx / 8, fy / 8, a(6, 0, true));
    }
    // credits on the bottom hedge line? no: on row 21, cyan
    let font = crate::font::font();
    let text = "A FERRITE GAME KIT PRODUCTION";
    let c0 = (32 - text.len()) / 2;
    for (i, ch) in text.bytes().enumerate() {
        scr.put_glyph(c0 + i, 21, font.glyph(ch).unwrap(), a(5, 0, false));
    }
    scr.to_scr()
}

pub fn assets() -> HashMap<String, Vec<u8>> {
    let mut g = HashMap::new();
    g.insert("gen/loading.scr".into(), loading_screen());
    g.insert("gen/logo.asm".into(), logo_asm().into_bytes());
    g
}
