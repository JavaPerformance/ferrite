//! Glimmerwood's gardens: ASCII maps compiled into tile maps (auto-tiled
//! hedges, scattered grass) and level headers for the Z80 code.
//!
//! Map characters (32 x 22, screen rows 2-23):
//!   `#` hedge (solid)   `=` stone wall (solid)   `R` rock (2 wide, solid)
//!   `~` pond            `*` flowers              `.` gravel path
//!   `L` lantern (top-left of a 2x2 block)        `P` Pip's start
//!   `m` duskmoth  `g` gloom  `b` flitter (bat)  `s` thornspider  `w` wraith
//!   `d` dewdrop spot    space: grass

use std::fmt::Write;

use crate::art::tile_code;

pub const W: usize = 32;
pub const H: usize = 22;
/// First screen row of the playfield.
pub const TOP: usize = 2;

pub struct LevelDef {
    pub name: &'static str,
    pub map: [&'static str; H],
}

/// Enemy type codes (shared with the Z80 code: see game.asm ET_*).
pub const ET_MOTH: u8 = 1;
pub const ET_GLOOM: u8 = 2;
pub const ET_BAT: u8 = 3;
pub const ET_SPIDER: u8 = 4;
pub const ET_WRAITH: u8 = 5;

#[rustfmt::skip]
pub const LEVELS: &[LevelDef] = &[
    LevelDef { name: "THE OLD GATE", map: [
        "################################",
        "#                              #",
        "#  L                        L  #",
        "#                              #",
        "#    **                  **    #",
        "#                              #",
        "#    ###      .....     ###    #",
        "#    ###     .......    ###    #",
        "#            ...P...           #",
        "#             .....            #",
        "#  ~~~~                   m    #",
        "#  ~~~~        L               #",
        "#  ~~~~                        #",
        "#                        d     #",
        "#      ##              ##      #",
        "#      ##  g           ##      #",
        "#                              #",
        "#   **          m        **    #",
        "#                              #",
        "#            RR    RR          #",
        "#                              #",
        "################################",
    ]},
    LevelDef { name: "HEDGE MAZE", map: [
        "################################",
        "#                    #         #",
        "#  L       m         #      L  #",
        "#                    #         #",
        "#   ######     ####  #  ####   #",
        "#        #     #     #     #   #",
        "#        #     #  g        #   #",
        "#  ####  #     ######   ####   #",
        "#     #  #                     #",
        "#     #        P         b     #",
        "#     ####   L      ####       #",
        "#                      #       #",
        "#   *       #########  #  ###  #",
        "#                   #     #    #",
        "#  ####   d         #     #    #",
        "#     #       ###   #  L  #    #",
        "#     #  m      #   #     #    #",
        "#  L  #         #   ####  #    #",
        "#     ######    #          *   #",
        "#               #              #",
        "#     *         #     ....     #",
        "################################",
    ]},
    LevelDef { name: "LILY POND", map: [
        "################################",
        "#    s                  s      #",
        "#  L                        L  #",
        "#                              #",
        "#        ..............        #",
        "#      ...            ...      #",
        "#     ..   ~~~~~~~~~~   ..     #",
        "#     .  ~~~~~~~~~~~~~~  .     #",
        "#  m  . ~~~~~~~~~~~~~~~~ .     #",
        "#     . ~~~~~~~~~~~~~~~~ .     #",
        "#     .  ~~~~~~~~~~~~~~  .     #",
        "#     ..   ~~~~~~~~~~   ..     #",
        "#      ...     P      ...      #",
        "#        ..............    g   #",
        "#   **                    **   #",
        "#                              #",
        "#  L       d                L  #",
        "#                              #",
        "#   **                    **   #",
        "#                              #",
        "#                              #",
        "################################",
    ]},
    LevelDef { name: "STONE CIRCLE", map: [
        "################################",
        "#                              #",
        "#  L          b             L  #",
        "#                              #",
        "#        ====      ====        #",
        "#      ==              ==      #",
        "#     =       ....       =     #",
        "#    =    m   .  .        =    #",
        "#    =        .L .        =    #",
        "#             .  .             #",
        "#                              #",
        "#    =    g     P         =    #",
        "#    =                    =    #",
        "#     =        d         =     #",
        "#      ==              ==      #",
        "#        ====      ====        #",
        "#                              #",
        "#  L           m            L  #",
        "#                              #",
        "#  **        ******        **  #",
        "#                              #",
        "################################",
    ]},
    LevelDef { name: "THE ORCHARD", map: [
        "################################",
        "#      s                       #",
        "#  L                        L  #",
        "#                              #",
        "#    RR     RR     RR     RR   #",
        "#                              #",
        "#  m                       m   #",
        "#       RR     RR     RR       #",
        "#                              #",
        "#    RR     RR  L  RR     RR   #",
        "#                              #",
        "#       RR     RR     RR       #",
        "#               P              #",
        "#    RR     RR     RR     RR   #",
        "#           d             g    #",
        "#       RR     RR     RR       #",
        "#                              #",
        "#  L                        L  #",
        "#                              #",
        "#   ****      ****      ****   #",
        "#                              #",
        "################################",
    ]},
    LevelDef { name: "THE LABYRINTH", map: [
        "################################",
        "#     #        #        #      #",
        "# L   #        #        #  L   #",
        "#     #  ####  #######  #      #",
        "#     #  #     #      b #      #",
        "#     #  #     #        #      #",
        "####  #  #  #######  ####  #####",
        "#      m #  #     #        #   #",
        "#        #  #  L  #        #   #",
        "#  #######  #     #######  #   #",
        "#  #        #     #     #      #",
        "#  #        #     #     #      #",
        "#  ####  #######  #  #  ####   #",
        "#     #         P    #w        #",
        "#     #              #         #",
        "####  ####  #######  ####  #####",
        "#     #    g#        #  #      #",
        "# L   #     #        #  #  L   #",
        "#     ####  #  ####  #  #      #",
        "#     #        #    d          #",
        "#     #        #               #",
        "################################",
    ]},
    LevelDef { name: "WILLOW WALK", map: [
        "################################",
        "#   s       ~~~~~~             #",
        "#  L        ~~~~~~          L  #",
        "#     ......~~~~~~......       #",
        "#     .     ~~~~~~     .   m   #",
        "#     .     ~~~~~~     .       #",
        "#     .      ....      .       #",
        "#     .......    .......       #",
        "#          .      .            #",
        "#   ~~~~   .   L  .   ~~~~     #",
        "#   ~~~~   .      .   ~~~~     #",
        "#   ~~~~   ....P...   ~~~~  w  #",
        "#                              #",
        "#     *                  *     #",
        "#        ~~~~~~~~~~~~~~        #",
        "#        ~~~~~~~~~~~~~~   d    #",
        "#  L              m         L  #",
        "#                              #",
        "#   ****                ****   #",
        "#                              #",
        "#                              #",
        "################################",
    ]},
    LevelDef { name: "THE HOLLOW", map: [
        "################################",
        "#                              #",
        "#  L         ======         L  #",
        "#            =    =            #",
        "#    ###     = m  =     ###    #",
        "#    #                    #    #",
        "#    #   w              b #    #",
        "#            ..L ..            #",
        "#  ####      ..  ..      ####  #",
        "#            ......            #",
        "#      RR             RR       #",
        "#              P               #",
        "#  L   RR             RR    L  #",
        "#                              #",
        "#  ####    g        d    ####  #",
        "#     #                  #     #",
        "#     #     ======       #     #",
        "#                =             #",
        "#              L =             #",
        "#   **      =    =        **   #",
        "#                              #",
        "################################",
    ]},
];

/// A compiled level.
pub struct Level {
    pub name: String,
    /// 32 x 22 glyph codes.
    pub map: Vec<u8>,
    pub pip: (u8, u8),
    /// Lantern top-left cells (column, screen row).
    pub lanterns: Vec<(u8, u8)>,
    /// (type, x, y) in pixels.
    pub enemies: Vec<(u8, u8, u8)>,
    pub dews: Vec<(u8, u8)>,
}

fn hash(x: usize, y: usize, salt: usize) -> u32 {
    let mut h = (x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263) ^ (salt as u32).wrapping_mul(2246822519);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^ (h >> 16)
}

pub fn compile(n: usize, def: &LevelDef) -> Result<Level, String> {
    let g: Vec<Vec<char>> = def.map.iter().map(|r| r.chars().collect()).collect();
    for (y, r) in g.iter().enumerate() {
        if r.len() != W {
            return Err(format!("{}: row {y} is {} wide", def.name, r.len()));
        }
    }
    let at = |x: i32, y: i32| -> char {
        if x < 0 || y < 0 || x >= W as i32 || y >= H as i32 { '#' } else { g[y as usize][x as usize] }
    };
    let mut map = vec![0u8; W * H];
    let mut lv = Level { name: def.name.into(), map: Vec::new(), pip: (0, 0), lanterns: vec![], enemies: vec![], dews: vec![] };
    let mut lamp_cells = vec![false; W * H];
    for y in 0..H {
        for x in 0..W {
            if g[y][x] == 'L' {
                lv.lanterns.push((x as u8, (y + TOP) as u8));
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    if x + dx >= W || y + dy >= H || !matches!(g[y + dy][x + dx], 'L' | ' ') {
                        return Err(format!("{}: lantern at {x},{y} needs a free 2x2 block", def.name));
                    }
                    lamp_cells[(y + dy) * W + x + dx] = true;
                }
            }
        }
    }
    let names = ["lamp_tl", "lamp_tr", "lamp_bl", "lamp_br"];
    for &(lx, ly) in &lv.lanterns {
        let (lx, ly) = (lx as usize, ly as usize - TOP);
        for (i, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].iter().enumerate() {
            map[(ly + dy) * W + lx + dx] = tile_code(names[i]);
        }
    }
    let mut rock_left = false;
    for y in 0..H {
        for x in 0..W {
            if lamp_cells[y * W + x] {
                continue;
            }
            let c = g[y][x];
            let (xi, yi) = (x as i32, y as i32);
            let px = (x * 8) as u8;
            let py = ((y + TOP) * 8) as u8;
            let tile = match c {
                '#' => {
                    let is = |dx: i32, dy: i32| at(xi + dx, yi + dy) == '#';
                    let m = is(0, -1) as u8 | (is(1, 0) as u8) << 1 | (is(0, 1) as u8) << 2 | (is(-1, 0) as u8) << 3;
                    tile_code(&format!("hedge{m}"))
                }
                '=' => tile_code(if (x + y) % 2 == 0 { "stone1" } else { "stone2" }),
                'R' => {
                    rock_left = !rock_left;
                    tile_code(if rock_left { "rock_l" } else { "rock_r" })
                }
                '~' => tile_code(if hash(x, y, n) % 2 == 0 { "water1" } else { "water2" }),
                '*' => tile_code(if hash(x, y, n) % 2 == 0 { "flower1" } else { "flower2" }),
                '.' => tile_code(if hash(x, y, n) % 2 == 0 { "path1" } else { "path2" }),
                ' ' | 'P' | 'm' | 'g' | 'b' | 's' | 'w' | 'd' => {
                    match c {
                        'P' => lv.pip = (px.saturating_sub(4), py.saturating_sub(4)),
                        'm' => lv.enemies.push((ET_MOTH, px, py)),
                        'g' => lv.enemies.push((ET_GLOOM, px, py)),
                        'b' => lv.enemies.push((ET_BAT, px, py)),
                        's' => lv.enemies.push((ET_SPIDER, px, py)),
                        'w' => lv.enemies.push((ET_WRAITH, px, py)),
                        'd' => lv.dews.push((px, py)),
                        _ => {}
                    }
                    match hash(x, y, n + 7) % 16 {
                        0 => tile_code("grass1"),
                        1 => tile_code("grass2"),
                        2 => tile_code("grass3"),
                        3 => tile_code("grass4"),
                        4 => tile_code("grass5"),
                        5 if hash(x, y, 3) % 3 == 0 => tile_code("pebble"),
                        _ => 0,
                    }
                }
                other => return Err(format!("{}: unknown map character {other:?} at {x},{y}", def.name)),
            };
            map[y * W + x] = tile;
        }
        if rock_left {
            return Err(format!("{}: row {y} has an unpaired rock", def.name));
        }
    }
    if lv.pip == (0, 0) {
        return Err(format!("{}: no P", def.name));
    }
    // Pip starts where he can move every way: the nearest position to the
    // P cell that his hitbox does not overlap a wall.
    let (px, py) = (lv.pip.0 as i32, lv.pip.1 as i32);
    let start = (0..=8)
        .flat_map(|d: i32| (-d..=d).flat_map(move |dx: i32| [(dx, d - dx.abs()), (dx, dx.abs() - d)]))
        .map(|(dx, dy)| (px + dx, py + dy))
        .find(|&(x, y)| !pip_blocked(&map, x, y))
        .ok_or_else(|| format!("{}: no room for Pip near P", def.name))?;
    lv.pip = (start.0 as u8, start.1 as u8);
    if lv.lanterns.is_empty() || lv.lanterns.len() > 6 {
        return Err(format!("{}: {} lanterns (1-6)", def.name, lv.lanterns.len()));
    }
    if lv.enemies.len() > 4 {
        return Err(format!("{}: {} enemies (at most 4: with Pip and a dewdrop, 6 sprites)", def.name, lv.enemies.len()));
    }
    // Lantern light boxes (10x10 cells around each) must not overlap.
    for (i, a) in lv.lanterns.iter().enumerate() {
        for b in &lv.lanterns[i + 1..] {
            let (dx, dy) = ((a.0 as i32 - b.0 as i32).abs(), (a.1 as i32 - b.1 as i32).abs());
            if dx < 10 && dy < 10 {
                return Err(format!("{}: lanterns {a:?} and {b:?} are too close", def.name));
            }
        }
    }
    lv.map = map;
    Ok(lv)
}

