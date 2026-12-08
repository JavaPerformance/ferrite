//! Glimmerwood's graphics: sprites and tiles as ASCII art (original
//! designs), auto-tiled hedges, light palettes, and a preview sheet.

use zx_gfx::{Image, Sprite};

use crate::assets::sprite_from_art;

/// 16x16 sprite art; '#' = ink, anything else = paper. A black outline
/// is generated around the ink (so they read on any background).
pub type Art16 = [&'static str; 16];

/// Pip, facing right: wings raised, half way and level (the wing-beat
/// plays them up, half, level, half). A round abdomen with a dithered
/// glow behind, a round head with an eye and a curled antenna in front.
#[rustfmt::skip]
pub const PIP_UP: Art16 = [
    "    ##       ## ",
    "   #  #     #  #",
    "   #   #   #    ",
    "    #   #  ###  ",
    "     #  # ##### ",
    "      ##  ### ##",
    "        # ##### ",
    "       ### ###  ",
    "      ####      ",
    " # #  ###       ",
    "# ### #         ",
    " #####          ",
    "#######         ",
    " #####          ",
    "# ### #         ",
    " # # #          ",
];
#[rustfmt::skip]
pub const PIP_MID: Art16 = [
    "             ## ",
    " ###        #  #",
    "#   ##     #    ",
    "#     ##   ###  ",
    " ##     # ##### ",
    "   ###  # ### ##",
    "      ### ##### ",
    "       ### ###  ",
    "      ####      ",
    " # #  ###       ",
    "# ### #         ",
    " #####          ",
    "#######         ",
    " #####          ",
    "# ### #         ",
    " # # #          ",
];
#[rustfmt::skip]
pub const PIP_DOWN: Art16 = [
    "             ## ",
    "            #  #",
    "           #    ",
    "           ###  ",
    "          ##### ",
    " ###      ### ##",
    "#   ####  ##### ",
    " ###   ### ###  ",
    "      ####      ",
    " # #  ###       ",
    "# ### #         ",
    " #####          ",
    "#######         ",
    " #####          ",
    "# ### #         ",
    " # # #          ",
];
pub const PIP_FRAMES: [&Art16; 3] = [&PIP_UP, &PIP_MID, &PIP_DOWN];

#[rustfmt::skip]
pub const GLOOM_A: Art16 = [
    "                ",
    "      ####      ",
    "    ########    ",
    "   ##########   ",
    "  ############  ",
    "  ###  ##  ###  ",
    " ####  ##  #### ",
    " ############## ",
    " #####    ##### ",
    " ####  ##  #### ",
    " ############## ",
    " ############## ",
    " ## ###  ### ## ",
    " #   ##  ##   # ",
    "      #  #      ",
    "                ",
];
#[rustfmt::skip]
pub const GLOOM_B: Art16 = [
    "                ",
    "                ",
    "      ####      ",
    "    ########    ",
    "   ##########   ",
    "  ###  ##  ###  ",
    "  ###  ##  ###  ",
    " ############## ",
    " #####    ##### ",
    " ####  ##  #### ",
    " ############## ",
    " ############## ",
    "  ### #  # ###  ",
    "   #  ## ##  #  ",
    "  #    #  #   # ",
    "                ",
];
#[rustfmt::skip]
pub const MOTH_A: Art16 = [
    "                ",
    "  ##        ##  ",
    " #  #  ##  #  # ",
    " # # # ## # # # ",
    " #  # #### #  # ",
    " # ## #### ## # ",
    "  #  ######  #  ",
    "  ### #### ###  ",
    "   #  ####  #   ",
    "  #  # ## #  #  ",
    "  # #  ##  # #  ",
    "   ##  ##  ##   ",
    "       ##       ",
    "                ",
    "                ",
    "                ",
];
#[rustfmt::skip]
pub const MOTH_B: Art16 = [
    "                ",
    "                ",
    "                ",
    "     #    #     ",
    "    # #  # #    ",
    "   # # ## # #   ",
    "   ##  ##  ##   ",
    "  # ######## #  ",
    "  ## ###### ##  ",
    "   #  ####  #   ",
    "    #  ##  #    ",
    "     # ## #     ",
    "       ##       ",
    "                ",
    "                ",
    "                ",
];
#[rustfmt::skip]
pub const BAT_A: Art16 = [
    "                ",
    "                ",
    "#              #",
    "##    #  #    ##",
    "###   ####   ###",
    "####  #..#  ####",
    "##### #### #####",
    "################",
    " ## ######## ## ",
    "  #  ######  #  ",
    "      #  #      ",
    "                ",
    "                ",
    "                ",
    "                ",
    "                ",
];
#[rustfmt::skip]
pub const BAT_B: Art16 = [
    "                ",
    "                ",
    "                ",
    "                ",
    "      #  #      ",
    "      ####      ",
    "      #..#      ",
    "   ## #### ##   ",
    "  ############  ",
    " #############  ",
    " ##  ######  ## ",
    " #    #  #    # ",
    "#              #",
    "                ",
    "                ",
    "                ",
];
#[rustfmt::skip]
pub const SPIDER_A: Art16 = [
    "       #        ",
    "       #        ",
    "       #        ",
    "       #        ",
    "  #   ###   #   ",
    "   # ##### #    ",
    "#   #######   # ",
    " ### #.#.# ###  ",
    "    #######     ",
    " ### ##### ###  ",
    "#   #######   # ",
    "   #  ###  #    ",
    "  #   # #   #   ",
    "     #   #      ",
    "                ",
    "                ",
];
#[rustfmt::skip]
pub const SPIDER_B: Art16 = [
    "       #        ",
    "       #        ",
    "       #        ",
    "       #        ",
    "      ###       ",
    " #   #####   #  ",
    "  # ####### #   ",
    "### #.#.# ###   ",
    "    #######     ",
    "### ##### ####  ",
    "  # ####### #   ",
    " #   #####   #  ",
    "    #  #  #     ",
    "   #   #   #    ",
    "                ",
    "                ",
];
#[rustfmt::skip]
pub const WRAITH_A: Art16 = [
    "                ",
    "     #####      ",
    "    #######     ",
    "   ##  #  ##    ",
    "   ##  #  ##    ",
    "   #########    ",
    "  ###  #  ###   ",
    "  ###########   ",
    " #############  ",
    " ############## ",
    " ############# #",
    "  ###########   ",
    "   ## ### ###   ",
    "  #   ##    ##  ",
    "       #      # ",
    "                ",
];
#[rustfmt::skip]
pub const WRAITH_B: Art16 = [
    "                ",
    "      #####     ",
    "     #######    ",
    "    ##  #  ##   ",
    "    ##  #  ##   ",
    "    #########   ",
    "   ###  #  ###  ",
    "   ###########  ",
    "  ############# ",
    " ############## ",
    "# ############# ",
    "   ###########  ",
    "   ### ### ##   ",
    "  ##    ##   #  ",
    " #      #       ",
    "                ",
];
#[rustfmt::skip]
pub const PUFF_A: Art16 = [
    "                ",
    "                ",
    "                ",
    "      #  #      ",
    "    #  ##  #    ",
    "     # ## #     ",
    "   ## #### ##   ",
    "     ######     ",
    "   ## #### ##   ",
    "     # ## #     ",
    "    #  ##  #    ",
    "      #  #      ",
    "                ",
    "                ",
    "                ",
    "                ",
];
#[rustfmt::skip]
pub const PUFF_B: Art16 = [
    "                ",
    "  #     #    #  ",
    "     #      #   ",
    " #     # #     #",
    "   #   # #  #   ",
    "      #   #     ",
    " # #  #   #  #  ",
    "    ##     ##   ",
    "  #  #     #  # ",
    "      #   #     ",
    "  #   # #  #    ",
    " #  #  # #    # ",
    "    #       #   ",
    "  #     #     # ",
    "                ",
    "                ",
];
#[rustfmt::skip]
pub const DEW: Art16 = [
    "                ",
    "                ",
    "       ##       ",
    "       ##       ",
    "      ####      ",
    "     ######     ",
    "    ## #####    ",
    "    # ######    ",
    "   ## #######   ",
    "   ##########   ",
    "   ##########   ",
    "    ########    ",
    "     ######     ",
    "                ",
    "                ",
    "                ",
];

/// A sprite of the game with its art, label and pre-shift count.
pub struct SpriteDef {
    pub label: &'static str,
    pub art: &'static Art16,
    pub mirror: bool,
    pub shifts: usize,
    /// Placed below $8000 (rarely drawn, or only in a few gardens:
    /// contention matters less).
    pub low: bool,
}

pub const SPRITES: &[SpriteDef] = &[
    // Pip: three wing positions, right then left (the same distance apart
    // for each frame: pip_look adds spr_pip_l0 - spr_pip_r0 to face left).
    SpriteDef { label: "spr_pip_r0", art: &PIP_UP, mirror: false, shifts: 8, low: false },
    SpriteDef { label: "spr_pip_r1", art: &PIP_MID, mirror: false, shifts: 8, low: false },
    SpriteDef { label: "spr_pip_r2", art: &PIP_DOWN, mirror: false, shifts: 8, low: false },
    SpriteDef { label: "spr_pip_l0", art: &PIP_UP, mirror: true, shifts: 8, low: false },
    SpriteDef { label: "spr_pip_l1", art: &PIP_MID, mirror: true, shifts: 8, low: false },
    SpriteDef { label: "spr_pip_l2", art: &PIP_DOWN, mirror: true, shifts: 8, low: false },
    SpriteDef { label: "spr_gloom_a", art: &GLOOM_A, mirror: false, shifts: 4, low: false },
    SpriteDef { label: "spr_gloom_b", art: &GLOOM_B, mirror: false, shifts: 4, low: false },
    SpriteDef { label: "spr_moth_a", art: &MOTH_A, mirror: false, shifts: 4, low: false },
    SpriteDef { label: "spr_moth_b", art: &MOTH_B, mirror: false, shifts: 4, low: false },
    SpriteDef { label: "spr_bat_a", art: &BAT_A, mirror: false, shifts: 4, low: false },
    SpriteDef { label: "spr_bat_b", art: &BAT_B, mirror: false, shifts: 4, low: false },
    SpriteDef { label: "spr_spider_a", art: &SPIDER_A, mirror: false, shifts: 4, low: true },
    SpriteDef { label: "spr_spider_b", art: &SPIDER_B, mirror: false, shifts: 4, low: true },
    SpriteDef { label: "spr_wraith_a", art: &WRAITH_A, mirror: false, shifts: 4, low: true },
    SpriteDef { label: "spr_wraith_b", art: &WRAITH_B, mirror: false, shifts: 4, low: true },
    SpriteDef { label: "spr_puff_a", art: &PUFF_A, mirror: false, shifts: 4, low: true },
    SpriteDef { label: "spr_puff_b", art: &PUFF_B, mirror: false, shifts: 4, low: true },
    SpriteDef { label: "spr_dew", art: &DEW, mirror: false, shifts: 4, low: true },
];

pub fn sprite(def: &SpriteDef) -> Sprite {
    let s = sprite_from_art(&def.art[..]);
    if def.mirror {
        let mut m = s.flip_h();
        m.mask = None;
        m.generate_mask(zx_gfx::MaskKind::Outline);
        m
    } else {
        s
    }
}

// ------------------------------------------------------------------ tiles

/// Tile classes: which palette (attribute per light level) a tile uses
/// and whether it blocks Pip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Class {
    Ground = 0,
    Flower = 1,
    Hedge = 2,
    Stone = 3,
    Water = 4,
    Lantern = 5,
    LanternLit = 6,
    Path = 7,
    Dew = 8,
}

