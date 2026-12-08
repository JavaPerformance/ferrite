//! A map as the Game Kit reads it (games/kit/map.asm): the descriptor
//! (map_desc), the meta-tile table, the tile flags, the tiles' glyph
//! lines, the animations, the physics (pf_params), and the rooms as
//! resources for bk_load (zx-pack's resource table: the 48K's rooms in
//! main RAM, the others in 128K banks, ZX0-packed).

use std::fmt::Write as _;

use zx_pack::banks::{self, Place, Resource};

use super::{EntClass, MapItem, ANIM};
use crate::model::Document;

/// map_desc's version byte.
pub const VERSION: u8 = 1;
/// Bytes before a room's meta-tiles, less the spawns (map.asm).
pub const ROOM_HEAD: usize = 11;

/// One room as exported.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomData {
    pub name: String,
    /// Unpacked (what room_load leaves in ROOM_BUF).
    pub raw: Vec<u8>,
    /// Stored (packed if it shrank).
    pub stored: usize,
    pub packed: bool,
    /// Its bank, None: main RAM.
    pub bank: Option<u8>,
}

/// The map's data for a build.
#[derive(Clone, Debug, PartialEq)]
pub struct MapExport {
    /// Assembler (no ORG: main RAM wherever it is included): the
    /// descriptor `<prefix><name>`, `<prefix><name>_phys`, the tables,
    /// zx-pack's resource table and the main-RAM rooms.
    pub asm: String,
    /// Each bank's image from $C000 (bank blocks), in the order given.
    pub banks: Vec<(u8, Vec<u8>)>,
    pub rooms: Vec<RoomData>,
    /// Main RAM bytes the asm takes (with up to 510 of alignment).
    pub main_bytes: usize,
    /// Items on the 128K and on the 48K.
    pub items: (usize, usize),
    /// The item bit of each room's entities (None: not an item).
    pub item_bits: Vec<Vec<Option<u8>>>,
}

/// The meta-tile table: 3 pages (TL TR BL BR glyphs, the same for the
/// attributes, then 64 bytes of meta flags).
pub fn meta_table(map: &MapItem, tile_flags: &[u8]) -> Vec<u8> {
    let mut t = vec![0u8; 512 + 64];
    let animated: Vec<u16> = map.anims.iter().map(|a| a.tile).collect();
    for (i, m) in map.metas.iter().enumerate().take(64) {
        for k in 0..4 {
            t[k * 64 + i] = map.glyph0.wrapping_add(m.tiles[k] as u8);
            t[256 + k * 64 + i] = m.attrs[k];
        }
        let anim = m.tiles.iter().any(|tile| animated.contains(tile) || tile_flags.get(*tile as usize).is_some_and(|f| f & ANIM != 0));
        t[512 + i] = anim as u8;
    }
    t
}

/// The flags of every glyph (256 bytes: the tiles' at glyph0..).
pub fn glyph_flags(map: &MapItem, tile_flags: &[u8]) -> Vec<u8> {
    let mut t = vec![0u8; 256];
    for (i, f) in tile_flags.iter().enumerate() {
        let g = map.glyph0 as usize + i;
        if g < 256 {
            t[g] = *f;
        }
    }
    for a in &map.anims {
        let g = map.glyph0 as usize + a.tile as usize;
        if g < 256 {
            t[g] |= ANIM;
        }
    }
    t
}

/// The flag bits of the tiles item's tiles.
pub fn tile_flags(doc: &Document, map: &MapItem) -> Result<Vec<u8>, String> {
    Ok(map.tiles_item(doc)?.tiles.iter().map(|t| super::flag_bits(&t.flags)).collect())
}

/// A tile's 8 glyph lines (the top left 8 x 8 of it).
pub fn tile_lines(s: &zx_gfx::Sprite) -> [u8; 8] {
    let mut l = [0u8; 8];
    for (y, line) in l.iter_mut().enumerate() {
        if y < s.height {
            for x in 0..8.min(s.width) {
                if s.pixel(x, y) {
                    *line |= 0x80 >> x;
                }
            }
        }
    }
    l
}