/// The game's own collision test for Pip (pip_blocked in game.asm): his
/// sprite at x, y touches a solid cell at one of the hitbox corners
/// (x+2, y+3) .. (x+13, y+12), or leaves the playfield. `map` is a
/// level's 32 x 22 glyphs (screen rows 2-23).
pub fn pip_blocked(map: &[u8], x: i32, y: i32) -> bool {
    if !(17..177).contains(&y) || !(0..240).contains(&x) {
        return true;
    }
    let tiles = crate::art::tiles();
    let solid = |px: i32, py: i32| -> bool {
        let (cx, cy) = (px >> 3, (py >> 3) - TOP as i32);
        if !(0..W as i32).contains(&cx) || !(0..H as i32).contains(&cy) {
            return true;
        }
        let g = map[cy as usize * W + cx as usize];
        g >= crate::art::TILE_BASE && tiles[(g - crate::art::TILE_BASE) as usize].solid
    };
    solid(x + 2, y + 3) || solid(x + 13, y + 3) || solid(x + 13, y + 12) || solid(x + 2, y + 12)
}

/// Every pixel position Pip can reach from his start (moving a pixel at a
/// time, as the game moves him: a move into a blocked position is refused).
pub fn pip_reach(lv: &Level) -> std::collections::HashSet<(i32, i32)> {
    let start = (lv.pip.0 as i32, lv.pip.1 as i32);
    let mut seen = std::collections::HashSet::from([start]);
    let mut todo = vec![start];
    while let Some((x, y)) = todo.pop() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let p = (x + dx, y + dy);
            if !seen.contains(&p) && !pip_blocked(&lv.map, p.0, p.1) {
                seen.insert(p);
                todo.push(p);
            }
        }
    }
    seen
}

