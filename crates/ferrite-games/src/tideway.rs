//! Tideway (games/tideway): Kit 10's demo, a 2.5D road race in C on the
//! Game Kit's road (road.asm, `road_`) and scaled sprites (scale.asm,
//! `rsp_`): a courier racing the tide across the causeways between the
//! islands of Skerry Post's world (NESS, HOLM, SULE, VARDE). This
//! module makes its generated sources: `gen/road.asm` (the ground's
//! patterns, the skyline panorama, the scaled objects made by
//! zx_gfx::road::make_scaled) and `gen/glyphs.asm` (the font). The
//! studio builds the project
//! from the copies kept in `gen/` ([`write_gen`] refreshes them;
//! tests/tideway.rs checks them).

use std::collections::HashMap;
use std::path::Path;

use zx_gfx::road::{self, make_scaled, Scaled, ScaledReport};

use crate::assets::{bytes_asm, glyph_planes_asm};
use crate::project::Project;

/// The ground's patterns (road.asm's 12 x 8 bytes; only the even lines
/// are drawn, the odd ones repeat them): the road pale and calm (plain,
/// and a sparse grain in the other stripe), the sand a mid dither and a
/// light one in stripes, the kerb and the centre line solid, the water
/// dense ink with glints, the tunnel's walls bricks, the far sea dense,
/// the tunnel's ceiling (and its mouth's face) dark bricks.
/// Ink blue on bright yellow below the horizon: the kerbs, the line and
/// the sand's stripes carry the motion.
pub fn patterns() -> [[u8; 8]; road::NPATS] {
    let p = |a: u8, b: u8, c: u8, d: u8| [a, a, b, b, c, c, d, d];
    let mut t = [[0u8; 8]; road::NPATS];
    t[road::P_SAND] = p(0xAA, 0x55, 0xAA, 0x55);
    t[road::P_SAND + 1] = p(0x44, 0x11, 0x44, 0x11);
    t[road::P_ROAD] = p(0x00, 0x00, 0x00, 0x00);
    t[road::P_ROAD + 1] = p(0x00, 0x00, 0x00, 0x00);
    t[road::P_KERB] = p(0xFF, 0xFF, 0xFF, 0xFF);
    t[road::P_LINE] = p(0xFF, 0xFF, 0xFF, 0xFF);
    t[road::P_WATER] = p(0xFF, 0xCF, 0xFF, 0xF3);
    t[road::P_WATER + 1] = p(0xFF, 0xF9, 0xFF, 0x9F);
    t[road::P_WALL] = p(0xFF, 0x80, 0xFF, 0x08);
    t[road::P_WALL + 1] = p(0xFF, 0x08, 0xFF, 0x80);
    t[road::P_FAR] = p(0xFF, 0xF7, 0xFF, 0x7F);
    t[road::P_CEIL] = p(0xFF, 0xBF, 0xFF, 0xFB);
    t
}

