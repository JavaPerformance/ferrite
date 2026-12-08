//! Skerry Post (games/skerry): Kit 7's demo, a flight game in C. This
//! module makes its generated sources: the glyph planes (the font, the
//! title's wave and plane), the sound tables, and the world (gen/world.asm:
//! the islands as hexagons and their strips as wd_poly records, the
//! runways as wd_rwy) from [ISLES].

use std::collections::HashMap;

use crate::assets::{glyph_planes_asm, note_tables_asm};
use crate::project::Project;

/// The title's glyphs (cold.asm's T_WAVE, T_PLANE).
pub const T_WAVE: usize = 128;
pub const T_PLANE: usize = 129;

/// An island: its centre and size (m), its strip (x0, y0, x1, y1) and
/// runway (threshold x, y; the landing direction, 256 a turn).
pub struct Isle {
    pub name: &'static str,
    pub centre: (u16, u16),
    pub r: u16,
    pub strip: (u16, u16, u16, u16),
    pub threshold: (u16, u16),
    pub heading: u8,
}

pub const ISLES: [Isle; 4] = [
    Isle { name: "NESS", centre: (8000, 8000), r: 380, strip: (7990, 7750, 8010, 8250), threshold: (8000, 7750), heading: 0 },
    Isle { name: "HOLM", centre: (9600, 9800), r: 340, strip: (9350, 9790, 9850, 9810), threshold: (9350, 9800), heading: 64 },
    Isle { name: "SULE", centre: (6300, 9600), r: 330, strip: (6290, 9350, 6310, 9850), threshold: (6300, 9350), heading: 0 },
    Isle { name: "VARDE", centre: (8200, 11500), r: 360, strip: (7950, 11490, 8450, 11510), threshold: (8450, 11500), heading: 192 },
];

/// The landmarks (wd_mark records, drawn by wd_post: upright posts,
/// the taller first where they stand together): the island, the offset from its centre (m), the
/// height (m), the width (1/4 m), the attribute. Ness's lighthouse (white
/// with a red lantern), Holm's radio mast (red), Sule's two huts (red
/// roofs over white walls), Varde's chapel (a white wall and spire).
pub const POSTS: [(u8, i16, i16, u8, u8, u8); 9] = [
    (0, -250, 150, 22, 18, 0x52),
    (0, -250, 150, 18, 20, 0x7F),
    (1, 120, -150, 34, 5, 0x52),
    (2, 120, 60, 6, 28, 0x52),
    (2, 120, 60, 4, 28, 0x7F),
    (2, 150, 110, 5, 24, 0x52),
    (2, 150, 110, 3, 24, 0x7F),
    (3, -150, 160, 20, 6, 0x7F),
    (3, -150, 160, 9, 36, 0x7F),
];

/// The ground polygons' patterns: $80 + the cells' attribute (sd_cpoly):
/// the islands bright green, the strips bright white, the threshold bars
/// bright red.
pub const LAND: u8 = 0x80 | 0x64;
pub const STRIP: u8 = 0x80 | 0x7F;
pub const BAR: u8 = 0x80 | 0x52;

