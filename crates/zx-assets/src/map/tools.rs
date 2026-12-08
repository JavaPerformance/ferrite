//! Map editing helpers: auto-tiling, duplicate tiles and meta-tiles
//! (flips and rotations included), what is unused, room operations.

use super::export::tile_lines;
use super::{MapItem, Meta};
use crate::model::TilesItem;

/// The neighbour mask of a cell for an auto group: 1 up, 2 right, 4 down,
/// 8 left (a neighbour off the room counts as the group: ground goes on).
pub fn neighbour_mask(map: &MapItem, room: usize, group: usize, x: usize, y: usize) -> u8 {
    let (w, h) = map.size;
    let g = &map.autos[group];
    let inside = |xx: i32, yy: i32| -> bool {
        if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
            return true;
        }
        let c = map.rooms[room].cells[yy as usize * w + xx as usize];
        g.rules.iter().any(|(_, k)| *k == c)
    };
    let (x, y) = (x as i32, y as i32);
    (inside(x, y - 1) as u8) | (inside(x + 1, y) as u8) << 1 | (inside(x, y + 1) as u8) << 2 | (inside(x - 1, y) as u8) << 3
}

/// The group's meta for a mask: the exact rule, else the one sharing the
/// most bits (ties: the first), else none.
pub fn pick(map: &MapItem, group: usize, mask: u8) -> Option<char> {
    let g = &map.autos[group];
    g.rules.iter().find(|(m, _)| *m == mask).or_else(|| g.rules.iter().max_by_key(|(m, _)| (!(m ^ mask) & 15).count_ones())).map(|(_, k)| *k)
}

/// Paint auto group `group` at x, y of `room` and fix up the cells of the
/// group around it. Returns the cells changed.
pub fn auto_paint(map: &mut MapItem, room: usize, group: usize, x: usize, y: usize) -> Vec<(usize, usize)> {
    let (w, h) = map.size;
    let Some(first) = map.autos.get(group).and_then(|g| g.rules.first()).map(|r| r.1) else { return Vec::new() };
    let mut changed = Vec::new();
    if !map.autos[group].rules.iter().any(|(_, k)| *k == map.rooms[room].cells[y * w + x]) {
        map.rooms[room].cells[y * w + x] = first;
    }
    for yy in y.saturating_sub(1)..(y + 2).min(h) {
        for xx in x.saturating_sub(1)..(x + 2).min(w) {
            let c = map.rooms[room].cells[yy * w + xx];
            if !map.autos[group].rules.iter().any(|(_, k)| *k == c) {
                continue;
            }
            let m = neighbour_mask(map, room, group, xx, yy);
            if let Some(k) = pick(map, group, m)
                && k != c
            {
                map.rooms[room].cells[yy * w + xx] = k;
                changed.push((xx, yy));
            }
        }
    }
    if !changed.contains(&(x, y)) {
        changed.push((x, y));
    }
    changed
}

/// How two tiles are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Same {
    Exact,
    FlipH,
    FlipV,
    Rot180,
}

impl Same {
    pub fn word(self) -> &'static str {
        match self {
            Same::Exact => "the same as",
            Same::FlipH => "a left-right mirror of",
            Same::FlipV => "an upside-down copy of",
            Same::Rot180 => "a half turn of",
        }
    }
}

fn flip_h(l: [u8; 8]) -> [u8; 8] {
    l.map(|b| b.reverse_bits())
}
fn flip_v(mut l: [u8; 8]) -> [u8; 8] {
    l.reverse();
    l
}

/// Duplicate tiles: (later tile, earlier tile, how). Blank tiles count.
pub fn duplicate_tiles(t: &TilesItem) -> Vec<(usize, usize, Same)> {
    let lines: Vec<[u8; 8]> = t.tiles.iter().map(|x| tile_lines(&x.sprite)).collect();
    let mut out = Vec::new();
    for j in 0..lines.len() {
        for i in 0..j {
            let (a, b) = (lines[i], lines[j]);
            let how = if a == b {
                Some(Same::Exact)
            } else if flip_h(a) == b {
                Some(Same::FlipH)
            } else if flip_v(a) == b {
                Some(Same::FlipV)
            } else if flip_v(flip_h(a)) == b {
                Some(Same::Rot180)
            } else {
                None
            };
            if let Some(h) = how {
                // The same attributes too, for an exact duplicate.
                if h != Same::Exact || t.tiles[i].sprite.attrs == t.tiles[j].sprite.attrs {
                    out.push((j, i, h));
                    break;
                }
            }
        }
    }
    out
}

/// Duplicate meta-tiles: (later, earlier, how): the same tiles and
/// colours, or the mirror (tiles swapped left-right and each mirrored).
pub fn duplicate_metas(map: &MapItem, t: Option<&TilesItem>) -> Vec<(char, char, Same)> {
    let lines = |i: u16| t.and_then(|t| t.tiles.get(i as usize)).map(|x| tile_lines(&x.sprite));
    let mut out = Vec::new();
    for j in 0..map.metas.len() {
        for i in 0..j {
            let (a, b) = (&map.metas[i], &map.metas[j]);
            if a.tiles == b.tiles && a.attrs == b.attrs {
                out.push((b.key, a.key, Same::Exact));
                break;
            }
            // Mirror: b's TL is a's TR mirrored, and so on.
            let pairs = [(0, 1), (1, 0), (2, 3), (3, 2)];
            let mirrored = pairs.iter().all(|&(k, l)| {
                b.attrs[k] == a.attrs[l] && matches!((lines(b.tiles[k]), lines(a.tiles[l])), (Some(x), Some(y)) if x == flip_h(y))
            });
            if mirrored {
                out.push((b.key, a.key, Same::FlipH));
                break;
            }
        }
    }
    out
}

