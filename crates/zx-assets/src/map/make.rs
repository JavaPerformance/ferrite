//! Rooms from a description (the AI's `make_map`, the map studio's
//! "New rooms..."): a deterministic generator that reads a few words of
//! the description (how many rooms, ladders, slopes, hazards, a tower or
//! a corridor), lays the rooms out on a grid with the map's own
//! meta-tiles (found by their tiles' flags; made when missing, in the
//! style sheet's colours), places items, and keeps changing what it made
//! until the reachability check ([`super::reach`]) reaches every room
//! and item with the map's physics. Always a proposal: nothing is
//! applied without the person's yes.

use super::reach::reach;
use super::{EntClass, EntType, Entity, Exit, MapItem, Meta, Room, LADDER, PLATFORM, SLOPE_L, SLOPE_R, SOLID};
use crate::model::Document;
use crate::style::StyleSheet;

/// What to make.
#[derive(Clone, Debug)]
pub struct GenSpec {
    pub description: String,
    /// Rooms to add (0: from the description, else 4).
    pub rooms: usize,
    /// Of those, how many are on the 48K (from the first).
    pub rooms48: Option<usize>,
    pub seed: u64,
    /// Name prefix of the new rooms.
    pub prefix: String,
}

/// What came out: the map with the new rooms, and the check.
#[derive(Clone, Debug)]
pub struct Generated {
    pub map: MapItem,
    pub new_rooms: Vec<String>,
    pub summary: String,
    pub reachable: bool,
    pub tries: usize,
    pub notes: Vec<String>,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
}

/// The keys of the metas the generator builds with.
struct Kit {
    empty: char,
    solid: char,
    platform: char,
    ladder: char,
    hazard: Option<char>,
    slope_r: Option<char>,
    slope_l: Option<char>,
}

fn words_number(d: &str) -> Option<usize> {
    let w: Vec<&str> = d.split(|c: char| !c.is_alphanumeric()).collect();
    for (i, x) in w.iter().enumerate() {
        if let Ok(n) = x.parse::<usize>()
            && w.get(i + 1).is_some_and(|n| n.starts_with("room"))
        {
            return Some(n);
        }
    }
    None
}

/// Find (or make) the metas: by the flags of their tiles.
fn kit(doc: &Document, map: &mut MapItem, style: Option<&StyleSheet>, notes: &mut Vec<String>) -> Result<Kit, String> {
    let tiles = map.tiles_item(doc)?.clone();
    let tf: Vec<u8> = tiles.tiles.iter().map(|t| super::flag_bits(&t.flags)).collect();
    let blank = tiles.tiles.iter().position(|t| super::export::tile_lines(&t.sprite) == [0; 8] && t.flags.is_empty());
    let tile_with = |want: u8, not: u8| tf.iter().position(|f| f & want == want && f & not == 0);
    let meta_all = |map: &MapItem, f: &dyn Fn(u8) -> bool| map.metas.iter().find(|m| m.tiles.iter().all(|t| tf.get(*t as usize).is_some_and(|x| f(*x)))).map(|m| m.key);
    let ink = style.map(|s| s.ink_or_default()).unwrap_or(7);
    let paper = style.map(|s| s.paper_or_default()).unwrap_or(0);
    let mut get = |map: &mut MapItem, what: &str, pick: &dyn Fn(u8) -> bool, tile: Option<usize>, colour: u8| -> Option<char> {
        if let Some(k) = meta_all(map, pick) {
            return Some(k);
        }
        let t = tile?;
        let key = map.free_key()?;
        map.metas.push(Meta { key, tiles: [t as u16; 4], attrs: [colour; 4] });
        notes.push(format!("made meta-tile '{key}' ({what}) from tile {t}"));
        Some(key)
    };
    let attr = |i: u8| (paper << 3) | (i & 7);
    let empty = get(map, "empty", &|f| f == 0, blank, attr(ink)).ok_or("no empty tile (a blank tile without flags)")?;
    let solid = get(map, "ground", &|f| f & SOLID != 0, tile_with(SOLID, 0), attr(4) | 0x40).ok_or("no solid tile (tile flags solid)")?;
    let platform = get(map, "platform", &|f| f & PLATFORM != 0 && f & LADDER == 0, tile_with(PLATFORM, LADDER), attr(6)).unwrap_or(solid);
    let ladder = get(map, "ladder", &|f| f & LADDER != 0, tile_with(LADDER, 0), attr(5)).ok_or("no ladder tile (tile flags ladder)")?;
    let hazard = get(map, "hazard", &|f| f & super::HAZARD != 0, tile_with(super::HAZARD, 0), attr(2) | 0x40);
    let slope_r = get(map, "slope", &|f| f & SLOPE_R != 0, tile_with(SLOPE_R, 0), attr(4));
    let slope_l = get(map, "slope", &|f| f & SLOPE_L != 0, tile_with(SLOPE_L, 0), attr(4));
    Ok(Kit { empty, solid, platform, ladder, hazard, slope_r, slope_l })
}