/// Pip at x, y lights the lantern at (col, row) (pip_lanterns in
/// game.asm: his centre within 10 pixels of the lantern's 16 x 16 block).
pub fn touches_lantern(x: i32, y: i32, lantern: (u8, u8)) -> bool {
    let (lx, ly) = (lantern.0 as i32 * 8 - 10, lantern.1 as i32 * 8 - 10);
    (0..36).contains(&(x + 8 - lx)) && (0..36).contains(&(y + 8 - ly))
}

pub fn all() -> Vec<Level> {
    LEVELS.iter().enumerate().map(|(i, d)| compile(i, d).unwrap_or_else(|e| panic!("{e}"))).collect()
}

/// Level data for the Z80 code: a table of level addresses, and per
/// level: name (0-terminated), Pip x, y, lanterns (count, col, row ...),
/// enemies (count, type, x, y ...), dewdrops (count, x, y ...), then the
/// ZX0-compressed map (704 bytes).
pub fn levels_asm(levels: &[Level]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "NLEVELS equ {}\nlevel_table:", levels.len());
    for i in 0..levels.len() {
        let _ = writeln!(out, "        dw level_{i}");
    }
    for (i, l) in levels.iter().enumerate() {
        let _ = writeln!(out, "level_{i}:\n        db \"{}\",0", l.name);
        let _ = writeln!(out, "        db {},{}", l.pip.0, l.pip.1);
        let lan: Vec<String> = l.lanterns.iter().map(|(c, r)| format!("{c},{r}")).collect();
        let _ = writeln!(out, "        db {}{}{}", l.lanterns.len(), if lan.is_empty() { "" } else { "," }, lan.join(","));
        let en: Vec<String> = l.enemies.iter().map(|(t, x, y)| format!("{t},{x},{y}")).collect();
        let _ = writeln!(out, "        db {}{}{}", l.enemies.len(), if en.is_empty() { "" } else { "," }, en.join(","));
        let dw: Vec<String> = l.dews.iter().map(|(x, y)| format!("{x},{y}")).collect();
        let _ = writeln!(out, "        db {}{}{}", l.dews.len(), if dw.is_empty() { "" } else { "," }, dw.join(","));
        let packed = zx_pack::zx0::compress(&l.map);
        out += &crate::assets::bytes_asm(&format!("level_{i}_map"), &packed);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_compile() {
        let errs: Vec<String> = LEVELS.iter().enumerate().filter_map(|(i, d)| compile(i, d).err()).collect();
        assert!(errs.is_empty(), "{}", errs.join("\n"));
        let l = all();
        assert_eq!(l.len(), 8);
        for lv in &l {
            assert_eq!(lv.map.len(), W * H);
            let packed = zx_pack::zx0::compress(&lv.map);
            assert_eq!(zx_pack::zx0::decompress(&packed).unwrap(), lv.map);
        }
    }

    /// Every garden can be finished: Pip starts free to move, and from
    /// there he can reach every lantern (exactly as the game's collision
    /// test lets him move; a passage must be two cells wide for him).
    #[test]
    fn every_lantern_can_be_reached() {
        for lv in all() {
            assert!(!pip_blocked(&lv.map, lv.pip.0 as i32, lv.pip.1 as i32), "{}: Pip starts in a wall", lv.name);
            let reach = pip_reach(&lv);
            for &l in &lv.lanterns {
                assert!(reach.iter().any(|&(x, y)| touches_lantern(x, y, l)), "{}: Pip cannot reach the lantern at {l:?}", lv.name);
            }
        }
    }
}
