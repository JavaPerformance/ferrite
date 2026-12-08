//! Rooms (games/rooms): Kit 4's demo, a flick-screen platformer in C on
//! the Kit's maps and rooms (map.asm), platform physics (plat.asm) and
//! resources (bank.asm). Its world is games/rooms/gfx/world.zxa (tiles,
//! meta-tiles, 24 rooms, entities: the graphics studio's map editor), its
//! sprites games/rooms/gfx/sprites.anim. This module makes the generated
//! sources from them: `gen/world.asm` and the 128K's bank image exactly
//! as the studio's save writes them (`zx_assets::map::export::doc_asm`),
//! the Sprites 2 frames and the font's glyph planes.

use std::collections::HashMap;
use std::path::PathBuf;

use zx_assets::map::MapItem;
use zx_assets::model::Document;

use crate::assets::glyph_planes_asm;
use crate::project::Project;

/// Entity type numbers (world.zxa's `type` lines; main.c's T_*).
pub const T_START: u8 = 0;
pub const T_SPARK: u8 = 1;
pub const T_CRAWLER: u8 = 2;
pub const T_BAT: u8 = 3;
pub const T_LIFT: u8 = 4;
pub const T_ELEV: u8 = 5;

pub fn world_path() -> PathBuf {
    crate::games_dir().join("rooms/gfx/world.zxa")
}

pub fn sprites_path() -> PathBuf {
    crate::games_dir().join("rooms/gfx/sprites.anim")
}

/// games/rooms/gfx/world.zxa.
pub fn world() -> Document {
    let path = world_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    zx_assets::text::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The world's map item.
pub fn map() -> MapItem {
    MapItem::find(&world(), "world").unwrap_or_else(|e| panic!("world.zxa: {e}"))
}

/// The generated files of a world document: its export (gen/world.asm)
/// and bank images, as the studio's save writes them.
pub fn world_files(doc: &Document) -> Result<HashMap<String, Vec<u8>>, String> {
    let e = doc.export.clone().ok_or("world.zxa: no export path")?;
    let (asm, files) = zx_assets::map::export::doc_asm(doc, &e.prefix, &e.path)?;
    let mut g = HashMap::new();
    g.insert(e.path, asm.into_bytes());
    g.extend(files);
    Ok(g)
}

pub fn assets() -> HashMap<String, Vec<u8>> {
    let mut g = world_files(&world()).unwrap_or_else(|e| panic!("{e}"));
    let path = sprites_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let sprites = zx_assets::text::parse(&text).map(|d| d.to_anim_file()).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (asm, _) = sprites.to_asm("gfx_");
    g.insert("gen/sprites.asm".into(), asm.into_bytes());
    // The font at 32-127; the map's tiles go in at 128 (map_init).
    let font = crate::font::font();
    let mut glyphs = [[0u8; 8]; 256];
    for (i, gl) in font.glyphs.iter().enumerate() {
        glyphs[font.first as usize + i] = *gl;
    }
    g.insert("gen/glyphs.asm".into(), glyph_planes_asm("glyphs", &glyphs).into_bytes());
    g
}

pub fn project() -> Project {
    let mut p = Project::new(crate::games_dir().join("rooms"));
    p.generated = assets();
    p
}