/// The meta-tile number of each cell of room `r`.
pub fn room_metas(map: &MapItem, r: usize) -> Vec<u8> {
    map.rooms[r].cells.iter().map(|c| map.meta_index(*c).unwrap_or(0) as u8).collect()
}

/// Every room's item bits: the items of the 48K's rooms first (so a 48K
/// game's bits are 0..items48), then the others, in room order.
pub fn item_bits(map: &MapItem) -> (Vec<Vec<Option<u8>>>, usize, usize) {
    let mut bits: Vec<Vec<Option<u8>>> = map.rooms.iter().map(|r| vec![None; r.ents.len()]).collect();
    let mut n = 0usize;
    let is_item = |k: &str| map.etype(k).is_some_and(|t| t.class == EntClass::Item);
    for pass48 in [true, false] {
        for (ri, r) in map.rooms.iter().enumerate() {
            if r.on48 != pass48 {
                continue;
            }
            for (ei, e) in r.ents.iter().enumerate() {
                if is_item(&e.kind) {
                    bits[ri][ei] = Some(n.min(255) as u8);
                    n += 1;
                }
            }
        }
    }
    let n48 = map.rooms.iter().filter(|r| r.on48).flat_map(|r| &r.ents).filter(|e| is_item(&e.kind)).count();
    (bits, n, n48)
}

/// Room `r` unpacked (map.asm's format).
pub fn room_raw(map: &MapItem, r: usize, bits: &[Option<u8>]) -> Vec<u8> {
    let room = &map.rooms[r];
    let mut v = Vec::new();
    for on48 in [false, true] {
        for d in 0..4 {
            v.push(map.exit_target(r, d, on48).map(|t| t as u8).unwrap_or(0xFF));
        }
    }
    v.push(room.border);
    v.push(room.tag);
    let ents: Vec<(usize, &super::Entity)> = room.ents.iter().enumerate().filter(|(_, e)| map.etype(&e.kind).is_some()).collect();
    v.push(ents.len() as u8);
    for (i, e) in ents {
        let t = map.etype(&e.kind).expect("declared");
        let (ty, param) = match (t.class, bits.get(i).copied().flatten()) {
            (EntClass::Item, Some(b)) => (t.id | 0x80, b),
            _ => (t.id & 0x7F, e.param),
        };
        v.extend([ty, e.x, e.y, param]);
    }
    v.extend(room_metas(map, r));
    v
}