pub const CLASSES: usize = 9;

/// Attribute per light level (0 dark .. 3 brightest) for each class.
/// Paper stays black: light shows as ink colour, so sprites (which set
/// only the ink) never clash with it.
pub fn palette() -> [[u8; 4]; CLASSES] {
    const B: u8 = 0x40;
    [
        [1, 4, 4 | B, 6 | B | 0x10],  // ground: blue, green, bright green, yellow on red
        [3, 3 | B, 2 | B, 6 | B | 0x10], // flowers: magenta .. bright red, yellow on red
        [1, 4, 4 | B, 6 | B],         // hedge
        [1, 5, 7, 7 | B],             // stone: blue, cyan, white
        [1, 1 | B, 5 | B, 7 | B],     // water
        [7, 7, 7, 7 | B],             // lantern (unlit): grey
        [6 | B | 0x10, 6 | B | 0x10, 6 | B | 0x10, 6 | B | 0x10], // lit lamp: yellow on red
        [1, 5, 5 | B, 6 | B | 0x10],  // path
        [5 | B, 5 | B, 7 | B, 7 | B], // dewdrop: always sparkles
    ]
}

/// One 8x8 tile.
#[derive(Clone, Debug)]
pub struct Tile {
    pub name: String,
    pub bytes: [u8; 8],
    pub class: Class,
    pub solid: bool,
}

