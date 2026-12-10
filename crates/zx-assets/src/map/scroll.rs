//! Scroll maps (K6: U5.4's extension point [`MapKind::Scroll`]): one
//! wide world, the map's rooms side by side (room `at x 0` is the world's
//! columns `x * size.0` meta-tiles on), shown as parallax strip layers by
//! the Kit's scroll module (games/kit/scroll.asm, docs/kit/SCROLLING.md).
//!
//! The grammar adds to a map's:
//!
//! ```text
//! map orbit scroll
//! ~ size 16 3                 # a room: a column strip of 16 x 3 meta-tiles
//! ~ wrap                      # the world wraps: the last room joins the first
//! ~ layer hills rows 0 2 top 144 shift 2
//! ~ layer city rows 2 2 top 160 shift 1 narrow
//! ~ layer ground rows 4 1 top 176 shift 0 char
//! ```
//!
//! A layer shows the world's tile rows `rows FIRST COUNT` (8 lines each)
//! from screen line `top`, at x = the camera's x >> `shift` (16: still),
//! in 2-pixel steps (`char`: 8), its ring lines 64 bytes (`narrow`: 32,
//! half the memory, about 10 % slower), on byte columns `cols FIRST
//! COUNT` (all 32), `chase` on the 48K for a layer high on the screen.
//! Its map is `width` tile columns (default: the world's >> shift, so a
//! layer at a quarter of the speed is a quarter of the world wide and
//! comes round with it); 32 or fewer is a pattern (the ring filled once,
//! no cost as it moves), more a map composed as the camera reaches it.
//!
//! The export ([`export`]) is the layers' `scl_def` records, their maps,
//! the glyph planes, each layer's attribute, the entities with world
//! positions; the game places the rings and paints the attributes: the
//! pattern layers' at `<label>_RING` (filled once, by scl_layer: on the
//! 128K in the mirror region if before kit_mirror), the map layers' at
//! `<label>_MRING` (written as the camera moves: below $C000 on the
//! 128K), both 32-aligned. [`draw_cost`] is
//! the cost bar's figure: scl_draw's `;@ cost` line for the layers.

use std::fmt::Write as _;

use super::export::tile_lines;
use super::{MapItem, MapKind};
use crate::cost::{DrawCost, KitCosts};
use crate::model::Document;

/// A scroll map's own settings (nothing for other kinds).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Scroll {
    /// The world wraps round (the last room joins the first).
    pub wrap: bool,
    pub layers: Vec<Layer>,
    /// The layers draw from the Kit's glyph planes (GLYPHS: the game puts
    /// the tiles there at glyph0), not planes of the export's own.
    pub kit_glyphs: bool,
}

/// One strip layer (scroll.asm's scl_def).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    pub name: String,
    /// The world's first tile row it shows, and how many.
    pub row: usize,
    pub rows: usize,
    /// Its top line on the screen.
    pub top: u8,
    /// It moves at the camera's x >> shift (16 or more: still).
    pub shift: u8,
    /// 8-pixel steps (else 2: four phases).
    pub coarse: bool,
    /// 32-byte ring lines (else 64).
    pub narrow: bool,
    /// Byte columns on the screen: from `col`, `cols` of them.
    pub col: u8,
    pub cols: u8,
    /// Tile columns of its map (None: the world's >> shift).
    pub width: Option<usize>,
    /// 48K: copy behind the beam.
    pub chase: bool,
}

/// scroll.asm's flags.
pub const SCL_FINE: u8 = 1;
pub const SCL_WIDE: u8 = 2;
pub const SCL_MAP: u8 = 4;
pub const SCL_CHASE: u8 = 16;
/// scroll.asm's SCL_MAX default (more layers: raise it in the project).
pub const SCL_MAX: usize = 4;

impl Layer {
    pub fn new(name: &str, row: usize, rows: usize, top: u8, shift: u8) -> Layer {
        Layer { name: name.to_string(), row, rows, top, shift, coarse: false, narrow: false, col: 0, cols: 32, width: None, chase: false }
    }

    /// Screen lines.
    pub fn lines(&self) -> usize {
        self.rows * 8
    }

