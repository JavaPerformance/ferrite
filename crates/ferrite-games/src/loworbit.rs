//! Low Orbit (games/loworbit): Kit 6's demo, a planet-defence side
//! scroller in C. Its art is games/loworbit/gfx: orbit.zxa (the band's
//! tiles and its scroll map: the map studio edits it) and sprites.anim
//! (the animation editor). This module makes the generated sources from
//! them: the band's export (zx_assets::map::scroll: the layers' scl_def
//! records, their maps, the pods), the glyph planes (the font, the band's
//! tiles at 128, the stars), the Sprites 2 frames, the XOR graphics and
//! the sound tables.

use std::collections::HashMap;

use zx_assets::map::MapItem;
use zx_assets::model::Item;

use crate::assets::{glyph_planes_asm, note_tables_asm, xor8_asm};
use crate::project::Project;

/// The band's tiles are glyphs from 128 (orbit.zxa's `tiles band`).
pub const T_BAND: usize = 128;
/// A live pod (two tiles), a withered one.
pub const T_POD: usize = 184;
pub const T_WITHERED: usize = 186;
/// The stars: a dot at pixel x 0-7 of the cell's line 3.
pub const T_STAR: usize = 216;

/// The ship's bolt and a raider's bullet (XOR objects, 8 pixels wide).
pub const BOLT: [u8; 2] = [0xFF, 0x7E];
pub const BULLET: [u8; 3] = [0x40, 0xE0, 0x40];

fn read(name: &str) -> String {
    let path = crate::games_dir().join("loworbit/gfx").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// gfx/orbit.zxa and its scroll map.
pub fn orbit() -> (zx_assets::model::Document, MapItem) {
    let doc = zx_assets::text::parse(&read("orbit.zxa")).unwrap_or_else(|e| panic!("orbit.zxa: {e}"));
    let map = doc.items.iter().find_map(|it| MapItem::from_item(it)).expect("orbit.zxa: no map").unwrap_or_else(|e| panic!("orbit.zxa: {e}"));
    (doc, map)
}

pub fn assets() -> HashMap<String, Vec<u8>> {
    let mut g = HashMap::new();
    let (doc, map) = orbit();
    let e = zx_assets::map::scroll::export(&doc, &map, "map_").unwrap_or_else(|e| panic!("orbit.zxa: {e}"));
    g.insert("gen/orbit.asm".into(), e.asm.into_bytes());
    let font = crate::font::font();
    let mut glyphs = [[0u8; 8]; 256];
    for (i, gl) in font.glyphs.iter().enumerate() {
        glyphs[font.first as usize + i] = *gl;
    }
    let tiles = doc.items.iter().find_map(|it| if let Item::Tiles(t) = it { Some(t) } else { None }).expect("orbit.zxa: no tiles");
    for (i, t) in tiles.tiles.iter().enumerate() {
        glyphs[T_BAND + i] = zx_assets::map::export::tile_lines(&t.sprite);
    }
    for x in 0..8 {
        glyphs[T_STAR + x][3] = 0x80 >> x;
    }
    g.insert("gen/glyphs.asm".into(), glyph_planes_asm("glyphs", &glyphs).into_bytes());
    let anims = zx_assets::text::parse(&read("sprites.anim")).map(|d| d.to_anim_file()).unwrap_or_else(|e| panic!("sprites.anim: {e}"));
    let (sprites, _) = anims.to_asm("gfx_");
    g.insert("gen/sprites.asm".into(), sprites.into_bytes());
    g.insert("gen/xor.asm".into(), (xor8_asm("gfx_bolt", &BOLT) + &xor8_asm("gfx_bullet", &BULLET)).into_bytes());
    g.insert("gen/notes.asm".into(), note_tables_asm().into_bytes());
    g
}

pub fn project() -> Project {
    let mut p = Project::new(crate::games_dir().join("loworbit"));
    p.generated = assets();
    p
}