fn rows(a: [&str; 8]) -> [u8; 8] {
    let mut g = [0u8; 8];
    for (y, r) in a.iter().enumerate() {
        for (x, c) in r.chars().enumerate().take(8) {
            if c == '#' {
                g[y] |= 0x80 >> x;
            }
        }
    }
    g
}

/// Hedge texture before edges are cut.
const HEDGE: [&str; 8] = ["#.##.###", "##.#.#.#", ".###.##.", "#.#.###.", ".##.#.##", "##.##.#.", "#.###.##", ".#.##.##"];

/// The hedge tile for a neighbour mask (bit 0 N, 1 E, 2 S, 3 W = hedge).
fn hedge(mask: u8) -> [u8; 8] {
    let mut g = rows(HEDGE);
    let (n, e, s, w) = (mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0);
    let clear = |g: &mut [u8; 8], x: usize, y: usize| g[y] &= !(0x80 >> x);
    let set = |g: &mut [u8; 8], x: usize, y: usize| g[y] |= 0x80 >> x;
    if !n {
        for x in 0..8 {
            clear(&mut g, x, 0);
            if x % 3 != 1 {
                set(&mut g, x, 1);
            } else {
                clear(&mut g, x, 1);
                set(&mut g, x, 2);
            }
        }
    }
    if !s {
        for x in 0..8 {
            clear(&mut g, x, 7);
            if x % 3 != 2 {
                set(&mut g, x, 6);
            } else {
                clear(&mut g, x, 6);
            }
        }
    }
    if !w {
        for y in 0..8 {
            clear(&mut g, 0, y);
            if y % 3 != 1 {
                set(&mut g, 1, y);
            }
        }
    }
    if !e {
        for y in 0..8 {
            clear(&mut g, 7, y);
            if y % 3 != 2 {
                set(&mut g, 6, y);
            } else {
                clear(&mut g, 6, y);
            }
        }
    }
    // Round the outer corners.
    if !n && !w {
        clear(&mut g, 1, 1);
        clear(&mut g, 0, 1);
        clear(&mut g, 1, 0);
    }
    if !n && !e {
        clear(&mut g, 6, 1);
        clear(&mut g, 7, 1);
    }
    if !s && !w {
        clear(&mut g, 1, 6);
        clear(&mut g, 0, 6);
    }
    if !s && !e {
        clear(&mut g, 6, 6);
        clear(&mut g, 7, 6);
    }
    if !n && !e && !s && !w {
        g = rows(["..####..", ".#.##.#.", "##.#.###", "#.###.##", "##.##.##", "#.#.###.", ".##.##..", "..###..."]);
    }
    g
}