    /// Steps: 2 pixels, or 8.
    pub fn step(&self) -> usize {
        if self.coarse { 8 } else { 2 }
    }

    /// Ring bytes (scroll.asm: phases x lines x stride).
    pub fn ring_bytes(&self) -> usize {
        let phases = if self.coarse { 1 } else { 4 };
        let stride = if self.narrow { 32 } else { 64 };
        phases * self.lines() * stride
    }

    /// The stub line's words after `layer`.
    pub fn words(&self) -> String {
        let mut s = format!("{} rows {} {} top {} shift {}", self.name, self.row, self.rows, self.top, self.shift);
        if self.coarse {
            s += " char";
        }
        if self.narrow {
            s += " narrow";
        }
        if (self.col, self.cols) != (0, 32) {
            s += &format!(" cols {} {}", self.col, self.cols);
        }
        if let Some(w) = self.width {
            s += &format!(" width {w}");
        }
        if self.chase {
            s += " chase";
        }
        s
    }

    /// From the words after `layer`.
    pub fn parse(words: &str) -> Result<Layer, String> {
        let mut w = words.split_whitespace();
        let name = w.next().ok_or("layer: a name")?.to_string();
        let mut l = Layer::new(&name, 0, 1, 0, 0);
        let num = |v: Option<&str>, what: &str| -> Result<usize, String> { v.and_then(|x| x.parse::<usize>().ok()).ok_or(format!("layer {name}: {what} (a number)")) };
        while let Some(k) = w.next() {
            match k {
                "rows" => {
                    l.row = num(w.next(), "rows FIRST COUNT")?;
                    l.rows = num(w.next(), "rows FIRST COUNT")?;
                }
                "top" => l.top = num(w.next(), "top")?.min(191) as u8,
                "shift" => l.shift = num(w.next(), "shift")?.min(16) as u8,
                "char" => l.coarse = true,
                "narrow" => l.narrow = true,
                "chase" => l.chase = true,
                "cols" => {
                    l.col = num(w.next(), "cols FIRST COUNT")?.min(31) as u8;
                    l.cols = num(w.next(), "cols FIRST COUNT")?.clamp(1, 32) as u8;
                }
                "width" => l.width = Some(num(w.next(), "width")?),
                _ => return Err(format!("layer {name}: unknown word '{k}'")),
            }
        }
        Ok(l)
    }

    /// scl_def's flags.
    pub fn flags(&self, map_layer: bool) -> u8 {
        let mut f = 0;
        if !self.coarse {
            f |= SCL_FINE;
        }
        if !self.narrow {
            f |= SCL_WIDE;
        }
        if map_layer {
            f |= SCL_MAP;
        }
        if self.chase {
            f |= SCL_CHASE;
        }
        f
    }
}

