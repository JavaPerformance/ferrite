//! Assets and build of the showcase game, Glimmerwood (games/showcase).

use std::collections::HashMap;
use std::fmt::Write;

use crate::art::{self, Class, CLASSES, TILE_BASE};
use crate::assets::{bytes_asm, glyph_planes_asm, note_tables_asm, sprite_frame_asm};
use crate::project::Project;

/// Light pattern around a lantern: 10x10 cells, the lantern's 2x2 block
/// at (4..5, 4..5); value = light level 0-3 at full strength.
pub fn light_pattern() -> [[u8; 10]; 10] {
    let mut p = [[0u8; 10]; 10];
    for (y, row) in p.iter_mut().enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            let dx = x as f64 - 4.5;
            let dy = y as f64 - 4.5;
            let d = (dx * dx + dy * dy).sqrt();
            *v = if d < 2.0 {
                3
            } else if d < 3.3 {
                2
            } else if d < 4.8 {
                1
            } else {
                0
            };
        }
    }
    p
}

/// Flare rings: for radius 1..=6 cells, the cell offsets at that
/// distance; from radius 3 every other cell, from 4 every third (by
/// angle): a dotted ring of sparks that is cheap to draw.
pub fn flare_rings() -> Vec<Vec<(i8, i8)>> {
    (1..=6)
        .map(|r| {
            let mut v = Vec::new();
            for dy in -7i32..=7 {
                for dx in -7i32..=7 {
                    let d = ((dx * dx + dy * dy) as f64).sqrt();
                    if (d - r as f64).abs() < 0.5 {
                        v.push((dx as i8, dy as i8));
                    }
                }
            }
            v.sort_by(|a, b| (a.1 as f64).atan2(a.0 as f64).partial_cmp(&(b.1 as f64).atan2(b.0 as f64)).unwrap());
            let step = match r {
                1 | 2 => 1,
                3 => 2,
                _ => 3,
            };
            v = v.into_iter().step_by(step).collect();
            v
        })
        .collect()
}

pub fn tables_asm() -> String {
    let tiles = art::tiles();
    let pal = art::palette();
    let mut out = String::new();
    // Palette: 4 attributes per class.
    let p: Vec<u8> = pal.iter().flat_map(|c| c.iter().copied()).collect();
    out += &bytes_asm("pal_table", &p);
    let _ = writeln!(out, "NCLASSES equ {CLASSES}");
    // Per glyph: class * 4 (an offset into pal_table) and flags (bit 0 solid,
    // bit 1 lantern).
    let mut class = [0u8; 256];
    let mut flags = [0u8; 256];
    for (i, t) in tiles.iter().enumerate() {
        let g = TILE_BASE as usize + i;
        class[g] = (t.class as u8) * 4;
        flags[g] = t.solid as u8 | (matches!(t.class, Class::Lantern | Class::LanternLit) as u8) << 1;
    }
    // Paintable cells (sprites may set their ink): open ground only.
    let mut paint = [0u8; 256];
    paint[0] = 1;
    for (i, t) in tiles.iter().enumerate() {
        paint[TILE_BASE as usize + i] = matches!(t.class, Class::Ground | Class::Flower | Class::Path | Class::Water) as u8;
        let _ = Class::Dew;
    }
    let _ = writeln!(out, "        align 256");
    out += &bytes_asm("glyph_class", &class);
    out += &bytes_asm("glyph_flags", &flags);
    out += &bytes_asm("glyph_paint", &paint);
    // Light pattern, 100 bytes.
    let lp: Vec<u8> = light_pattern().iter().flat_map(|r| r.iter().copied()).collect();
    out += &bytes_asm("light_pat", &lp);
    // Flare rings: per radius a count then (dx, dy) pairs; table of words.
    let rings = flare_rings();
    let _ = writeln!(out, "flare_rings:");
    for i in 0..rings.len() {
        let _ = writeln!(out, "        dw flare_ring{i}");
    }
    for (i, r) in rings.iter().enumerate() {
        let mut b = vec![r.len() as u8];
        for &(dx, dy) in r {
            b.push(dx as u8);
            b.push(dy as u8);
        }
        out += &bytes_asm(&format!("flare_ring{i}"), &b);
    }
    // The same rings as attribute-address offsets (dy * 32 + dx), for
    // rings that lie wholly inside the playfield.
    let _ = writeln!(out, "flare_offs:");
    for i in 0..rings.len() {
        let _ = writeln!(out, "        dw flare_off{i}");
    }
    for (i, r) in rings.iter().enumerate() {
        let offs: Vec<String> = r.iter().map(|&(dx, dy)| format!("{}", (dy as i32 * 32 + dx as i32) as i16 as u16)).collect();
        let _ = writeln!(out, "flare_off{i}:\n        db {}\n        dw {}", r.len(), offs.join(","));
    }
    // Sine, 32 steps of signed values -4..4 (flutter).
    let sine: Vec<u8> = (0..32).map(|i| ((i as f64 / 32.0 * std::f64::consts::TAU).sin() * 4.0).round() as i8 as u8).collect();
    out += &bytes_asm("sine32", &sine);
    let wide: Vec<u8> = (0..32).map(|i| (112.0 + 104.0 * (i as f64 / 32.0 * std::f64::consts::TAU).sin()).round() as u8).collect();
    out += &bytes_asm("sine_wide", &wide);
    // Named glyphs.
    for name in ["lamp_tl", "lit_tl", "hedge15", "dew"] {
        let _ = writeln!(out, "G_{} equ {}", name.to_uppercase(), art::tile_code(name));
    }
    out
}

pub fn assets() -> HashMap<String, Vec<u8>> {
    let mut g = HashMap::new();
    let font = crate::font::font();
    let mut glyphs = [[0u8; 8]; 256];
    for (i, gl) in font.glyphs.iter().enumerate() {
        glyphs[font.first as usize + i] = *gl;
    }
    let tiles = art::tiles();
    assert!(TILE_BASE as usize + tiles.len() <= crate::screens::LOGO_BASE as usize, "tiles overlap the logo glyphs");
    for (i, t) in tiles.iter().enumerate() {
        glyphs[TILE_BASE as usize + i] = t.bytes;
    }
    for (i, gl) in crate::screens::logo().0.iter().enumerate() {
        glyphs[crate::screens::LOGO_BASE as usize + i] = *gl;
    }
    g.insert("gen/glyphs.asm".into(), glyph_planes_asm("glyphs", &glyphs).into_bytes());
    let (mut hi, mut lo) = (String::new(), String::new());
    for d in art::SPRITES {
        let src = sprite_frame_asm(d.label, &art::sprite(d), d.shifts);
        if d.low { lo += &src } else { hi += &src }
    }
    g.insert("gen/sprites.asm".into(), hi.into_bytes());
    g.insert("gen/sprites_low.asm".into(), lo.into_bytes());
    g.insert("gen/notes.asm".into(), note_tables_asm().into_bytes());
    g.insert("gen/tables.asm".into(), tables_asm().into_bytes());
    g.insert("gen/levels.asm".into(), crate::levels::levels_asm(&crate::levels::all()).into_bytes());
    g.insert("gen/dzx0.asm".into(), zx_pack::routines::DZX0.as_bytes().to_vec());
    for (k, v) in crate::music::assets() {
        g.insert(k, v);
    }
    for (k, v) in crate::screens::assets() {
        g.insert(k, v);
    }
    g
}

pub fn project() -> Project {
    let mut p = Project::new(crate::games_dir().join("showcase"));
    p.generated = assets();
    p
}