/// Glyph code of the first tile (tiles are glyphs 128-255).
pub const TILE_BASE: u8 = 128;

/// The tile set, in glyph order from 128.
pub fn tiles() -> Vec<Tile> {
    let t = |name: &str, a: [&str; 8], class: Class, solid: bool| Tile { name: name.into(), bytes: rows(a), class, solid };
    let mut v = vec![
        // 128-131: ground decorations (glyph 0 is plain ground)
        t("grass1", ["........", "........", "....#...", "...#.#..", "........", "........", "........", "........"], Class::Ground, false),
        t("grass2", ["........", ".#......", "........", "........", "......#.", ".....#..", "........", "........"], Class::Ground, false),
        t("grass3", ["........", "........", "........", ".#.#....", "..#.....", "........", "......#.", "........"], Class::Ground, false),
        t("pebble", ["........", "........", "........", "....##..", "...#..#.", "....##..", "........", "........"], Class::Ground, false),
        t("grass4", ["........", "......#.", ".....#..", "........", "........", ".#......", "#.#.....", "........"], Class::Ground, false),
        t("grass5", ["...#....", "..#.#...", "........", "........", "......#.", "........", "........", "..#....."], Class::Ground, false),
        // 132-133: flowers
        t("flower1", ["........", "..#.....", ".#.#....", "..#..#..", "..#.#.#.", ".....#..", ".....#..", "........"], Class::Flower, false),
        t("flower2", ["........", ".....#..", "....#.#.", ".#...#..", "#.#..#..", ".#......", ".#......", "........"], Class::Flower, false),
        // 134-135: water
        t("water1", ["........", ".##.....", "#..#..##", "....##..", "........", "...##...", "..#..#.#", "......#."], Class::Water, false),
        t("water2", ["........", "....##..", "##.#..#.", "..#.....", "........", ".##.....", "#..#.##.", "....#..#"], Class::Water, false),
        // 136-137: stone wall
        t("stone1", ["#######.", "#.....#.", "#.....#.", "#######.", "###.####", "..#.#...", "..#.#...", "###.####"], Class::Stone, true),
        t("stone2", ["###.####", "..#.#...", "..#.#...", "###.####", "#######.", "#.....#.", "#.....#.", "#######."], Class::Stone, true),
        // 138-139: path
        t("path1", ["........", "..#.....", "......#.", "...#....", "#.......", ".....#..", "..#.....", "......#."], Class::Path, false),
        t("path2", ["......#.", "#.......", "....#...", ".#......", ".....#..", "#.......", "...#..#.", "........"], Class::Path, false),
        // 140-143: lantern, unlit (top-left, top-right, bottom-left, bottom-right)
        t("lamp_tl", [".......#", "......##", ".....#..", "....#...", "....#...", "....#..#", "....#..#", "....#..."], Class::Lantern, true),
        t("lamp_tr", ["#.......", "##......", "..#.....", "...#....", "...#....", "#..#....", "#..#....", "...#...."], Class::Lantern, true),
        t("lamp_bl", ["....####", ".....#..", ".......#", ".......#", ".......#", ".......#", ".....###", "....####"], Class::Lantern, true),
        t("lamp_br", ["####....", "..#.....", "#.......", "#.......", "#.......", "#.......", "###.....", "####...."], Class::Lantern, true),
        // 144-147: lantern, lit (flame inside)
        t("lit_tl", [".......#", "......##", ".....###", "....####", "....##.#", "....#..#", "....##.#", "....###."], Class::LanternLit, true),
        t("lit_tr", ["#.......", "##......", "###.....", "####....", "#.##....", "#..#....", "#.##....", ".###...."], Class::LanternLit, true),
        t("lit_bl", ["....####", ".....#..", ".......#", ".......#", ".......#", ".......#", ".....###", "....####"], Class::Lantern, true),
        t("lit_br", ["####....", "..#.....", "#.......", "#.......", "#.......", "#.......", "###.....", "####...."], Class::Lantern, true),
        // 148-149: tree stump / rock (solid)
        t("rock_l", ["........", "...####.", "..#....#", ".#..#...", ".#...#..", "#.......", "#....#..", ".#######"], Class::Stone, true),
        t("rock_r", ["........", "####....", "....#...", "..#..#..", ".....#..", "......#.", "..#...#.", "#######."], Class::Stone, true),
        // a dewdrop (a pickup that appears in the grass)
        t("dew", ["...#....", "...#....", "..###...", ".##.##..", ".#####..", ".#####..", "..###...", "........"], Class::Dew, false),
    ];
    // 150-165: hedges by neighbour mask
    for m in 0..16u8 {
        v.push(Tile { name: format!("hedge{m}"), bytes: hedge(m), class: Class::Hedge, solid: true });
    }
    v
}

