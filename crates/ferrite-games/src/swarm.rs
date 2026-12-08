//! Swarm (games/swarm): Kit 3's demo, a formation shooter in C. Its
//! sprites and animations are games/swarm/gfx/swarm.anim (the studio's
//! animation editor edits that file); this module makes the generated
//! sources from it: the Sprites 2 frames and step lists, the hive's
//! tiles (the same drawings as character-cell glyphs), the XOR graphics
//! and the sound tables.

use std::collections::HashMap;

use zx_gfx::anim::AnimFile;
use zx_gfx::Sprite;

use crate::assets::{glyph_planes_asm, note_tables_asm, xor8_asm};
use crate::project::Project;

/// The hive's tiles: a drone is two glyphs side by side.
pub const T_MITE_A: usize = 128;
pub const T_HORNET_A: usize = 132;
pub const T_STAR: usize = 136;

/// The shot and the bomb, 8 pixels wide (4 lines each: XORed off and on
/// every frame, each line costs).
pub const SHOT: [u8; 4] = [0x10, 0x38, 0x10, 0x10];
pub const BOMB: [u8; 4] = [0x38, 0x7C, 0x38, 0x10];

pub fn anim_path() -> std::path::PathBuf {
    crate::games_dir().join("swarm/gfx/swarm.anim")
}

/// games/swarm/gfx/swarm.anim, read through zx-assets (the graphics
/// studio's reader, U5.0: format 1, or format 2 once the studio adds
/// layers or file settings; layers are merged into the Kit's frames).
pub fn anim_file() -> AnimFile {
    let path = anim_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    zx_assets::text::parse(&text).map(|d| d.to_anim_file()).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The ink of an 8-pixel column of a sprite as a glyph.
fn glyph_of(s: &Sprite, col: usize) -> [u8; 8] {
    let mut g = [0u8; 8];
    for (y, row) in g.iter_mut().enumerate().take(s.height.min(8)) {
        for x in 0..8 {
            if col * 8 + x < s.width && s.pixel(col * 8 + x, y) {
                *row |= 0x80 >> x;
            }
        }
    }
    g
}

pub fn assets() -> HashMap<String, Vec<u8>> {
    let anims = anim_file();
    let mut g = HashMap::new();
    let font = crate::font::font();
    let mut glyphs = [[0u8; 8]; 256];
    for (i, gl) in font.glyphs.iter().enumerate() {
        glyphs[font.first as usize + i] = *gl;
    }
    let image = |name: &str| &anims.images.iter().find(|i| i.name == name).unwrap_or_else(|| panic!("swarm.anim: no image {name}")).sprite;
    for (at, name) in [(T_MITE_A, "mite_a"), (T_MITE_A + 2, "mite_b"), (T_HORNET_A, "hornet_a"), (T_HORNET_A + 2, "hornet_b")] {
        glyphs[at] = glyph_of(image(name), 0);
        glyphs[at + 1] = glyph_of(image(name), 1);
    }
    glyphs[T_STAR] = [0, 0, 0, 0x10, 0, 0, 0, 0];
    glyphs[T_STAR + 1] = [0, 0x40, 0xE0, 0x40, 0, 0, 0, 0];
    g.insert("gen/glyphs.asm".into(), glyph_planes_asm("glyphs", &glyphs).into_bytes());
    let (sprites, _) = anims.to_asm("gfx_");
    g.insert("gen/sprites.asm".into(), sprites.into_bytes());
    g.insert("gen/xor.asm".into(), (xor8_asm("gfx_shot", &SHOT) + &xor8_asm("gfx_bomb", &BOMB)).into_bytes());
    g.insert("gen/notes.asm".into(), note_tables_asm().into_bytes());
    g
}

pub fn project() -> Project {
    let mut p = Project::new(crate::games_dir().join("swarm"));
    p.generated = assets();
    p
}