/// gen/world.asm: isles (wd_poly: 6 vertices), shapes (the isles far
/// off: 4 vertices), strips (4 vertices), the strips' threshold bars
/// (20 m by 6 m, at the landing end), the landmarks (posts, wd_mark, and
/// post_isle, each one's island), runways (wd_rwy: 20 m wide, 500 m
/// long).
pub fn world_asm() -> String {
    let mut s = String::from("; Skerry Post's world (ferrite_games::skerry::ISLES)\nisles:\n");
    for i in &ISLES {
        let (cx, cy, r) = (i.centre.0, i.centre.1, i.r);
        s += &format!("        db 6, {LAND}\n        dw {cx}, {cy}, {}\n", r + 50);
        s += &format!("        dw {}, {}, {}, {}, {}, {}\n", cx - r / 2, cy - r, cx + r / 2, cy - r, cx + r, cy);
        s += &format!("        dw {}, {}, {}, {}, {}, {}\n", cx + r / 2, cy + r, cx - r / 2, cy + r, cx - r, cy);
    }
    s += "shapes:\n";
    for i in &ISLES {
        let (cx, cy, r) = (i.centre.0, i.centre.1, i.r);
        s += &format!("        db 4, {LAND}\n        dw {cx}, {cy}, {}\n", r + 50);
        s += &format!("        dw {}, {}, {}, {}, {}, {}, {}, {}, 0, 0, 0, 0\n", cx, cy - r, cx + r, cy, cx, cy + r, cx - r, cy);
    }
    s += "strips:\n";
    for i in &ISLES {
        let (x0, y0, x1, y1) = i.strip;
        s += &format!("        db 4, {STRIP}\n        dw {}, {}, 260\n", (x0 + x1) / 2, (y0 + y1) / 2);
        s += &format!("        dw {x0}, {y0}, {x1}, {y0}, {x1}, {y1}, {x0}, {y1}, 0, 0, 0, 0\n");
    }
    s += "bars:\n";
    for i in &ISLES {
        let a = i.heading as f64 * std::f64::consts::TAU / 256.0;
        let (dx, dy) = (a.sin(), a.cos());
        let (tx, ty) = (i.threshold.0 as f64, i.threshold.1 as f64);
        let p = |along: f64, across: f64| ((tx + along * dx + across * dy).round() as u16, (ty + along * dy - across * dx).round() as u16);
        let (c, v) = (p(3.0, 0.0), [p(0.0, -10.0), p(0.0, 10.0), p(6.0, 10.0), p(6.0, -10.0)]);
        s += &format!("        db 4, {BAR}\n        dw {}, {}, 20\n", c.0, c.1);
        s += &format!("        dw {}, {}, {}, {}, {}, {}, {}, {}, 0, 0, 0, 0\n", v[0].0, v[0].1, v[1].0, v[1].1, v[2].0, v[2].1, v[3].0, v[3].1);
    }
    s += "posts:\n";
    for &(i, dx, dy, h, w, a) in &POSTS {
        let c = ISLES[i as usize].centre;
        s += &format!("        dw {}, {}\n        db {h}, {w}, {}\n", (c.0 as i32 + dx as i32) as u16, (c.1 as i32 + dy as i32) as u16, 0x80 | a);
    }
    s += "post_isle:\n";
    for &(i, ..) in &POSTS {
        s += &format!("        db {i}\n");
    }
    s += "runways:\n";
    for i in &ISLES {
        s += &format!("        dw {}, {}\n        db {}, 20\n        dw 500\n", i.threshold.0, i.threshold.1, i.heading);
    }
    s
}

pub fn assets() -> HashMap<String, Vec<u8>> {
    let mut g = HashMap::new();
    let font = crate::font::font();
    let mut glyphs = [[0u8; 8]; 256];
    for (i, gl) in font.glyphs.iter().enumerate() {
        glyphs[font.first as usize + i] = *gl;
    }
    glyphs[T_WAVE] = [0, 0, 0x30, 0x48, 0x86, 0x01, 0, 0];
    glyphs[T_PLANE] = [0, 0, 0x01, 0x03, 0xFF, 0x3F, 0x02, 0];
    glyphs[T_PLANE + 1] = [0, 0x10, 0x10, 0xFE, 0xFF, 0xF0, 0x40, 0];
    g.insert("gen/glyphs.asm".into(), glyph_planes_asm("glyphs", &glyphs).into_bytes());
    g.insert("gen/notes.asm".into(), note_tables_asm().into_bytes());
    g.insert("gen/world.asm".into(), world_asm().into_bytes());
    g
}

pub fn project() -> Project {
    let mut p = Project::new(crate::games_dir().join("skerry"));
    p.generated = assets();
    p
}