impl Scroll {
    /// A stub line this module reads (`wrap`, `layer ...`); false: not one.
    pub fn read_line(&mut self, word: &str, rest: &str) -> Result<bool, String> {
        match word {
            "wrap" => self.wrap = true,
            "glyphs" if rest == "kit" => self.kit_glyphs = true,
            "layer" => {
                let l = Layer::parse(rest)?;
                if self.layers.iter().any(|o| o.name == l.name) {
                    return Err(format!("layer {} twice", l.name));
                }
                self.layers.push(l);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Its stub lines.
    pub fn lines(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.wrap {
            v.push("wrap".to_string());
        }
        if self.kit_glyphs {
            v.push("glyphs kit".to_string());
        }
        for l in &self.layers {
            v.push(format!("layer {}", l.words()));
        }
        v
    }

    /// All the rings' bytes.
    pub fn ring_bytes(&self) -> usize {
        self.layers.iter().map(|l| l.ring_bytes()).sum()
    }
}

impl MapItem {
    /// A scroll map's rooms, left to right (by `at`'s x).
    pub fn world_rooms(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.rooms.len()).collect();
        v.sort_by_key(|&i| (self.rooms[i].at.0, self.rooms[i].at.1));
        v
    }

    /// The world's width in tile columns (8 pixels each).
    pub fn world_cols(&self) -> usize {
        self.rooms.len() * self.size.0 * 2
    }

    /// The world's tile rows.
    pub fn world_rows(&self) -> usize {
        self.size.1 * 2
    }

    /// The tile (its index in the tiles item) and attribute at world tile
    /// column cx, row cy.
    pub fn world_tile(&self, cx: usize, cy: usize) -> (u16, u8) {
        let order = self.world_rooms();
        let (w, h) = self.size;
        let (mx, my) = (cx / 2, cy / 2);
        let Some(&r) = order.get(mx / w) else { return (0, 0) };
        if my >= h {
            return (0, 0);
        }
        let m = self.meta(self.rooms[r].cells[my * w + mx % w]).or(self.metas.first());
        let k = (cy & 1) * 2 + (cx & 1);
        m.map_or((0, 0), |m| (m.tiles[k], m.attrs[k]))
    }

    /// A layer's map width in tile columns (the world's >> shift unless
    /// given; a still layer: 32).
    pub fn layer_width(&self, l: &Layer) -> usize {
        match l.width {
            Some(w) => w,
            None if l.shift >= 16 => 32,
            None => (self.world_cols() >> l.shift).max(1),
        }
    }

    /// A layer is composed as it moves (wider than the ring's 32
    /// columns); else a pattern filled once.
    pub fn layer_is_map(&self, l: &Layer) -> bool {
        self.layer_width(l) > 32
    }

    /// The layer's map as scl_def's `map`: rows of glyph codes, `width`
    /// a row (a pattern narrower than 32 repeated to 32).
    pub fn layer_map(&self, l: &Layer) -> Vec<u8> {
        let w = self.layer_width(l);
        let out_w = w.max(32);
        let mut v = Vec::with_capacity(out_w * l.rows);
        for y in 0..l.rows {
            for x in 0..out_w {
                let (t, _) = self.world_tile(x % w, l.row + y);
                v.push(self.glyph0.wrapping_add(t as u8));
            }
        }
        v
    }

    /// The attribute most of a layer's cells have.
    pub fn layer_attr(&self, l: &Layer) -> u8 {
        let mut n = [0usize; 256];
        let w = self.layer_width(l).min(self.world_cols());
        for y in 0..l.rows {
            for x in 0..w {
                n[self.world_tile(x, l.row + y).1 as usize] += 1;
            }
        }
        (0..256).max_by_key(|&a| (n[a], 255 - a)).unwrap_or(7) as u8
    }

    /// A scroll map's problems (part of [`MapItem::check`]: the export
    /// refuses with any).
    pub fn scroll_check(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.kind != MapKind::Scroll {
            if !self.scroll.layers.is_empty() || self.scroll.wrap {
                out.push(format!("layers and wrap are for scroll maps; this is a {} map", self.kind.word()));
            }
            return out;
        }
        let order = self.world_rooms();
        for (x, &r) in order.iter().enumerate() {
            if self.rooms[r].at != (x as i32, 0) {
                out.push(format!("a scroll map's rooms sit in one row (at 0 0, 1 0, ...): room {} is at {} {}", self.rooms[r].name, self.rooms[r].at.0, self.rooms[r].at.1));
                break;
            }
        }
        if self.scroll.layers.is_empty() {
            out.push("no layers (layer NAME rows FIRST COUNT top LINE shift S)".into());
        }
        if self.scroll.layers.len() > 8 {
            out.push(format!("{} layers: scroll.asm has 8 at most (SCL_MAX)", self.scroll.layers.len()));
        }
        let cols = self.world_cols();
        for l in &self.scroll.layers {
            let n = &l.name;
            if l.rows == 0 || l.row + l.rows > self.world_rows() {
                out.push(format!("layer {n}: rows {}-{} are not in the map's {} tile rows", l.row, l.row + l.rows.max(1) - 1, self.world_rows()));
            }
            if l.top as usize + l.lines() > 192 {
                out.push(format!("layer {n}: lines {}-{} run off the screen (192)", l.top, l.top as usize + l.lines() - 1));
            }
            if l.col as usize + l.cols as usize > 32 {
                out.push(format!("layer {n}: columns {}-{} run off the screen (32)", l.col, l.col + l.cols - 1));
            }
            let w = self.layer_width(l);
            if w > cols {
                out.push(format!("layer {n}: {w} tile columns wide, the world has {cols}"));
            } else if w < 32 && 32 % w != 0 {
                out.push(format!("layer {n}: a pattern of {w} columns does not fill the ring's 32 evenly (1, 2, 4, 8, 16 or 32)"));
            }
            if self.scroll.wrap && l.shift < 16 && w > 0 {
                let travel = (cols * 8) >> l.shift;
                if (cols * 8) % (1usize << l.shift) != 0 || travel % (w * 8) != 0 {
                    out.push(format!(
                        "layer {n}: the world wraps at {} px, which moves it {} px: not a multiple of its {} px (width {w}), so it would jump at the wrap",
                        cols * 8,
                        travel,
                        w * 8
                    ));
                }
            }
            if w > 32 && !l.coarse && l.narrow && l.cols >= 32 {
                out.push(format!("layer {n}: a 2-pixel map layer 32 columns wide needs 64-byte ring lines (not narrow): its 32-column ring cannot hold the 33 columns it shows"));
            }
            if l.lines() > 255 {
                out.push(format!("layer {n}: {} lines (255 at most)", l.lines()));
            }
            for o in &self.scroll.layers {
                if o.name < l.name && (o.top as usize) < l.top as usize + l.lines() && (l.top as usize) < o.top as usize + o.lines() {
                    out.push(format!("layers {} and {n} overlap on the screen", o.name));
                }
            }
        }
        out
    }
}

/// The world's entities: (type, world x, y, param), left to right.
pub fn world_ents(map: &MapItem) -> Vec<(u8, u16, u8, u8)> {
    let mut v = Vec::new();
    for (x, &r) in map.world_rooms().iter().enumerate() {
        for e in &map.rooms[r].ents {
            if let Some(t) = map.etype(&e.kind) {
                v.push((t.id, (x * map.size.0 * 16 + e.x as usize) as u16, e.y, e.param));
            }
        }
    }
    v
}

/// A scroll map's export.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollExport {
    pub asm: String,
    /// Main RAM bytes the asm takes (with up to 255 of alignment).
    pub main_bytes: usize,
    /// Bytes `<label>_RING` must have.
    pub ring_bytes: usize,
}

fn db_lines(a: &mut String, bytes: &[u8]) {
    for row in bytes.chunks(16) {
        let v: Vec<String> = row.iter().map(|b| format!("${b:02X}")).collect();
        let _ = writeln!(a, "        db {}", v.join(","));
    }
}

/// Export scroll map `map` (in `doc`) with labels `prefix` + its name:
///
/// * `<label>`: the layers' scl_def records (16 bytes each, in order);
/// * `<label>_LAYERS`, `_W` / `_H` (the world in pixels), `_WRAP`,
///   `_RING_SIZE` / `_MRING_SIZE` (the pattern and the map layers'
///   rings), `_START_X` / `_START_Y` (the start in world pixels);
/// * `<label>_attrs`: each layer's attribute; `<label>_m<i>`: the maps;
/// * `<label>_ents`: a count, then 5 bytes an entity (type, x word, y,
///   param), world positions, left to right;
/// * `<label>_glyphs`: the tiles' glyph planes (page aligned; tile i at
///   code glyph0 + i); with `glyphs kit`, GLYPHS (the Kit's planes: the
///   game's build puts the tiles there, at glyph0).
///
/// The game defines `<label>_RING` and `<label>_MRING` (32-aligned; the
/// map layers' on the 128K below $C000).
pub fn export(doc: &Document, map: &MapItem, prefix: &str) -> Result<ScrollExport, String> {
    let tiles = map.tiles_item(doc)?;
    let problems = map.check(Some(doc));
    if let Some(p) = problems.first() {
        return Err(format!("map {}: {p}", map.name));
    }
    let label = format!("{prefix}{}", map.name);
    let s = &map.scroll;
    let mut a = String::new();
    let start_x = map.world_rooms().iter().position(|&r| map.rooms[r].name == map.start.0).unwrap_or(0) * map.size.0 * 16 + map.start.1 as usize;
    let _ = writeln!(
        a,
        "; Map {} (scroll: {} layers, {} px{}): made by Ferrite's map studio from",
        map.name,
        s.layers.len(),
        map.world_cols() * 8,
        if s.wrap { ", wraps" } else { "" }
    );
    let _ = writeln!(a, "; the asset file. Edit that, not this. Format: games/kit/scroll.asm (scl_def),");
    let (pat, maps): (Vec<&Layer>, Vec<&Layer>) = s.layers.iter().partition(|l| !map.layer_is_map(l));
    let pat_bytes: usize = pat.iter().map(|l| l.ring_bytes()).sum();
    let map_bytes: usize = maps.iter().map(|l| l.ring_bytes()).sum();
    let _ = writeln!(a, "; zx_assets::map::scroll. The game defines {label}_RING ({pat_bytes} bytes: the pattern layers' rings,");
    let _ = writeln!(a, "; filled once) and {label}_MRING ({map_bytes} bytes: the map layers', written as it moves), 32-aligned.");
    let _ = writeln!(a, "{label}_LAYERS equ {}", s.layers.len());
    let _ = writeln!(a, "{label}_W equ {}", map.world_cols() * 8);
    let _ = writeln!(a, "{label}_H equ {}", map.world_rows() * 8);
    let _ = writeln!(a, "{label}_WRAP equ {}", s.wrap as u8);
    let _ = writeln!(a, "{label}_RING_SIZE equ {pat_bytes}");
    let _ = writeln!(a, "{label}_MRING_SIZE equ {map_bytes}");
    let _ = writeln!(a, "{label}_START_X equ {start_x}");
    let _ = writeln!(a, "{label}_START_Y equ {}", map.start.2);
    let _ = writeln!(a, "{label}:                         ; scl_def: top, lines, col, cols, shift, flags; ring, map, width, glyphs; mask");
    let (mut ring, mut mring) = (0, 0);
    let mut bytes = 0;
    for (i, l) in s.layers.iter().enumerate() {
        let w = map.layer_width(l).max(32);
        let is_map = map.layer_is_map(l);
        let _ = writeln!(a, "        db {}, {}, {}, {}, {}, {}        ; {}", l.top, l.lines(), l.col, l.cols, l.shift, l.flags(is_map), l.name);
        let at = if is_map { format!("{label}_MRING+{mring}") } else { format!("{label}_RING+{ring}") };
        let _ = writeln!(a, "        dw {at}, {label}_m{i}, {w}, {label}_glyphs");
        let _ = writeln!(a, "        db 0, 0");
        if is_map {
            mring += l.ring_bytes();
        } else {
            ring += l.ring_bytes();
        }
        bytes += 16;
    }
    let _ = writeln!(a, "{label}_attrs:");
    let attrs: Vec<u8> = s.layers.iter().map(|l| map.layer_attr(l)).collect();
    db_lines(&mut a, &attrs);
    bytes += attrs.len();
    for (i, l) in s.layers.iter().enumerate() {
        let m = map.layer_map(l);
        let _ = writeln!(a, "{label}_m{i}:                    ; {}: {} rows of {}", l.name, l.rows, map.layer_width(l).max(32));
        db_lines(&mut a, &m);
        bytes += m.len();
    }
    let ents = world_ents(map);
    let _ = writeln!(a, "{label}_ents:                    ; count; type, x (word), y, param");
    let mut e = vec![ents.len().min(255) as u8];
    for (t, x, y, p) in ents.iter().take(255) {
        e.extend([*t, *x as u8, (*x >> 8) as u8, *y, *p]);
    }
    db_lines(&mut a, &e);
    bytes += e.len();
    if s.kit_glyphs {
        let _ = writeln!(a, "{label}_glyphs equ GLYPHS             ; the Kit's planes: the tiles at {}", map.glyph0);
        return Ok(ScrollExport { asm: a, main_bytes: bytes, ring_bytes: ring + mring });
    }
    let _ = writeln!(a, "        align 256");
    let _ = writeln!(a, "{label}_glyphs:                  ; 8 planes of 256: line l of glyph c at l * 256 + c");
    let mut planes = vec![0u8; 2048];
    for (i, t) in tiles.tiles.iter().enumerate() {
        let c = map.glyph0 as usize + i;
        if c < 256 {
            for (l, b) in tile_lines(&t.sprite).iter().enumerate() {
                planes[l * 256 + c] = *b;
            }
        }
    }
    db_lines(&mut a, &planes);
    bytes += 2048;
    Ok(ScrollExport { asm: a, main_bytes: bytes + 255, ring_bytes: ring + mring })
}

/// The picture a layer shows at camera x `cam` (as the Kit does: x >>
/// shift, in its steps): `lines` lines of `cols` bytes.
pub fn layer_picture(doc: &Document, map: &MapItem, l: &Layer, cam: u32) -> Result<Vec<Vec<u8>>, String> {
    let tiles = map.tiles_item(doc)?;
    let w = map.layer_width(l).max(1);
    let pos = if l.shift >= 16 { 0 } else { (cam >> l.shift) as usize };
    let pos = (pos % (w * 8)) & !(l.step() - 1);
    let glyph = |cx: usize, line: usize| -> u8 {
        let (t, _) = map.world_tile(cx % w, l.row + line / 8);
        tiles.tiles.get(t as usize).map_or(0, |t| tile_lines(&t.sprite)[line & 7])
    };
    Ok((0..l.lines())
        .map(|k| {
            (0..l.cols as usize)
                .map(|j| {
                    (0..8).fold(0u8, |acc, b| {
                        let x = pos + (l.col as usize + j) * 8 + b;
                        acc << 1 | (glyph(x / 8, k) >> (7 - (x & 7))) & 1
                    })
                })
                .collect()
        })
        .collect())
}

/// The cost bar's figure for a scroll map: one update with every layer
/// moved (scl_draw's `;@ cost`: its bytes and lines), per update.
pub fn draw_cost(map: &MapItem, kit: &KitCosts) -> Option<DrawCost> {
    if map.kind != MapKind::Scroll || map.scroll.layers.is_empty() {
        return None;
    }
    let bytes: u64 = map.scroll.layers.iter().map(|l| (l.lines() * l.cols as usize) as u64).sum();
    let lines: u64 = map.scroll.layers.iter().map(|l| l.lines() as u64).sum();
    let (c, file) = kit.get("scl_draw")?;
    let (lo, hi) = c.bounds(&|item: &str| if item == "line" { lines } else { bytes });
    Some(DrawCost {
        routine: "scl_draw".into(),
        lo: lo.round() as u32,
        hi: hi.round() as u32,
        source: format!("contract scl_draw ({file}): cost {c}; {} layers, {bytes} bytes, {lines} lines", map.scroll.layers.len()),
        per: "each update every layer moves",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Item, StubItem, Tile, TilesItem};
    use crate::model::Kind;

    pub(crate) fn orbit() -> (Document, MapItem) {
        let mut lines: Vec<String> = vec![
            "tiles tiles glyph 128".into(),
            "size 4 3".into(),
            "meta . 0 0 0 0 attr 7 7 7 7".into(),
            "meta # 1 2 3 1 attr 68 68 68 68".into(),
            "meta = 2 2 2 2 attr 5 5 5 5".into(),
            "type start spawn 0".into(),
            "type pod actor 4".into(),
            "start a 8 100".into(),
            "wrap".into(),
            "layer hills rows 0 2 top 144 shift 2".into(),
            "layer city rows 2 2 top 160 shift 1 narrow".into(),
            "layer ground rows 4 2 top 176 shift 0 char".into(),
        ];
        for (i, name) in ["a", "b", "c", "d", "e", "f", "g", "h"].iter().enumerate() {
            lines.push(format!("room {name} at {i} 0"));
            lines.push(if i % 2 == 0 { "|.#..|" } else { "|#...|" }.into());
            lines.push("|..#=|".into());
            lines.push("|====|".into());
            if i == 2 {
                lines.push("ent pod 40 120".into());
            }
        }
        let m = MapItem::from_stub(&StubItem { kind: Kind::Map, name: "orbit".into(), args: "scroll".into(), lines }).unwrap();
        let mut doc = Document::default();
        let mut tiles = Vec::new();
        for i in 0..4usize {
            let mut s = zx_gfx::Sprite::new(8, 8);
            for y in 0..8 {
                for x in 0..8 {
                    if (x * (i + 1) + y * 3) % 5 < i {
                        s.set_pixel(x, y, true);
                    }
                }
            }
            tiles.push(Tile { sprite: s, flags: Vec::new() });
        }
        doc.items.push(Item::Tiles(TilesItem { name: "tiles".into(), w: 8, h: 8, tiles }));
        doc.items.push(m.to_item());
        (doc, m)
    }

    #[test]
    fn layers_round_trip_and_check() {
        let (doc, m) = orbit();
        assert!(m.scroll.wrap);
        assert_eq!(m.scroll.layers.len(), 3);
        assert_eq!(m.scroll.layers[1], Layer { narrow: true, ..Layer::new("city", 2, 2, 160, 1) });
        assert_eq!(MapItem::from_stub(&m.to_stub()).unwrap(), m);
        assert!(m.check(Some(&doc)).is_empty(), "{:?}", m.check(Some(&doc)));
        assert!(m.scroll_check().is_empty(), "{:?}", m.scroll_check());
        // 8 rooms of 4 meta-tiles: 64 tile columns, 512 px.
        assert_eq!(m.world_cols(), 64);
        assert_eq!(m.layer_width(&m.scroll.layers[0]), 16);
        assert_eq!(m.layer_width(&m.scroll.layers[1]), 32);
        assert!(m.layer_is_map(&m.scroll.layers[2]) && !m.layer_is_map(&m.scroll.layers[1]));
        assert_eq!(m.scroll.ring_bytes(), 4 * 16 * 64 + 4 * 16 * 32 + 16 * 64);

        let mut bad = m.clone();
        bad.scroll.layers[0].width = Some(24);
        bad.scroll.layers[1].top = 150;
        bad.scroll.layers[2].row = 5;
        bad.rooms[3].at = (3, 1);
        let c = bad.scroll_check();
        for want in ["evenly", "overlap", "not in the map", "one row"] {
            assert!(c.iter().any(|p| p.contains(want)), "{want}: {c:?}");
        }
        let mut narrow = m.clone();
        narrow.scroll.layers[2].coarse = false;
        narrow.scroll.layers[2].narrow = true;
        assert!(narrow.scroll_check().iter().any(|p| p.contains("not narrow")));
        let mut odd = m.clone();
        odd.scroll.layers[2].width = Some(48);
        assert!(odd.scroll_check().iter().any(|p| p.contains("jump at the wrap")));
        odd.scroll.wrap = false;
        assert!(odd.scroll_check().is_empty());
        let mut flick = m.clone();
        flick.kind = MapKind::Flick;
        assert!(flick.scroll_check().iter().any(|p| p.contains("for scroll maps")));
    }

    #[test]
    fn the_world_and_its_layers() {
        let (_, m) = orbit();
        // Room c (third): row 0 "|.#..|": meta # at meta column 1.
        assert_eq!(m.world_tile(2 * 4 * 2 + 2, 0), (1, 68));
        assert_eq!(m.world_tile(2 * 4 * 2 + 3, 1), (1, 68));
        assert_eq!(m.world_tile(2 * 4 * 2 + 3, 0), (2, 68));
        // The hills: 16 columns repeated to 32.
        let hills = m.layer_map(&m.scroll.layers[0]);
        assert_eq!(hills.len(), 2 * 32);
        assert_eq!(&hills[..16], &hills[16..32]);
        assert_eq!(hills[2], 128 + 1);
        let ground = m.layer_map(&m.scroll.layers[2]);
        assert_eq!(ground.len(), 2 * 64);
        assert_eq!(m.layer_attr(&m.scroll.layers[2]), 5);
        assert_eq!(world_ents(&m), vec![(4, 2 * 64 + 40, 120, 0)]);
    }

    #[test]
    fn the_export_assembles() {
        let (doc, m) = orbit();
        let e = export(&doc, &m, "map_").unwrap();
        let src = format!(" org $8000\nmap_orbit_RING equ $C000\nmap_orbit_MRING equ $A000\n{}", e.asm);
        let out = z80_asm::assemble(&src).unwrap_or_else(|er| panic!("{er:?}\n{src}"));
        let sym = |n: &str| out.symbol(n).unwrap_or_else(|| panic!("{n}"));
        assert_eq!(sym("map_orbit_LAYERS"), 3);
        assert_eq!(sym("map_orbit_W"), 512);
        assert_eq!(sym("map_orbit_START_X"), 8);
        assert_eq!(sym("map_orbit_glyphs") & 0xFF, 0);
        assert_eq!((sym("map_orbit_RING_SIZE") + sym("map_orbit_MRING_SIZE")) as usize, e.ring_bytes);
        let at = |a: u16| out.bytes_at(a).unwrap_or(0);
        let d = sym("map_orbit");
        // hills: top 144, 16 lines, all 32 columns, shift 2, fine | wide (a pattern)
        assert_eq!((0..6).map(|i| at(d + i)).collect::<Vec<_>>(), vec![144, 16, 0, 32, 2, SCL_FINE | SCL_WIDE]);
        // ground: char steps, a map 64 wide, its ring the map layers' first
        let g = d + 32;
        assert_eq!(at(g + 5), SCL_WIDE | SCL_MAP);
        assert_eq!(at(g + 6) as usize | (at(g + 7) as usize) << 8, 0xA000);
        assert_eq!(at(g + 10), 64);
        let ents = sym("map_orbit_ents");
        assert_eq!((0..6).map(|i| at(ents + i)).collect::<Vec<_>>(), vec![1, 4, 168, 0, 120, 0]);
        let mut flick = m.clone();
        flick.kind = MapKind::TopDown;
        assert!(export(&doc, &flick, "map_").is_err());
    }

    #[test]
    fn the_kits_glyph_planes() {
        let (doc, mut m) = orbit();
        m.scroll.kit_glyphs = true;
        assert_eq!(MapItem::from_stub(&m.to_stub()).unwrap(), m);
        let e = export(&doc, &m, "map_").unwrap();
        let src = format!(" org $8000\nmap_orbit_RING equ $C000\nmap_orbit_MRING equ $A000\nGLYPHS equ $F800\n{}", e.asm);
        let out = z80_asm::assemble(&src).unwrap_or_else(|er| panic!("{er:?}\n{src}"));
        assert_eq!(out.symbol("map_orbit_glyphs"), Some(0xF800));
        assert!(e.main_bytes < 600, "{}", e.main_bytes);
    }

    #[test]
    fn pictures_and_the_cost() {
        let (doc, m) = orbit();
        let l = &m.scroll.layers[2];
        let a = layer_picture(&doc, &m, l, 0).unwrap();
        let b = layer_picture(&doc, &m, l, 7).unwrap();
        assert_eq!(a, b, "char steps: 8 pixels");
        let c = layer_picture(&doc, &m, l, 8).unwrap();
        assert_eq!(&a[0][1..], &c[0][..31]);
        // wraps: 512 px on
        assert_eq!(layer_picture(&doc, &m, l, 512 + 8).unwrap(), c);
        let hills = &m.scroll.layers[0];
        assert_eq!(layer_picture(&doc, &m, hills, 3).unwrap(), layer_picture(&doc, &m, hills, 0).unwrap(), "x >> 2");
        let d = draw_cost(&m, KitCosts::builtin()).unwrap();
        // 48 lines of 32 bytes
        assert!(d.lo >= 2000 + 16 * 1536 + 135 * 48 && d.hi <= 2600 + 16 * 1536 + 205 * 48, "{d:?}");
        assert!(d.source.contains("scl_draw"));
    }
}
