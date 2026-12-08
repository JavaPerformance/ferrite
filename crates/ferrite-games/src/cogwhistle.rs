//! Cogwhistle (games/cogwhistle): Kit 8's demo, an isometric game in C on
//! the Kit's isometric rooms (iso.asm). Its four storerooms, block types
//! and figures are games/cogwhistle/gfx/cogwhistle.zxa (an `iso` item and
//! images: the graphics studio's isometric editor, U5.5); this module
//! makes the generated sources from it: gen/iso.asm exactly as the
//! studio's export writes it (`zx_assets::iso::room::export`) and the
//! font's glyph planes (gen/glyphs.asm). [`write_gen`] refreshes the
//! copies in gen/ (the studio's Build & Run builds from them).

use std::collections::HashMap;
use std::path::PathBuf;

use zx_assets::iso::room::{self, IsoItem};
use zx_assets::model::Document;

use crate::assets::glyph_planes_asm;
use crate::project::Project;

pub fn doc_path() -> PathBuf {
    crate::games_dir().join("cogwhistle/gfx/cogwhistle.zxa")
}

/// games/cogwhistle/gfx/cogwhistle.zxa.
pub fn doc() -> Document {
    let path = doc_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    zx_assets::text::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The tower: the document's iso item.
pub fn tower() -> IsoItem {
    IsoItem::from_doc(&doc(), "tower").expect("no iso item 'tower'").unwrap_or_else(|e| panic!("{e}"))
}

/// The generated sources (path in the project, contents).
pub fn assets() -> HashMap<String, Vec<u8>> {
    let d = doc();
    let it = IsoItem::from_doc(&d, "tower").expect("no iso item 'tower'").unwrap_or_else(|e| panic!("{e}"));
    let mut g = HashMap::new();
    g.insert("gen/iso.asm".into(), room::export(&d, &it, "cw").into_bytes());
    let font = crate::font::font();
    let mut glyphs = [[0u8; 8]; 256];
    for (i, gl) in font.glyphs.iter().enumerate() {
        glyphs[font.first as usize + i] = *gl;
    }
    g.insert("gen/glyphs.asm".into(), glyph_planes_asm("glyphs", &glyphs).into_bytes());
    g
}

/// Write the generated sources into games/cogwhistle/gen; returns the
/// files that changed.
pub fn write_gen() -> Vec<String> {
    let dir = crate::games_dir().join("cogwhistle");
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

pub fn project() -> Project {
    let mut p = Project::new(crate::games_dir().join("cogwhistle"));
    p.generated = assets();
    p
}