/// Glyph code of a named tile.
pub fn tile_code(name: &str) -> u8 {
    let i = tiles().iter().position(|t| t.name == name).unwrap_or_else(|| panic!("no tile {name}"));
    TILE_BASE + i as u8
}

/// A preview of every sprite and tile (in their dark and lit colours),
/// scaled, for looking at.
pub fn preview() -> Image {
    let ink = [0xFFu8, 0xFF, 0x40, 0xFF];
    let scale = 4;
    let mut img = Image::filled(16 * 18 * scale / 2 + 40, 300, [0, 0, 0, 255]);
    let put = |img: &mut Image, x0: usize, y0: usize, s: &Sprite, col: [u8; 4]| {
        for y in 0..s.height {
            for x in 0..s.width {
                let c = if s.pixel(x, y) {
                    col
                } else if s.opaque(x, y) {
                    [0, 0, 0, 255]
                } else {
                    [40, 40, 90, 255]
                };
                img.fill_rect(x0 + x * 2, y0 + y * 2, 2, 2, c);
            }
        }
    };
    for (i, d) in SPRITES.iter().enumerate() {
        let s = sprite(d);
        put(&mut img, 4 + (i % 9) * 36, 4 + (i / 9) * 36, &s, ink);
    }
    let pal = palette();
    let colour = |attr: u8| -> [u8; 4] {
        let p = zx_gfx::palette::PALETTE[((attr & 7) | if attr & 0x40 != 0 { 8 } else { 0 }) as usize];
        [p[0], p[1], p[2], 255]
    };
    for (i, t) in tiles().iter().enumerate() {
        for lvl in 0..4 {
            let a = pal[t.class as usize][lvl];
            let paper = zx_gfx::palette::PALETTE[(((a >> 3) & 7) | if a & 0x40 != 0 { 8 } else { 0 }) as usize];
            let x0 = 4 + (i % 22) * 14;
            let y0 = 90 + (i / 22) * 70 + lvl * 17;
            for y in 0..8 {
                for x in 0..8 {
                    let c = if t.bytes[y] & (0x80 >> x) != 0 { colour(a) } else { [paper[0], paper[1], paper[2], 255] };
                    img.fill_rect(x0 + x, y0 + y * 2, 1, 2, c);
                }
            }
        }
    }
    img.scaled(2)
}

