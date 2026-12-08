//! Assets of the kit demo (games/kit/demo).

use std::collections::HashMap;

use crate::assets::{glyph_planes_asm, note_tables_asm, sprite_frame_asm, sprite_from_art};
use crate::project::Project;

#[rustfmt::skip]
const BALL: [&str; 16] = [
    "                ",
    "     ######     ",
    "   ##########   ",
    "  ###  #######  ",
    "  ##  ########  ",
    " ###  ######### ",
    " ############## ",
    " ############## ",
    " ############## ",
    " ############## ",
    "  ############  ",
    "  ############  ",
    "   ##########   ",
    "     ######     ",
    "                ",
    "                ",
];

#[rustfmt::skip]
const SHIP: [&str; 16] = [
    "                ",
    "       ##       ",
    "       ##       ",
    "      ####      ",
    "      #..#      ",
    "     ##..##     ",
    "     ######     ",
    "    ########    ",
    "   ##########   ",
    "  ############  ",
    " ###  ####  ### ",
    " ##   ####   ## ",
    " #    #  #    # ",
    "      #  #      ",
    "                ",
    "                ",
];

pub fn assets() -> HashMap<String, Vec<u8>> {
    let mut g = HashMap::new();
    let font = crate::font::font();
    let mut glyphs = [[0u8; 8]; 256];
    for (i, gl) in font.glyphs.iter().enumerate() {
        glyphs[font.first as usize + i] = *gl;
    }
    // Tiles 128-131: a dotted floor in four phases.
    glyphs[128] = [0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00];
    glyphs[129] = [0x00, 0x22, 0x00, 0x00, 0x00, 0x88, 0x00, 0x00];
    glyphs[130] = [0x81, 0x00, 0x00, 0x18, 0x18, 0x00, 0x00, 0x81];
    glyphs[131] = [0x00, 0x00, 0x24, 0x00, 0x00, 0x24, 0x00, 0x00];
    g.insert("gen/glyphs.asm".into(), glyph_planes_asm("glyphs", &glyphs).into_bytes());
    let mut s = sprite_frame_asm("gfx_ball", &sprite_from_art(&BALL), 4);
    s += &sprite_frame_asm("gfx_ship", &sprite_from_art(&SHIP), 8);
    g.insert("gen/sprites.asm".into(), s.into_bytes());
    g.insert("gen/notes.asm".into(), note_tables_asm().into_bytes());
    g
}

pub fn project() -> Project {
    let mut p = Project::new(crate::games_dir().join("kit/demo"));
    p.generated = assets();
    p
}

/// The same demo in C (`games/kit/demo-c`), with the same assets.
pub fn project_c() -> Project {
    let mut p = Project::new(crate::games_dir().join("kit/demo-c"));
    p.generated = assets();
    p
}

/// The same demo in BASIC (`games/kit/demo-bas`), with the same assets.
pub fn project_bas() -> Project {
    let mut p = Project::new(crate::games_dir().join("kit/demo-bas"));
    p.generated = assets();
    p
}