/// Use tile `keep` wherever `drop` is used (metas and animations). The
/// tile itself stays (unused) in the tiles item.
pub fn merge_tile(map: &mut MapItem, drop: u16, keep: u16) -> usize {
    let mut n = 0;
    for m in &mut map.metas {
        for t in &mut m.tiles {
            if *t == drop {
                *t = keep;
                n += 1;
            }
        }
    }
    for a in &mut map.anims {
        for t in std::iter::once(&mut a.tile).chain(a.frames.iter_mut()) {
            if *t == drop {
                *t = keep;
                n += 1;
            }
        }
    }
    n
}

/// Use meta `keep` wherever `drop` is, and remove `drop`.
pub fn merge_meta(map: &mut MapItem, drop: char, keep: char) -> usize {
    let mut n = 0;
    for r in &mut map.rooms {
        for c in &mut r.cells {
            if *c == drop {
                *c = keep;
                n += 1;
            }
        }
    }
    for g in &mut map.autos {
        for (_, k) in &mut g.rules {
            if *k == drop {
                *k = keep;
            }
        }
    }
    map.metas.retain(|m| m.key != drop);
    n
}

/// Tiles no meta-tile or animation uses.
pub fn unused_tiles(map: &MapItem, ntiles: usize) -> Vec<usize> {
    let mut used = vec![false; ntiles];
    for m in &map.metas {
        for t in m.tiles {
            if let Some(u) = used.get_mut(t as usize) {
                *u = true;
            }
        }
    }
    for a in &map.anims {
        for t in std::iter::once(a.tile).chain(a.frames.iter().copied()) {
            if let Some(u) = used.get_mut(t as usize) {
                *u = true;
            }
        }
    }
    (0..ntiles).filter(|&i| !used[i]).collect()
}

/// Meta-tiles no room uses.
pub fn unused_metas(map: &MapItem) -> Vec<char> {
    map.metas.iter().map(|m| m.key).filter(|k| !map.rooms.iter().any(|r| r.cells.contains(k))).collect()
}

/// A new meta-tile of one tile in all four places.
pub fn solid_meta(key: char, tile: u16, attr: u8) -> Meta {
    Meta { key, tiles: [tile; 4], attrs: [attr; 4] }
}

/// A free grid place next to room `r` (right, down, left, up), for a new
/// linked room.
pub fn free_place_near(map: &MapItem, r: usize) -> (i32, i32) {
    let (x, y) = map.rooms[r].at;
    for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
        let p = (x + dx, y + dy);
        if !map.rooms.iter().any(|o| o.at == p) {
            return p;
        }
    }
    let maxx = map.rooms.iter().map(|o| o.at.0).max().unwrap_or(0);
    (maxx + 1, y)
}

#[cfg(test)]
mod tests {
    use super::super::AutoGroup;
    use super::*;
    use crate::model::Tile;

    #[test]
    fn auto_tiling_picks_by_neighbours() {
        let mut m = MapItem::new("m", "t");
        m.metas.push(solid_meta('=', 1, 7)); // top of the ground
        m.metas.push(solid_meta('#', 2, 7)); // inside
        m.autos.push(AutoGroup { name: "ground".into(), rules: vec![(0b1110, '='), (0b1111, '#'), (0b1010, '=')] });
        let w = m.size.0;
        // A ground row at the bottom, then one more row on top of part of it.
        for x in 0..w {
            auto_paint(&mut m, 0, 0, x, 10);
        }
        assert_eq!(m.rooms[0].cells[10 * w + 5], '=', "nothing above: top");
        auto_paint(&mut m, 0, 0, 5, 9);
        assert_eq!(m.rooms[0].cells[9 * w + 5], '=');
        assert_eq!(m.rooms[0].cells[10 * w + 5], '#', "now under ground: inside");
    }

    #[test]
    fn duplicates_with_flips() {
        let a = zx_gfx::Sprite::from_ascii(&["##......", "#.......", "........", "........", "........", "........", "........", "........"]);
        let tiles = TilesItem {
            name: "t".into(),
            w: 8,
            h: 8,
            tiles: vec![
                Tile { sprite: a.clone(), flags: vec![] },
                Tile { sprite: a.flip_h(), flags: vec![] },
                Tile { sprite: a.clone(), flags: vec![] },
                Tile { sprite: a.rotate_180(), flags: vec![] },
            ],
        };
        let d = duplicate_tiles(&tiles);
        assert_eq!(d, vec![(1, 0, Same::FlipH), (2, 0, Same::Exact), (3, 0, Same::Rot180)]);
        let mut m = MapItem::new("m", "t");
        m.metas = vec![Meta { key: 'a', tiles: [0, 2, 0, 0], attrs: [7; 4] }, Meta { key: 'b', tiles: [0, 2, 0, 0], attrs: [7; 4] }, Meta { key: 'c', tiles: [1, 1, 1, 1], attrs: [7; 4] }];
        let dm = duplicate_metas(&m, Some(&tiles));
        assert!(dm.contains(&('b', 'a', Same::Exact)), "{dm:?}");
        assert!(dm.iter().any(|(x, y, s)| *x == 'c' && *y == 'a' && *s == Same::FlipH), "{dm:?}");
        assert_eq!(merge_tile(&mut m, 2, 0), 2);
        m.rooms[0].cells[0] = 'b';
        assert_eq!(merge_meta(&mut m, 'b', 'a'), 1);
        assert_eq!(m.rooms[0].cells[0], 'a');
        assert_eq!(unused_tiles(&m, 4), vec![2, 3]);
    }
}