/// Export `map` (in `doc`) with labels `prefix` + its name; rooms not on
/// the 48K go in `banks` (none: everything in main RAM).
pub fn export(doc: &Document, map: &MapItem, prefix: &str, bank_list: &[u8]) -> Result<MapExport, String> {
    if let Some(st) = map.kind.later() {
        return Err(format!("map {}: {} maps are built in {st}", map.name, map.kind.word()));
    }
    if map.kind == super::MapKind::Scroll {
        // K6: the layers (super::scroll), all in main RAM.
        let e = super::scroll::export(doc, map, prefix)?;
        return Ok(MapExport { asm: e.asm, banks: Vec::new(), rooms: Vec::new(), main_bytes: e.main_bytes, items: (0, 0), item_bits: Vec::new() });
    }
    let problems = map.check(Some(doc));
    if let Some(p) = problems.first() {
        return Err(format!("map {}: {p}", map.name));
    }
    if map.size.0 != 16 {
        return Err(format!("map {}: flick rooms are 16 meta-tiles wide (map.asm's MAP_W)", map.name));
    }
    let tiles = map.tiles_item(doc)?;
    let tflags = tile_flags(doc, map)?;
    let (bits, items, items48) = item_bits(map);
    let label = format!("{prefix}{}", map.name);
    let res_prefix = format!("{label}_r_");
    let mut res = Vec::new();
    let mut raws = Vec::new();
    for (i, r) in map.rooms.iter().enumerate() {
        let raw = room_raw(map, i, &bits[i]);
        let place = if r.on48 || bank_list.is_empty() { Place::Main } else { Place::AnyBank };
        res.push(Resource::new(&r.name, &raw, true, place));
        raws.push(raw);
    }
    let lay = banks::layout(&res, bank_list, &res_prefix)?;
    let rooms: Vec<RoomData> = lay
        .entries
        .iter()
        .zip(&raws)
        .zip(&map.rooms)
        .map(|((e, raw), r)| RoomData { name: r.name.clone(), raw: raw.clone(), stored: e.stored, packed: e.packed, bank: e.bank })
        .collect();

    let mut a = String::new();
    let _ = writeln!(a, "; Map {} ({} rooms, {} on the 48K): made by Ferrite's map studio from", map.name, map.rooms.len(), map.rooms.iter().filter(|r| r.on48).count());
    let _ = writeln!(a, "; the asset file. Edit that, not this. Format: games/kit/map.asm.");
    let start = map.room_index(&map.start.0).unwrap_or(0);
    let blank = blank_glyph(map, tiles);
    let _ = writeln!(a, "{label}:");
    let _ = writeln!(a, "        dw {label}_meta, {label}_flags");
    let _ = writeln!(a, "        db 0, {}                ; res0, rooms", map.rooms.len());
    let anims = if map.anims.is_empty() { "0".to_string() } else { format!("{label}_anims") };
    let _ = writeln!(a, "        dw {anims}");
    let _ = writeln!(a, "        db {}, {}, {}, {}      ; start room, x, y; blank glyph", start, map.start.1, map.start.2, blank);
    let _ = writeln!(a, "        db {}, {}, {}        ; rooms48, items, items48", map.rooms.iter().filter(|r| r.on48).count(), items.min(255), items48.min(255));
    let _ = writeln!(a, "        db {}", tiles.tiles.len());
    let _ = writeln!(a, "        dw {label}_tiles");
    let _ = writeln!(a, "        db {}, {VERSION}", map.glyph0);
    // The rooms' titles (not map.asm's: for the game's HUD), a word
    // table of zero-terminated strings.
    let _ = writeln!(a, "{label}_names:");
    let names: Vec<String> = (0..map.rooms.len()).map(|i| format!("{label}_n{i}")).collect();
    for row in names.chunks(8) {
        let _ = writeln!(a, "        dw {}", row.join(", "));
    }
    let mut name_bytes = 2 * map.rooms.len();
    for (i, r) in map.rooms.iter().enumerate() {
        let title = if r.title.is_empty() { &r.name } else { &r.title };
        let mut b: Vec<u8> = title.bytes().filter(|c| (32..127).contains(c)).take(32).collect();
        b.push(0);
        name_bytes += b.len();
        let _ = writeln!(a, "{label}_n{i}:");
        db_lines(&mut a, &b);
    }
    let _ = writeln!(a, "{label}_phys:                    ; pf_params");
    db_lines(&mut a, &map.physics.params());
    let _ = writeln!(a, "{label}_tiles:");
    for t in &tiles.tiles {
        db_lines(&mut a, &tile_lines(&t.sprite));
    }
    if !map.anims.is_empty() {
        let _ = writeln!(a, "{label}_anims:");
        let _ = writeln!(a, "        db {}", map.anims.len());
        for (i, an) in map.anims.iter().enumerate() {
            let _ = writeln!(a, "        db {}, {}, {}, 0", map.glyph0 as usize + an.tile as usize, an.period, an.frames.len());
            let _ = writeln!(a, "        dw {label}_af{i}");
        }
        for (i, an) in map.anims.iter().enumerate() {
            let _ = writeln!(a, "{label}_af{i}:");
            for f in &an.frames {
                db_lines(&mut a, &tile_lines(&tiles.tiles[*f as usize].sprite));
            }
        }
    }
    let _ = writeln!(a, "        align 256");
    let _ = writeln!(a, "{label}_meta:                    ; TL TR BL BR glyphs, their attributes, meta flags");
    db_lines(&mut a, &meta_table(map, &tflags));
    let _ = writeln!(a, "        align 256");
    let _ = writeln!(a, "{label}_flags:                   ; each glyph's tile flags");
    db_lines(&mut a, &glyph_flags(map, &tflags));
    let _ = writeln!(a, "; rooms (resources: bk_table {})", banks::TABLE_LABEL);
    a += &lay.asm;
    let main_rooms: usize = rooms.iter().filter(|r| r.bank.is_none()).map(|r| r.stored).sum();
    let main_bytes = 20 + 12 + tiles.tiles.len() * 8 + anim_bytes(map) + 576 + 256 + 6 * rooms.len() + main_rooms + name_bytes;
    Ok(MapExport { asm: a, banks: lay.banks.clone(), rooms, main_bytes, items: (items, items48), item_bits: bits })
}