/// The skyline: 16 rows of 256 pixels (32 bytes a row, wrapping): the
/// islands' hills (ink) out of the sea's line at the bottom.
pub fn panorama() -> [[u8; 32]; 16] {
    // (centre px, half width, height) of each hill
    const HILLS: [(i32, i32, i32); 5] = [(20, 22, 9), (44, 12, 13), (110, 30, 7), (170, 18, 14), (220, 22, 8)];
    let mut t = [[0u8; 32]; 16];
    for x in 0..256i32 {
        let mut h = 1;
        for &(c, w, hh) in &HILLS {
            let d = (x - c).rem_euclid(256).min((c - x).rem_euclid(256));
            if d < w {
                let f = 1.0 - (d as f64 / w as f64).powi(2);
                h = h.max((hh as f64 * f).round() as i32 + 1);
            }
        }
        for y in 0..16i32 {
            if 15 - y < h {
                t[y as usize][(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
    }
    t
}

/// The courier's van (and the rivals'), from behind: 32 x 20 px at
/// scale 512 (16 units wide, 2 px a unit).
pub fn van() -> Vec<String> {
    let mut rows = Vec::new();
    for y in 0..20 {
        let mut r = String::new();
        for x in 0..32 {
            let c = match y {
                0 | 1 => if (5..27).contains(&x) { '#' } else { '.' },
                2..=9 => {
                    if !(4..28).contains(&x) {
                        '.'
                    } else if x == 4 || x == 27 || y == 9 {
                        '#'
                    } else if (3..=7).contains(&y) && (7..25).contains(&x) {
                        if (y == 4 && (9..12).contains(&x)) || (y == 5 && (10..13).contains(&x)) { '-' } else { '#' }
                    } else {
                        '-'
                    }
                }
                10..=14 => {
                    if !(3..29).contains(&x) {
                        '.'
                    } else if x == 3 || x == 28 || y == 14 {
                        '#'
                    } else if (11..=13).contains(&y) && (13..19).contains(&x) {
                        if y == 12 && (14..18).contains(&x) { '-' } else { '#' }
                    } else if (10..=12).contains(&y) && ((5..8).contains(&x) || (24..27).contains(&x)) {
                        '#'
                    } else {
                        '-'
                    }
                }
                15 => if (2..30).contains(&x) { '#' } else { '.' },
                _ => if (3..9).contains(&x) || (23..29).contains(&x) { '#' } else { '.' },
            };
            r.push(c);
        }
        rows.push(r);
    }
    rows
}

/// A peat cart behind a tractor (the slow traffic), from behind: 28 x
/// 22 px at scale 512.
pub fn cart() -> Vec<String> {
    let mut rows = Vec::new();
    for y in 0..22 {
        let mut r = String::new();
        for x in 0..28 {
            let c = match y {
                0..=2 => if (4..24).contains(&x) && (x + y) % 3 != 0 { '#' } else if (4..24).contains(&x) { '-' } else { '.' },
                3..=11 => {
                    if !(2..26).contains(&x) {
                        '.'
                    } else if x == 2 || x == 25 || y == 3 || y == 11 || x == 13 || x == 14 {
                        '#'
                    } else if y == 7 {
                        '#'
                    } else {
                        '-'
                    }
                }
                12 | 13 => if (1..27).contains(&x) { '#' } else { '.' },
                _ => if (1..8).contains(&x) || (20..27).contains(&x) { if y == 17 && (x == 4 || x == 23) { '-' } else { '#' } } else if y == 14 && (12..16).contains(&x) { '#' } else { '.' },
            };
            r.push(c);
        }
        rows.push(r);
    }
    rows
}

/// A marker pole (the causeway's edge posts, black and white bands
/// under a reflector plate): 6 x 40 px at scale 512.
pub fn pole() -> Vec<String> {
    let mut rows = Vec::new();
    for y in 0..40 {
        rows.push(match y {
            0 | 5 => "######".to_string(),
            1..=4 => "#----#".to_string(),
            _ if (y / 5) % 2 == 0 => "..##..".to_string(),
            _ => "..--..".to_string(),
        });
    }
    rows
}

/// A post box on a stand (each island's delivery point): 12 x 30 px.
pub fn postbox() -> Vec<String> {
    let mut rows = Vec::new();
    for y in 0..30 {
        rows.push(match y {
            0 => "..########..".to_string(),
            1 => ".##########.".to_string(),
            2..=15 => {
                if y == 5 || y == 6 {
                    "##--------##".to_string()
                } else if (9..=12).contains(&y) {
                    "##-##--##-##".to_string()
                } else {
                    "############".to_string()
                }
            }
            16 => ".##########.".to_string(),
            _ => "....####....".to_string(),
        });
    }
    rows
}

/// The scaled objects: (label, sizes, object, report).
pub fn objects() -> Vec<(&'static str, Scaled, ScaledReport)> {
    let mk = |rows: Vec<String>, n: usize, ratio: f64| {
        let r: Vec<&str> = rows.iter().map(|s| s.as_str()).collect();
        make_scaled(&r, 512, n, ratio)
    };
    let mut v = Vec::new();
    // (sizes and their ratio: what fits the mirror region with the
    // course; the cart and the post box without the master's own size,
    // the largest drawn from the next one's least scale up)
    for (name, rows, n, ratio, skip) in [("o_van", van(), 5, 1.42, 0), ("o_cart", cart(), 4, 1.5, 1), ("o_pole", pole(), 4, 1.5, 0), ("o_box", postbox(), 3, 1.6, 1)] {
        let (mut o, mut r) = mk(rows, n + skip, ratio);
        for _ in 0..skip {
            let z = o.sizes.remove(0);
            r.bytes -= 8 + z.data.len();
            r.sizes.remove(0);
        }
        v.push((name, o, r));
    }
    v
}

/// gen/road.asm: the patterns (tw_pats), the panorama (tw_pano) and the
/// scaled objects.
pub fn road_asm() -> String {
    let mut s = String::from("; Generated by ferrite_games::tideway: the ground's patterns, the skyline, the scaled objects (make_scaled).\n");
    let pats: Vec<u8> = patterns().iter().flatten().copied().collect();
    s += &bytes_asm("tw_pats", &pats);
    let pano: Vec<u8> = panorama().iter().flatten().copied().collect();
    s += &bytes_asm("tw_pano", &pano);
    for (name, o, r) in objects() {
        s += &o.to_asm(name, &format!("{name}: {} bytes, sizes {:?}", r.bytes, r.sizes));
    }
    s
}

/// The generated sources (path in the project, contents).
pub fn assets() -> HashMap<String, Vec<u8>> {
    let mut g = HashMap::new();
    g.insert("gen/road.asm".into(), road_asm().into_bytes());
    let font = crate::font::font();
    let mut glyphs = [[0u8; 8]; 256];
    for (i, gl) in font.glyphs.iter().enumerate() {
        glyphs[font.first as usize + i] = *gl;
    }
    // 128: a full tide-gauge cell, 129: an empty one; 130: a wave.
    glyphs[128] = [0, 0x7E, 0x7E, 0x7E, 0x7E, 0x7E, 0x7E, 0];
    glyphs[129] = [0, 0x42, 0, 0, 0, 0, 0x42, 0];
    glyphs[130] = [0, 0, 0x30, 0x49, 0x06, 0, 0, 0];
    g.insert("gen/glyphs.asm".into(), glyph_planes_asm("glyphs", &glyphs).into_bytes());
    g
}

/// Write the generated sources into `dir`/gen (games/tideway by
/// default); returns the files that changed.
pub fn write_gen_in(dir: &Path) -> Vec<String> {
    let mut changed = Vec::new();
    let mut files: Vec<(String, Vec<u8>)> = assets().into_iter().collect();
    files.sort();
    for (path, data) in files {
        let p = dir.join(&path);
        if std::fs::read(&p).ok().as_deref() != Some(&data[..]) {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, &data).unwrap();
            changed.push(path);
        }
    }
    changed
}

pub fn write_gen() -> Vec<String> {
    write_gen_in(&crate::games_dir().join("tideway"))
}

pub fn project() -> Project {
    project_in(&crate::games_dir().join("tideway"))
}

pub fn project_in(dir: &Path) -> Project {
    let mut p = Project::new(dir.to_path_buf());
    p.generated = assets();
    p
}