/// Pip in context, for looking at: every frame (right- and left-facing)
/// in the dark garden and at the three lantern-light levels, painted as
/// the game paints him (bright white ink over the cell's paper), plus a
/// strip of the flight cycle. One Spectrum screen, unscaled.
pub fn pip_preview() -> Image {
    use zx_gfx::{Attr, Screen};
    let hash = |x: usize, y: usize, salt: usize| -> u32 {
        let mut h = (x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263) ^ (salt as u32).wrapping_mul(2246822519);
        h = (h ^ (h >> 13)).wrapping_mul(1274126177);
        h ^ (h >> 16)
    };
    let tiles = tiles();
    let pal = palette();
    let mut scr = Screen::filled(Attr(0));
    // ground with grass, its light level by zone
    let level = |col: usize, row: usize| -> usize {
        match (col / 8, row / 8) {
            (2, 0) => 3,
            (3, 0) => 2,
            (2, 1) => 1,
            _ => 0,
        }
    };
    for row in 0..24 {
        for col in 0..32 {
            let g = match hash(col, row, 5) % 8 {
                0 => tile_code("grass1"),
                1 => tile_code("grass2"),
                2 => tile_code("grass3"),
                3 => tile_code("grass4"),
                4 => tile_code("grass5"),
                _ => 0,
            };
            let bytes = if g == 0 { [0; 8] } else { tiles[(g - TILE_BASE) as usize].bytes };
            scr.put_glyph(col, row, &bytes, Attr(pal[Class::Ground as usize][level(col, row)]));
        }
    }
    let put = |scr: &mut Screen, s: &Sprite, x: usize, y: usize| {
        for yy in 0..16 {
            for xx in 0..16 {
                if s.opaque(xx, yy) {
                    scr.set_pixel(x + xx, y + yy, s.pixel(xx, yy));
                }
            }
        }
        for cy in y / 8..(y / 8 + 3).min(24) {
            for cx in x / 8..(x / 8 + 3).min(32) {
                let a = scr.attr(cx, cy).0;
                scr.set_attr(cx, cy, Attr((a & 0x38) | 0x47));
            }
        }
    };
    let mut pips: Vec<Sprite> = PIP_FRAMES.iter().map(|a| sprite(&SpriteDef { label: "", art: a, mirror: false, shifts: 8, low: false })).collect();
    pips.extend(PIP_FRAMES.iter().map(|a| sprite(&SpriteDef { label: "", art: a, mirror: true, shifts: 8, low: false })));
    let half = pips.len() / 2;
    // the dark: right-facing frames on row 0, left-facing on row 1
    for (i, d) in pips.iter().enumerate() {
        let (x, y) = (4 + (i % half) * 20, 4 + (i / half) * 24);
        put(&mut scr, d, x, y);
    }
    // the light: one of each frame per zone
    for (zone, (zx, zy)) in [(128usize, 0usize), (192, 0), (128, 64)].into_iter().enumerate() {
        for (i, d) in pips.iter().take(half).enumerate() {
            let (x, y) = (zx + 2 + (i % 2) * 28 + zone % 2, zy + 4 + (i / 2) * 28 + (i % 2) * 3);
            put(&mut scr, d, x, y);
        }
    }
    // a flight strip across the bottom of the dark: the cycle, moving right
    let cycle = pip_cycle();
    for (k, &f) in cycle.iter().chain(cycle.iter()).enumerate() {
        put(&mut scr, &pips[f], 2 + k * 30, 140 + (k % 2) * 3);
    }
    scr.render(false)
}

/// Pip's wing-beat: indexes into his frames, a step every 2 frames of
/// play (pip_beat in game.asm).
pub fn pip_cycle() -> Vec<usize> {
    vec![0, 1, 2, 1]
}