/// Extra files a save writes beside the assembler: (path, bytes).
pub type ExtraFiles = Vec<(String, Vec<u8>)>;

/// What saving a document writes for the build: the assembler of every
/// item (`crate::export::to_asm`, the tiles a map uses left to the map's
/// own copy) with each map's export after it, and each map's bank images
/// as `<export path without .asm>-bank<N>.bin` (zx-pack bank blocks).
/// A document without maps gives exactly `to_asm`'s text and no files.
pub fn doc_asm(doc: &Document, prefix: &str, export_path: &str) -> Result<(String, ExtraFiles), String> {
    let maps: Vec<MapItem> = doc.items.iter().filter_map(MapItem::from_item).collect::<Result<_, _>>()?;
    if maps.is_empty() {
        return Ok((crate::export::to_asm(doc, prefix).0, Vec::new()));
    }
    let mut rest = doc.clone();
    rest.items.retain(|it| !(matches!(it, crate::model::Item::Tiles(_)) && maps.iter().any(|m| m.tiles == it.name())));
    let (mut asm, _) = crate::export::to_asm(&rest, prefix);
    let stem = export_path.strip_suffix(".asm").unwrap_or(export_path);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut used: Vec<u8> = Vec::new();
    for m in &maps {
        if let Some(b) = m.banks.iter().find(|b| used.contains(b)) {
            return Err(format!("map {}: bank {b} is another map's", m.name));
        }
        used.extend(&m.banks);
        let e = export(doc, m, prefix, &m.banks)?;
        asm += &e.asm;
        for (b, data) in e.banks {
            files.push((format!("{stem}-bank{b}.bin"), data));
        }
    }
    Ok((asm, files))
}

fn anim_bytes(map: &MapItem) -> usize {
    if map.anims.is_empty() { 0 } else { 1 + map.anims.iter().map(|a| 6 + 8 * a.frames.len()).sum::<usize>() }
}

/// The first tile with no pixels, as a glyph (0: none).
fn blank_glyph(map: &MapItem, tiles: &crate::model::TilesItem) -> u8 {
    tiles
        .tiles
        .iter()
        .position(|t| tile_lines(&t.sprite) == [0; 8])
        .filter(|&i| !map.anims.iter().any(|a| a.tile as usize == i))
        .map(|i| map.glyph0.wrapping_add(i as u8))
        .unwrap_or(0)
}

fn db_lines(a: &mut String, bytes: &[u8]) {
    for row in bytes.chunks(16) {
        let v: Vec<String> = row.iter().map(|b| format!("${b:02X}")).collect();
        let _ = writeln!(a, "        db {}", v.join(","));
    }
}