/// Make rooms. The map keeps its tiles, metas, types and rooms; new
/// rooms go to the right of (or below, for a tower) the rooms there.
pub fn generate(doc: &Document, base: &MapItem, spec: &GenSpec, style: Option<&StyleSheet>) -> Result<Generated, String> {
    if base.kind.later().is_some() || !base.kind.physics() {
        return Err(format!("{} maps: rooms are made in a later stage", base.kind.word()));
    }
    let d = spec.description.to_ascii_lowercase();
    let n = if spec.rooms > 0 { spec.rooms } else { words_number(&d).unwrap_or(4) }.clamp(1, 64);
    let tower = d.contains("tower") || d.contains("vertical") || d.contains("shaft");
    let ladders = d.contains("ladder") || tower;
    let slopes = d.contains("slope") || d.contains("hill");
    let hazards = d.contains("hazard") || d.contains("spike") || d.contains("danger") || d.contains("lava");
    let few_items = d.contains("no item") || d.contains("without item");
    let mut notes = Vec::new();
    let mut best: Option<Generated> = None;
    for attempt in 0..12 {
        let mut map = base.clone();
        let k = kit(doc, &mut map, style, &mut notes)?;
        if map.etype("item").is_none() && !map.types.iter().any(|t| t.class == EntClass::Item) {
            let id = (0..=127).find(|i| !map.types.iter().any(|t| t.id == *i)).unwrap_or(1);
            map.types.push(EntType { name: "item".into(), class: EntClass::Item, id });
        }
        let item_type = map.types.iter().find(|t| t.class == EntClass::Item).map(|t| t.name.clone()).unwrap_or_default();
        let mut rng = Rng(spec.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(attempt as u64 * 7919 + 1) | 1);
        let (w, h) = map.size;
        let origin = if map.rooms.is_empty() {
            (0, 0)
        } else if tower {
            (map.rooms.iter().map(|r| r.at.0).min().unwrap_or(0), map.rooms.iter().map(|r| r.at.1).max().unwrap_or(0) + 1)
        } else {
            (map.rooms.iter().map(|r| r.at.0).max().unwrap_or(0) + 1, map.rooms.iter().map(|r| r.at.1).min().unwrap_or(0))
        };
        let fresh = map.rooms.is_empty();
        let cols = if tower { 1 } else if n > 6 { n.div_ceil(2) } else { n };
        let mut names = Vec::new();
        for i in 0..n {
            let (gx, gy) = if tower { (0, i as i32) } else { ((i % cols) as i32, (i / cols) as i32) };
            let name = (0..)
                .map(|j| if j == 0 { format!("{}{}", spec.prefix, i + 1) } else { format!("{}{}_{j}", spec.prefix, i + 1) })
                .find(|nm| map.room(nm).is_none())
                .expect("a free name");
            let mut r = Room::new(&name, w, h, k.empty);
            r.at = (origin.0 + gx, origin.1 + gy);
            r.on48 = spec.rooms48.map(|m| i < m).unwrap_or(false);
            r.title = format!("Room {}", i + 1);
            names.push(name);
            map.rooms.push(r);
        }
        // Shape every new room by its neighbours.
        let first_new = map.rooms.len() - n;
        for ri in first_new..map.rooms.len() {
            let at = map.rooms[ri].at;
            let has = |dx: i32, dy: i32| map.rooms.iter().any(|o| o.at == (at.0 + dx, at.1 + dy));
            let (left, right, up, down) = (has(-1, 0), has(1, 0), has(0, -1), has(0, 1));
            let cells = shape(&k, &mut rng, w, h, left, right, up, down, ladders, slopes, hazards);
            map.rooms[ri].cells = cells;
            // Items: above platform tops.
            if !few_items {
                let tops = standing_spots(&map, &k, ri);
                let count = 1 + rng.below(2);
                for _ in 0..count {
                    if tops.is_empty() {
                        break;
                    }
                    let (cx, cy) = tops[rng.below(tops.len())];
                    let (x, y) = ((cx * 16 + 4) as u8, ((map.top_row() + cy * 2) * 8).saturating_sub(12) as u8);
                    if !map.rooms[ri].ents.iter().any(|e| e.x == x && e.y == y) {
                        map.rooms[ri].ents.push(Entity { kind: item_type.clone(), x, y, param: 0 });
                    }
                }
            }
        }
        if fresh {
            let tops = standing_spots(&map, &k, first_new);
            let (cx, cy) = tops.first().copied().unwrap_or((1, h - 2));
            map.start = (map.rooms[first_new].name.clone(), (cx * 16 + 4) as u8, ((map.top_row() + cy * 2) * 8).saturating_sub(map.physics.body_h as usize) as u8);
            if let Some(t) = map.types.iter().find(|t| t.class == EntClass::Spawn).map(|t| t.name.clone()) {
                map.rooms[first_new].ents.push(Entity { kind: t, x: map.start.1, y: map.start.2, param: 0 });
            }
        }
        for r in &mut map.rooms[first_new..] {
            r.exits = [Exit::Auto, Exit::Auto, Exit::Auto, Exit::Auto];
        }
        let mut doc2 = doc.clone();
        if let Some(i) = doc2.items.iter().position(|it| it.name() == base.name) {
            doc2.items[i] = map.to_item();
        } else {
            doc2.items.push(map.to_item());
        }
        let r = reach(&doc2, &map, false)?;
        let mut ok = r.all_rooms(&map, false) && r.missed_items().is_empty();
        let mut summary = r.summary(&map, false);
        if ok && map.rooms.iter().any(|r| r.on48) {
            let r48 = reach(&doc2, &map, true)?;
            ok = r48.all_rooms(&map, true) && r48.missed_items().iter().all(|(room, _)| !map.rooms[*room].on48);
            summary += &format!("; {}", r48.summary(&map, true));
        }
        let g = Generated { map, new_rooms: names, summary, reachable: ok, tries: attempt + 1, notes: notes.clone() };
        if ok {
            return Ok(g);
        }
        if best.is_none() {
            best = Some(g);
        }
    }
    let mut g = best.expect("one attempt");
    g.notes.push("no layout passed the reachability check: the first is proposed with what it misses".into());
    Ok(g)
}