/// Write the generated sources into `dir`'s `gen/` (games/skerry/gen on
/// the disk, so the studio's Build & Run finds them for both projects:
/// the C game here and the BASIC one in games/skerry-bas, which includes
/// them through ../skerry).
pub fn write_gen_in(dir: &std::path::Path) {
    for (path, data) in assets() {
        let p = dir.join(&path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }
}

/// Skerry Post in BASIC (games/skerry-bas): the same game on the same
/// assets (its sources are ../skerry/mirror.asm and ../skerry/cold.asm;
/// the generated ones are served under ../skerry/gen).
pub fn project_bas() -> Project {
    let mut p = Project::new(crate::games_dir().join("skerry-bas"));
    p.generated = assets().into_iter().map(|(k, v)| (format!("../skerry/{k}"), v)).collect();
    p
}

/// The pilot of the attract mode (main.c's auto_keys) in Rust, for the
/// flight recorder's demo recording: the controls for a plane state and
/// the update count.
fn pilot(s: &crate::flight::FlState, ticks: u32) -> u8 {
    use crate::flight::{DOWN, FIRE, RIGHT, UP};
    let vh = (s.raw[10]) as i32;
    let gam = s.raw[11] as i16 as i32 | (s.raw[12] as i8 as i32) << 8;
    let alt = s.raw[7] as i32 | (s.raw[8] as i32) << 8;
    let thr = s.thr() as i32;
    if s.flags() & 1 != 0 {
        if thr < 248 {
            return FIRE | UP;
        }
        if vh >= 30 && gam < 600 {
            return DOWN;
        }
        return 0;
    }
    let mut k = if vh < 30 {
        if gam > -300 { UP } else { 0 }
    } else if alt < 120 {
        if gam < 500 { DOWN } else { 0 }
    } else if alt > 180 {
        if gam > -400 { UP } else { 0 }
    } else if gam > 200 {
        UP
    } else if gam < -200 {
        DOWN
    } else if vh > 44 && thr > 60 {
        FIRE | DOWN
    } else if vh < 36 && thr < 240 {
        FIRE | UP
    } else {
        0
    };
    if alt > 100 && (ticks & 255) < 80 {
        k |= RIGHT;
    }
    k
}

/// The flight items of games/skerry/gfx/skerry.zxa (the studio's K7
/// editors open them): the world (from gen/world.asm), the Tern (data.asm),
/// the panel (main.c's six pn_inst records) and a recording: the pilot's
/// take-off from Ness, climb and circle, then the throttle closed and the
/// nose down into the sea (a ditching: the recorder marks it).
pub fn flight_zxa() -> String {
    use crate::flight::{self, Craft, Inst, Panel, Recording, Sim, World};
    let text = format!("        org $8000\n{}", world_asm());
    let a = z80_asm::assemble(&text).expect("gen/world.asm");
    let mut mem = vec![0u8; 65536];
    for (at, b) in &a.chunks {
        mem[*at as usize..*at as usize + b.len()].copy_from_slice(b);
    }
    let data = std::fs::read_to_string(crate::games_dir().join("skerry/data.asm")).expect("data.asm");
    let world = World::from_memory(&flight::var_lines(&data), &a.symbols, &|x| mem[x as usize]).expect("the world");
    let tern_line = data.lines().find(|l| l.starts_with("tern:")).expect("tern");
    let t = z80_asm::assemble(&format!("        org $8000\n{tern_line}\n")).expect("tern");
    let craft = Craft(t.chunks[0].1.clone().try_into().expect("18 bytes"));
    let inst = |name: &str, show: &str, b: [u8; 6]| Inst { name: name.into(), kind: b[0], col: b[1], row: b[2], width: b[3], ink: b[4], off: b[5], shown: [0xFFFF; 2], show: show.into() };
    let panel = Panel {
        insts: vec![
            inst("spd", "digits", [0, 4, 17, 3, 0x47, 0]),
            inst("alt", "digits", [0, 13, 17, 4, 0x47, 0]),
            inst("hdg", "digits", [0, 23, 17, 3, 0x47, 0]),
            inst("tape", "tape", [0, 11, 16, 9, 0x46, 0]),
            inst("thr", "bar", [0, 4, 19, 8, 0x60, 0x08]),
            inst("stall", "light", [0, 26, 19, 5, 0x57, 0]),
        ],
    };
    // the recording: 4 frames an update, as the game runs
    let mut sim = Sim::new(&craft);
    for (o, m) in [(0u16, 8000u16), (3, 7760)] {
        sim.cpu.poke(0xBC00 + o + 1, m as u8);
        sim.cpu.poke(0xBC00 + o + 2, (m >> 8) as u8);
    }
    let mut ups = Vec::new();
    let mut prev = 0u8;
    for n in 0..700u32 {
        let st = sim.state();
        let k = match n {
            0..450 => pilot(&st, n),
            450..490 => flight::FIRE | flight::DOWN,
            490..505 => flight::UP,
            _ => 0,
        };
        sim.controls(k, k & !prev);
        prev = k;
        sim.run(4);
        ups.push((k, 4u8));
    }
    let rec = Recording::from_updates(0x0000, &ups);
    let mut s = String::from(
        "# Skerry Post (games/skerry): Kit 7's flight records for the studio's\n\
         # flight editors (K7 tools): the world, the Tern, the panel and a\n\
         # recording. Made by ferrite_games::skerry::flight_zxa from the game's\n\
         # gen/world.asm, data.asm and main.c; the game builds from those.\n",
    );
    let item = |s: &mut String, name: &str, what: &str, lines: Vec<String>| {
        *s += &format!("flight {name} {what}\n");
        for l in lines {
            *s += &format!("~ {l}\n");
        }
    };
    item(&mut s, "skerry", "world", world.to_lines());
    item(&mut s, "tern", "craft", craft.to_lines());
    // the panel's preview: the game's glyph planes (relative to this
    // file) and its heading tape's strip (data.asm's compass)
    let compass = data.lines().skip_while(|l| !l.starts_with("compass:")).nth(1).and_then(|l| l.split('"').nth(1)).expect("compass");
    let mut lines = vec!["glyphs ../gen/glyphs.asm".to_string(), format!("strip {compass}")];
    lines.extend(panel.to_lines());
    item(&mut s, "panel", "panel", lines);
    let mut lines = vec!["start 8000 7760".to_string()];
    lines.extend(rec.to_lines());
    item(&mut s, "pilot", "rec", lines);
    s
}