/// The 32 x 24 cells of glyphs and attributes room `r` gives (rows above
/// the map: glyph 0, attribute 0), as room_load leaves TILEMAP / ATTRBG.
pub fn room_cells(map: &MapItem, r: usize) -> (Vec<u8>, Vec<u8>) {
    let mut g = vec![0u8; 768];
    let mut at = vec![0u8; 768];
    let top = map.top_row();
    let (w, h) = map.size;
    for my in 0..h {
        for mx in 0..w {
            let m = map.meta(map.rooms[r].cells[my * w + mx]).unwrap_or(&map.metas[0]);
            for k in 0..4 {
                let (cx, cy) = (mx * 2 + (k & 1), top + my * 2 + k / 2);
                if cx < 32 && cy < 24 {
                    g[cy * 32 + cx] = map.glyph0.wrapping_add(m.tiles[k] as u8);
                    at[cy * 32 + cx] = m.attrs[k];
                }
            }
        }
    }
    (g, at)
}

/// Room `r`'s tile flags as map_at sees them (for the physics).
pub fn room_world(map: &MapItem, r: usize, tile_flags: &[u8]) -> super::phys::Cells {
    let (g, _) = room_cells(map, r);
    let gf = glyph_flags(map, tile_flags);
    let top = map.top_row();
    let flags = g.iter().enumerate().map(|(i, &c)| if i / 32 < top { 0 } else { gf[c as usize] }).collect();
    super::phys::Cells { flags, top_row: top }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Item, Tile, TilesItem};

    pub(crate) fn doc_with(map: &MapItem) -> Document {
        let mut doc = Document::default();
        let mut tiles = Vec::new();
        for i in 0..4 {
            let mut s = zx_gfx::Sprite::new(8, 8);
            if i > 0 {
                for y in 0..8 {
                    s.set_pixel((y + i) % 8, y, true);
                }
            }
            let flags = if i == 1 { vec!["solid".to_string()] } else { Vec::new() };
            tiles.push(Tile { sprite: s, flags });
        }
        doc.items.push(Item::Tiles(TilesItem { name: "tiles".into(), w: 8, h: 8, tiles }));
        doc.items.push(map.to_item());
        doc
    }

    fn wide() -> MapItem {
        let mut m = MapItem::new("world", "tiles");
        m.metas.push(super::super::Meta { key: '#', tiles: [1, 1, 1, 1], attrs: [68; 4] });
        m.types.push(super::super::EntType { name: "gem".into(), class: EntClass::Item, id: 3 });
        m.rooms[0].on48 = true;
        m.rooms[0].cells[16 * 10..].iter_mut().for_each(|c| *c = '#');
        m.rooms[0].ents.push(super::super::Entity { kind: "gem".into(), x: 40, y: 120, param: 0 });
        let mut r1 = m.rooms[0].clone();
        r1.name = "r1".into();
        r1.at = (1, 0);
        r1.on48 = false;
        m.rooms.push(r1);
        m
    }

    #[test]
    fn rooms_in_main_ram_and_banks() {
        let m = wide();
        let doc = doc_with(&m);
        let e = export(&doc, &m, "map_", &[1, 3]).unwrap();
        assert_eq!(e.rooms[0].bank, None);
        assert_eq!(e.rooms[1].bank, Some(1));
        assert!(e.rooms.iter().all(|r| r.packed && r.stored < r.raw.len()));
        assert_eq!(e.items, (2, 1));
        // Exits: right from r0 to r1 on the 128K, closed on the 48K.
        assert_eq!(&e.rooms[0].raw[..8], &[0xFF, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        // The item: type | MAP_ITEM, its bit.
        assert_eq!(&e.rooms[0].raw[10..15], &[1, 3 | 0x80, 40, 120, 0]);
        assert_eq!(e.rooms[1].raw[14], 1, "r1's gem has bit 1");
        assert!(e.asm.contains("map_world:") && e.asm.contains("BK_RES:"));
        // It assembles.
        let src = format!(" org $8000\n{}", e.asm);
        z80_asm::assemble(&src).unwrap_or_else(|er| panic!("{er:?}\n{src}"));
    }

    #[test]
    fn later_kinds_say_so() {
        let mut m = wide();
        m.kind = super::super::MapKind::TopDown;
        let doc = doc_with(&m);
        assert!(export(&doc, &m, "map_", &[]).unwrap_err().contains("K12"));
    }
}