/// The places (meta x, meta y) a body can stand on: an empty meta above a
/// solid or platform one.
fn standing_spots(map: &MapItem, k: &Kit, r: usize) -> Vec<(usize, usize)> {
    let (w, h) = map.size;
    let c = &map.rooms[r].cells;
    let mut v = Vec::new();
    for y in 1..h {
        for x in 1..w - 1 {
            let below = c[y * w + x];
            if c[(y - 1) * w + x] == k.empty && (below == k.solid || below == k.platform) {
                v.push((x, y));
            }
        }
    }
    v
}

#[allow(clippy::too_many_arguments)]
fn shape(k: &Kit, rng: &mut Rng, w: usize, h: usize, left: bool, right: bool, up: bool, down: bool, ladders: bool, slopes: bool, hazards: bool) -> Vec<char> {
    let mut c = vec![k.empty; w * h];
    let set = |c: &mut Vec<char>, x: usize, y: usize, v: char| {
        if x < w && y < h {
            c[y * w + x] = v;
        }
    };
    // Floor and walls.
    for x in 0..w {
        set(&mut c, x, h - 1, k.solid);
        set(&mut c, x, 0, k.solid);
    }
    for y in 0..h {
        set(&mut c, 0, y, k.solid);
        set(&mut c, w - 1, y, k.solid);
    }
    // Doors at floor level to the sides (two metas high).
    for (on, x) in [(left, 0), (right, w - 1)] {
        if on {
            for y in h - 4..h - 1 {
                set(&mut c, x, y, k.empty);
            }
        }
    }
    // Platform levels every 3 metas up from the floor.
    let mut levels: Vec<usize> = Vec::new();
    let mut y = h as i32 - 4;
    while y >= 2 {
        levels.push(y as usize);
        y -= 3;
    }
    let mut ladder_cols = Vec::new();
    for (li, &ly) in levels.iter().enumerate() {
        let segs = 1 + rng.below(2);
        for s in 0..segs {
            let len = 3 + rng.below(3);
            let span = (w - 2).saturating_sub(len).max(1);
            let x0 = 1 + (s * span / segs.max(1) + rng.below(span / segs.max(1) + 1)).min(span);
            for x in x0..(x0 + len).min(w - 1) {
                set(&mut c, x, ly, k.platform);
            }
            if ladders && (li == 0 || rng.chance(50)) {
                let lx = x0 + rng.below(len.min(w - 1 - x0));
                ladder_cols.push((lx, ly));
            }
        }
    }
    // Ladders from a platform down to the level below.
    for &(lx, ly) in &ladder_cols {
        set(&mut c, lx, ly, k.ladder);
        let mut yy = ly + 1;
        while yy < h - 1 && c[yy * w + lx] == k.empty {
            set(&mut c, lx, yy, k.ladder);
            yy += 1;
        }
    }
    // Up and down: a shaft with a ladder through the ceiling / floor.
    if up {
        let x = w / 2;
        for y in 0..h - 1 {
            if c[y * w + x] == k.empty || c[y * w + x] == k.solid || c[y * w + x] == k.platform {
                set(&mut c, x, y, k.ladder);
            }
        }
    }
    if down {
        let x = w / 2 - 2;
        set(&mut c, x, h - 1, k.ladder);
        for y in (h - 4).max(1)..h - 1 {
            if c[y * w + x] == k.empty {
                set(&mut c, x, y, k.ladder);
            }
        }
    }
    // A hill of slopes on the floor.
    if slopes && let (Some(sr), Some(sl)) = (k.slope_r, k.slope_l) {
        let x = 3 + rng.below(w.saturating_sub(8).max(1));
        if (x..x + 3).all(|xx| c[(h - 2) * w + xx] == k.empty) {
            set(&mut c, x, h - 2, sr);
            set(&mut c, x + 1, h - 2, k.solid);
            set(&mut c, x + 2, h - 2, sl);
        }
    }
    // A hazard pit in the floor (jumpable: one meta).
    if hazards && let Some(hz) = k.hazard {
        let x = 4 + rng.below(w.saturating_sub(9).max(1));
        if c[(h - 2) * w + x] == k.empty && c[(h - 1) * w + x] == k.solid {
            set(&mut c, x, h - 1, hz);
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Item, Tile, TilesItem};

    pub(crate) fn tiles_doc() -> Document {
        let mut tiles = Vec::new();
        let mk = |rows: [&str; 8], flags: &[&str]| Tile { sprite: zx_gfx::Sprite::from_ascii(&rows), flags: flags.iter().map(|s| s.to_string()).collect() };
        let e = "........";
        tiles.push(mk([e; 8], &[]));
        tiles.push(mk(["########", "#.#.#.#.", "########", ".#.#.#.#", "########", "#.#.#.#.", "########", ".#.#.#.#"], &["solid"]));
        tiles.push(mk(["########", "#..#..#.", e, e, e, e, e, e], &["platform"]));
        tiles.push(mk(["#......#", "########", "#......#", "#......#", "#......#", "########", "#......#", "#......#"], &["ladder"]));
        tiles.push(mk([e, e, e, e, "...#...#", "..##..##", ".###.###", "########"], &["hazard"]));
        let mut doc = Document::default();
        doc.items.push(Item::Tiles(TilesItem { name: "tiles".into(), w: 8, h: 8, tiles }));
        let mut m = MapItem::new("world", "tiles");
        m.rooms.clear();
        doc.items.push(m.to_item());
        doc
    }

    #[test]
    fn rooms_that_reach() {
        let doc = tiles_doc();
        let base = MapItem::find(&doc, "world").unwrap();
        let spec = GenSpec { description: "a cave of 5 rooms with ladders and spikes".into(), rooms: 0, rooms48: Some(3), seed: 7, prefix: "cave".into() };
        let g = generate(&doc, &base, &spec, None).unwrap();
        assert_eq!(g.new_rooms.len(), 5);
        assert!(g.map.check(Some(&doc)).is_empty(), "{:?}", g.map.check(Some(&doc)));
        assert!(g.reachable, "{} ({} tries) {:?}", g.summary, g.tries, g.notes);
        assert!(g.map.rooms.iter().filter(|r| r.on48).count() == 3);
        // Deterministic.
        let again = generate(&doc, &base, &spec, None).unwrap();
        assert_eq!(again.map, g.map);
    }
}
