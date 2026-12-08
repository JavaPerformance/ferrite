//! The isometric room asset (stage U5.5): an item of kind [`Kind::Iso`]
//! in an asset document, kept as the item's `~` lines (the stub the
//! format already reads and writes verbatim, so unknown lines survive):
//!
//! ```text
//! iso cellar                           # the item
//! ~ cell 12 wall 36                    # units a cell, wall height
//! ~ art floor floor wall_x wall_x wall_y wall_y   # the room's images
//! ~ type s stone block 12 12 12        # key, image, class, w d h
//! ~ type c crate crate 12 12 12        #   (class: block, crate, thing)
//! ~ type w wick thing 8 8 14
//! ~ room hall attr 0x45 doors 4 2 "The Hall"   # door cells (x side, y side; - none)
//! ~ |s1..............|                 # 8 rows of 8 cells: key + height
//! ~ obj c 36 48 0                      # a crate or thing at x y z (units)
//! ```
//!
//! A room's rows are y = 0 (the back) first, each cell two characters:
//! the block type's key and how many are stacked (1-9; `..` empty). Blocks
//! become the room's picture (static, solid); crates and things are the
//! game's objects ([`export`] writes their records for iso_new).

use std::fmt::Write as _;

use zx_gfx::Sprite;

use super::{art, Bx, Frame, Obj, Scene, CELL};
use crate::model::{Document, Item, Kind, StubItem};

pub const NX: usize = 8;
pub const NY: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Part of the room's picture: static, solid.
    Block,
    /// Pushable.
    Crate,
    /// A game object (the hero, creatures, items).
    Thing,
}

impl Class {
    pub fn word(self) -> &'static str {
        match self {
            Class::Block => "block",
            Class::Crate => "crate",
            Class::Thing => "thing",
        }
    }
    pub fn from_word(w: &str) -> Option<Class> {
        [Class::Block, Class::Crate, Class::Thing].into_iter().find(|c| c.word() == w)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    pub key: char,
    pub image: String,
    pub class: Class,
    pub w: u8,
    pub d: u8,
    pub h: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub key: char,
    pub x: u8,
    pub y: u8,
    pub z: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub name: String,
    pub title: String,
    pub attr: u8,
    /// Door cells in the wall along x (y = 0) and along y (x = 0).
    pub door_x: Option<u8>,
    pub door_y: Option<u8>,
    /// [y][x]: (type key, stack height); height 0 = empty.
    pub cells: Vec<Vec<(char, u8)>>,
    pub objs: Vec<Placed>,
}

impl Room {
    pub fn new(name: &str) -> Room {
        Room { name: name.into(), title: name.to_uppercase(), attr: 0x07, door_x: None, door_y: None, cells: vec![vec![('.', 0); NX]; NY], objs: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct IsoItem {
    pub name: String,
    pub cell: u8,
    pub wall: u8,
    /// Images: floor, wall along x, wall along y (None: not drawn).
    pub floor: Option<String>,
    pub wall_x: Option<String>,
    pub wall_y: Option<String>,
    pub types: Vec<Type>,
    pub rooms: Vec<Room>,
    /// Lines this version does not know, kept.
    pub other: Vec<String>,
}

fn opt(w: &str) -> Option<String> {
    (w != "-").then(|| w.to_string())
}

fn num(w: &str) -> Result<u8, String> {
    let v = if let Some(h) = w.strip_prefix("0x") { u8::from_str_radix(h, 16) } else { w.parse() };
    v.map_err(|_| format!("'{w}' is not a number 0-255"))
}

impl IsoItem {
    pub fn new(name: &str) -> IsoItem {
        IsoItem { name: name.into(), cell: CELL, wall: 36, floor: None, wall_x: None, wall_y: None, types: Vec::new(), rooms: Vec::new(), other: Vec::new() }
    }

    pub fn from_stub(st: &StubItem) -> Result<IsoItem, String> {
        let mut it = IsoItem::new(&st.name);
        for (n, line) in st.lines.iter().enumerate() {
            let err = |e: String| format!("{}: line {}: {e}", st.name, n + 1);
            let w: Vec<&str> = line.split_whitespace().collect();
            match w.first().copied() {
                Some("cell") => {
                    it.cell = num(w.get(1).unwrap_or(&"12")).map_err(err)?;
                    if let Some(i) = w.iter().position(|x| *x == "wall") {
                        it.wall = num(w.get(i + 1).unwrap_or(&"36")).map_err(err)?;
                    }
                }
                Some("art") => {
                    for pair in w[1..].chunks(2) {
                        match pair {
                            ["floor", v] => it.floor = opt(v),
                            ["wall_x", v] => it.wall_x = opt(v),
                            ["wall_y", v] => it.wall_y = opt(v),
                            _ => {}
                        }
                    }
                }
                Some("type") if w.len() >= 7 => {
                    let key = w[1].chars().next().unwrap_or('?');
                    let class = Class::from_word(w[3]).ok_or_else(|| err(format!("unknown class '{}'", w[3])))?;
                    it.types.push(Type { key, image: w[2].into(), class, w: num(w[4]).map_err(err)?, d: num(w[5]).map_err(err)?, h: num(w[6]).map_err(err)? });
                }
                Some("room") if w.len() >= 2 => {
                    let mut r = Room::new(w[1]);
                    if let Some(q) = line.find('"') {
                        r.title = line[q + 1..].trim_end_matches('"').to_string();
                    }
                    let mut i = 2;
                    while i < w.len() && !w[i].starts_with('"') {
                        match w[i] {
                            "attr" => {
                                r.attr = num(w.get(i + 1).unwrap_or(&"7")).map_err(err)?;
                                i += 2;
                            }
                            "doors" => {
                                let d = |s: Option<&&str>| s.filter(|s| **s != "-").map(|s| num(s)).transpose();
                                r.door_x = d(w.get(i + 1)).map_err(err)?;
                                r.door_y = d(w.get(i + 2)).map_err(err)?;
                                i += 3;
                            }
                            _ => i += 1,
                        }
                    }
                    r.cells.clear();
                    it.rooms.push(r);
                }
                Some(row) if row.starts_with('|') && !it.rooms.is_empty() => {
                    let r = it.rooms.last_mut().unwrap();
                    let body: Vec<char> = row.trim_matches('|').chars().collect();
                    let cells: Vec<(char, u8)> = (0..NX)
                        .map(|x| {
                            let k = *body.get(2 * x).unwrap_or(&'.');
                            let h = body.get(2 * x + 1).and_then(|c| c.to_digit(10)).unwrap_or(0) as u8;
                            if k == '.' { ('.', 0) } else { (k, h.max(1)) }
                        })
                        .collect();
                    if r.cells.len() < NY {
                        r.cells.push(cells);
                    }
                }
                Some("obj") if w.len() >= 5 && !it.rooms.is_empty() => {
                    let p = Placed { key: w[1].chars().next().unwrap_or('?'), x: num(w[2]).map_err(err)?, y: num(w[3]).map_err(err)?, z: num(w[4]).map_err(err)? };
                    it.rooms.last_mut().unwrap().objs.push(p);
                }
                _ => it.other.push(line.clone()),
            }
        }
        for r in &mut it.rooms {
            while r.cells.len() < NY {
                r.cells.push(vec![('.', 0); NX]);
            }
        }
        Ok(it)
    }

    pub fn to_stub(&self) -> StubItem {
        let mut lines = vec![format!("cell {} wall {}", self.cell, self.wall)];
        let o = |s: &Option<String>| s.clone().unwrap_or_else(|| "-".into());
        lines.push(format!("art floor {} wall_x {} wall_y {}", o(&self.floor), o(&self.wall_x), o(&self.wall_y)));
        for t in &self.types {
            lines.push(format!("type {} {} {} {} {} {}", t.key, t.image, t.class.word(), t.w, t.d, t.h));
        }
        lines.extend(self.other.iter().cloned());
        for r in &self.rooms {
            let d = |v: Option<u8>| v.map(|v| v.to_string()).unwrap_or_else(|| "-".into());
            lines.push(format!("room {} attr 0x{:02X} doors {} {} \"{}\"", r.name, r.attr, d(r.door_x), d(r.door_y), r.title));
            for row in &r.cells {
                let s: String = row.iter().map(|&(k, h)| if h == 0 { "..".to_string() } else { format!("{k}{h}") }).collect();
                lines.push(format!("|{s}|"));
            }
            for p in &r.objs {
                lines.push(format!("obj {} {} {} {}", p.key, p.x, p.y, p.z));
            }
        }
        StubItem { kind: Kind::Iso, name: self.name.clone(), args: String::new(), lines }
    }

    pub fn from_doc(doc: &Document, name: &str) -> Option<Result<IsoItem, String>> {
        doc.items.iter().find_map(|i| match i {
            Item::Stub(s) if s.kind == Kind::Iso && s.name == name => Some(IsoItem::from_stub(s)),
            _ => None,
        })
    }

    pub fn first_in(doc: &Document) -> Option<Result<IsoItem, String>> {
        doc.items.iter().find_map(|i| match i {
            Item::Stub(s) if s.kind == Kind::Iso => Some(IsoItem::from_stub(s)),
            _ => None,
        })
    }

    pub fn ty(&self, key: char) -> Option<&Type> {
        self.types.iter().find(|t| t.key == key)
    }
}

/// An image of the document as a sprite with its mask (flattened).
fn sprite(doc: &Document, name: &str) -> Option<Sprite> {
    doc.items.iter().find_map(|i| match i {
        Item::Image(im) if im.name == name => Some(im.flattened()),
        _ => None,
    })
}

/// The frames an item uses, by image name, with the offsets its class
/// gives them; missing images are drawn from their boxes (art).
pub struct Frames {
    pub names: Vec<String>,
    pub frames: Vec<Frame>,
}

impl Frames {
    pub fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }
}

pub fn frames(doc: &Document, it: &IsoItem) -> Frames {
    let mut f = Frames { names: Vec::new(), frames: Vec::new() };
    let add = |f: &mut Frames, name: &str, make: &dyn Fn(Option<Sprite>) -> Frame| {
        if f.index(name).is_none() {
            f.names.push(name.to_string());
            f.frames.push(make(sprite(doc, name)));
        }
    };
    if let Some(n) = &it.floor {
        add(&mut f, n, &|s| s.map(|s| Frame::new(s, 0, 0, true)).unwrap_or_else(art::floor));
    }
    let wall = it.wall;
    if let Some(n) = &it.wall_x {
        add(&mut f, n, &|s| s.map(|s| Frame::new(s, 0, -(wall as i8), true)).unwrap_or_else(|| art::wall(wall, true)));
    }
    if let Some(n) = &it.wall_y {
        add(&mut f, n, &|s| s.map(|s| Frame::new(s, 0, -(wall as i8), true)).unwrap_or_else(|| art::wall(wall, false)));
    }
    for t in &it.types {
        let t2 = t.clone();
        add(&mut f, &t.image, &move |s| match (t2.class, s) {
            (Class::Thing, Some(s)) => art::figure(s, t2.w, t2.d, t2.h),
            (_, Some(s)) => Frame::new(s, 0, 0, t2.class == Class::Block && t2.w % 4 == 0 && t2.d % 4 == 0),
            (Class::Crate, None) => {
                // (pushed: it goes anywhere, not only on the grid)
                let mut f = art::block(t2.w, t2.d, t2.h, art::Style::Crate);
                f.grid = false;
                f
            }
            (_, None) => art::block(t2.w, t2.d, t2.h, art::Style::Stone),
        });
    }
    f
}

/// Room `r` of the item as the Kit will hold it after iso_room and the
/// game's iso_new calls: blocks in the top slots (the first block in the
/// highest), crates and things from slot 0.
pub fn scene(doc: &Document, it: &IsoItem, r: usize) -> Scene {
    let fr = frames(doc, it);
    let room = &it.rooms[r];
    let mut s = Scene {
        floor: it.floor.as_deref().and_then(|n| fr.index(n)),
        wall_x: it.wall_x.as_deref().and_then(|n| fr.index(n)),
        wall_y: it.wall_y.as_deref().and_then(|n| fr.index(n)),
        nx: NX as u8,
        ny: NY as u8,
        doors_x: room.door_x.map(|d| 1u8 << d).unwrap_or(0),
        doors_y: room.door_y.map(|d| 1u8 << d).unwrap_or(0),
        frames: Vec::new(),
        objs: vec![Obj { bx: Bx::default(), frame: None, fixed: false }; super::MAX],
    };
    let mut slot = 0;
    for p in &room.objs {
        if let Some(t) = it.ty(p.key)
            && slot < super::MAX
        {
            s.objs[slot] = Obj { bx: Bx::new(p.x, p.y, p.z, t.w, t.d, t.h), frame: fr.index(&t.image), fixed: false };
            slot += 1;
        }
    }
    let mut top = super::MAX;
    for b in blocks(it, r) {
        if top <= slot {
            break;
        }
        top -= 1;
        let t = it.ty(b.key).unwrap();
        s.objs[top] = Obj { bx: Bx::new(b.x, b.y, b.z, t.w, t.d, t.h), frame: fr.index(&t.image), fixed: true };
    }
    s.frames = fr.frames;
    s
}

/// The blocks of room `r` (cells' stacks), in the order exported.
pub fn blocks(it: &IsoItem, r: usize) -> Vec<Placed> {
    let mut v = Vec::new();
    let room = &it.rooms[r];
    for (y, row) in room.cells.iter().enumerate() {
        for (x, &(k, h)) in row.iter().enumerate() {
            if let Some(t) = it.ty(k).filter(|t| t.class == Class::Block) {
                for i in 0..h {
                    v.push(Placed { key: k, x: x as u8 * it.cell, y: y as u8 * it.cell, z: i * t.h });
                }
            }
        }
    }
    v
}

/// A problem the studio shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub room: String,
    pub text: String,
    pub error: bool,
}

/// Depth-sort and mask checks of every room: interpenetrating boxes
/// (no order), more than ISO_LMAX objects meeting one object's picture
/// (the Z80's list overflows), pictures off the play area, images
/// without masks, too many objects, wide frames.
pub fn checks(doc: &Document, it: &IsoItem) -> Vec<Check> {
    let mut out = Vec::new();
    let fr = frames(doc, it);
    for t in &it.types {
        if sprite(doc, &t.image).is_none() {
            out.push(Check { room: String::new(), text: format!("type {}: no image '{}' (drawn from its box)", t.key, t.image), error: false });
        } else if sprite(doc, &t.image).is_some_and(|s| s.mask.is_none()) {
            out.push(Check { room: String::new(), text: format!("image {}: no mask: it hides what is behind it as a solid rectangle", t.image), error: false });
        }
        if let Some(i) = fr.index(&t.image)
            && fr.frames[i].bytes() > 6
        {
            out.push(Check { room: String::new(), text: format!("image {}: {} bytes a line; iso.asm draws at most 6 (40 pixels)", t.image, fr.frames[i].bytes()), error: true });
        }
    }
    for (ri, r) in it.rooms.iter().enumerate() {
        let s = scene(doc, it, ri);
        let want = r.objs.len() + blocks(it, ri).len();
        if want > super::MAX {
            out.push(Check { room: r.name.clone(), text: format!("{want} objects: the Kit holds {} (ISO_MAX)", super::MAX), error: true });
        }
        for (a, b) in s.tangles() {
            out.push(Check { room: r.name.clone(), text: format!("objects in slots {a} and {b} interpenetrate: no depth order between them"), error: true });
        }
        for i in 0..s.objs.len() {
            let Some(f) = s.objs[i].frame else { continue };
            let fr = &s.frames[f];
            let (cx, cy) = s.objs[i].bx.corner();
            let (px, py) = (cx + fr.ox as i32, cy + fr.oy as i32);
            if px < 0 || px + fr.sprite.width as i32 > super::AREA_W as i32 {
                out.push(Check { room: r.name.clone(), text: format!("slot {i}: its picture leaves the play area at the side (x {px})"), error: true });
            }
            if py + (fr.sprite.height as i32) < 0 || py >= super::AREA_H as i32 {
                out.push(Check { room: r.name.clone(), text: format!("slot {i}: its picture is off the play area"), error: true });
            }
            let ri = s.rect(i);
            let meet = (0..s.objs.len()).filter(|&j| s.objs[j].frame.is_some() && s.rect(j).meets(&ri)).count();
            if !s.objs[i].fixed && meet > super::LMAX {
                out.push(Check { room: r.name.clone(), text: format!("slot {i}: {meet} pictures meet it; the Z80 sorts {} at most", super::LMAX), error: true });
            }
        }
        for p in &r.objs {
            if it.ty(p.key).is_none() {
                out.push(Check { room: r.name.clone(), text: format!("obj {}: no such type", p.key), error: true });
            }
        }
    }
    out
}

/// The draw costs of room `r`: iso_room's, and an update with every
/// crate and thing moving 4 units along x.
pub fn costs(doc: &Document, it: &IsoItem, r: usize) -> (u32, u32) {
    let s = scene(doc, it, r);
    (super::room_cost(&s), super::update_cost(&s, 4, 2))
}

/// The item's data for iso.asm, labels prefixed `prefix`:
/// `<p>_f_<image>` frames, `<p>_types` (block types), `<p>_room_<name>`
/// rooms (iso_room's record), `<p>_rooms` (a table of them),
/// `<p>_objs_<name>` (count, then key index, x, y, z), `<p>_kinds` (an
/// iso_new record per type, kind = its index), `<p>_titles`.
pub fn export(doc: &Document, it: &IsoItem, prefix: &str) -> String {
    let fr = frames(doc, it);
    let mut s = format!("; Generated by zx_assets::iso::room::export from the iso item '{}'.\n", it.name);
    let lab = |n: &str| format!("{prefix}_f_{n}");
    for (n, f) in fr.names.iter().zip(&fr.frames) {
        s += &f.to_asm(&lab(n));
    }
    let blocks_t: Vec<&Type> = it.types.iter().filter(|t| t.class == Class::Block).collect();
    let _ = writeln!(s, "{prefix}_types:");
    for t in &blocks_t {
        let _ = writeln!(s, "        db {},{},{}\n        dw {}", t.w, t.d, t.h, lab(&t.image));
    }
    let _ = writeln!(s, "{prefix}_kinds:");
    for (i, t) in it.types.iter().enumerate() {
        let flags = match t.class {
            Class::Block => "ISO_SHOWN+ISO_SOLID",
            Class::Crate => "ISO_SHOWN+ISO_SOLID+ISO_PUSH",
            Class::Thing => "ISO_SHOWN",
        };
        let _ = writeln!(s, "        db {flags},0,0,0,{},{},{},{i}\n        dw {}  ; {} {}", t.w, t.d, t.h, lab(&t.image), t.key, t.class.word());
    }
    let ptr = |n: &Option<String>| n.as_deref().map(lab).unwrap_or_else(|| "0".into());
    for (ri, r) in it.rooms.iter().enumerate() {
        let b = blocks(it, ri);
        let _ = writeln!(s, "{prefix}_room_{}:  ; {}", r.name, r.title);
        let _ = writeln!(
            s,
            "        db ${:02X},{NX},{NY}\n        dw {},{},{}\n        db {},{}\n        dw {prefix}_types\n        db {}",
            r.attr,
            ptr(&it.floor),
            ptr(&it.wall_x),
            ptr(&it.wall_y),
            r.door_x.map(|d| 1u16 << d).unwrap_or(0),
            r.door_y.map(|d| 1u16 << d).unwrap_or(0),
            b.len()
        );
        for p in &b {
            let ti = blocks_t.iter().position(|t| t.key == p.key).unwrap();
            let _ = writeln!(s, "        db {},{},{},{ti}", p.x, p.y, p.z);
        }
        let _ = writeln!(s, "{prefix}_objs_{}:\n        db {}", r.name, r.objs.len());
        for p in &r.objs {
            let ki = it.types.iter().position(|t| t.key == p.key).unwrap_or(0);
            let _ = writeln!(s, "        db {ki},{},{},{}", p.x, p.y, p.z);
        }
    }
    let _ = writeln!(s, "{prefix}_rooms:");
    for r in &it.rooms {
        let _ = writeln!(s, "        dw {prefix}_room_{},{prefix}_objs_{}", r.name, r.name);
    }
    let _ = writeln!(s, "{prefix}_titles:");
    for r in &it.rooms {
        let _ = writeln!(s, "        db \"{}\",0", r.title.replace('"', "'"));
    }
    s
}

/// A room from a description (the AI hook, U5.5): `reply` is the
/// model's answer in the room grammar's lines (`room ...`, 8 `|..|` rows,
/// `obj ...`), as asked by [`prompt`]; the room is checked (types known,
/// nothing interpenetrating) and returned for the caller to add as one
/// undoable change. Tests use a canned reply; no model is called here.
pub fn room_from_reply(it: &IsoItem, reply: &str) -> Result<Room, String> {
    let mut probe = it.clone();
    probe.rooms.clear();
    let mut st = probe.to_stub();
    let body: Vec<String> = reply
        .lines()
        .map(|l| l.trim().trim_start_matches("~ ").trim().to_string())
        .filter(|l| l.starts_with("room ") || l.starts_with('|') || l.starts_with("obj "))
        .collect();
    if !body.iter().any(|l| l.starts_with("room ")) {
        return Err("the reply has no 'room' line".into());
    }
    st.lines.extend(body);
    let parsed = IsoItem::from_stub(&st)?;
    let room = parsed.rooms.into_iter().next().ok_or("no room in the reply")?;
    for row in &room.cells {
        for &(k, h) in row {
            if h > 0 && it.ty(k).is_none() {
                return Err(format!("unknown block key '{k}'"));
            }
        }
    }
    let mut check = it.clone();
    check.rooms = vec![room.clone()];
    let errs: Vec<String> = checks(&Document::default(), &check).into_iter().filter(|c| c.error && !c.room.is_empty()).map(|c| c.text).collect();
    if !errs.is_empty() {
        return Err(errs.join("; "));
    }
    Ok(room)
}

/// The prompt for [`room_from_reply`]: the grammar, the types and the
/// description.
pub fn prompt(it: &IsoItem, description: &str) -> String {
    let mut s = String::from(
        "Design one isometric room for a ZX Spectrum game as text lines:\n\
         room NAME attr 0xNN doors X Y \"TITLE\"   (door cells 0-7 in the back walls, or -)\n\
         then 8 rows |................| (y = 0, the back, first): 8 cells of two characters each, \
         a block key and a stack height 1-9, or .. for floor\n\
         then obj KEY X Y Z lines for crates and things (units; a cell is 12 units; inside 0-95).\n\
         Keys:\n",
    );
    for t in &it.types {
        let _ = writeln!(s, "  {} = {} ({}, {} x {} x {})", t.key, t.image, t.class.word(), t.w, t.d, t.h);
    }
    let _ = write!(s, "Nothing may overlap. The room: {description}\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEM: &str = "cell 12 wall 36
art floor floor wall_x wall_x wall_y wall_y
type s stone block 12 12 12
type c crate crate 12 12 12
type h hero thing 8 8 14
room hall attr 0x45 doors 4 - \"The Hall\"
|................|
|..s1............|
|..s2........s1..|
|................|
|................|
|................|
|................|
|s1..............|
obj c 60 60 0
obj h 40 40 0";

    fn item() -> IsoItem {
        let st = StubItem { kind: Kind::Iso, name: "keep".into(), args: String::new(), lines: ITEM.lines().map(|l| l.replace("\\\"", "\"")).collect() };
        IsoItem::from_stub(&st).unwrap()
    }

    #[test]
    fn the_stub_round_trips() {
        let it = item();
        assert_eq!(it.types.len(), 3);
        let r = &it.rooms[0];
        assert_eq!((r.title.as_str(), r.attr, r.door_x, r.door_y), ("The Hall", 0x45, Some(4), None));
        assert_eq!(r.cells[2][1], ('s', 2));
        assert_eq!(r.cells[7][0], ('s', 1));
        assert_eq!(r.objs.len(), 2);
        let again = IsoItem::from_stub(&it.to_stub()).unwrap();
        assert_eq!(again, it);
        assert_eq!(blocks(&it, 0).len(), 5, "stacks count their blocks");
    }

    #[test]
    fn export_writes_rooms_types_and_objects() {
        let it = item();
        let a = export(&Document::default(), &it, "k");
        for l in ["k_f_stone:", "k_f_crate_s0", "k_types:", "k_kinds:", "k_room_hall:", "k_objs_hall:", "k_rooms:", "k_titles:", "db \"The Hall\",0"] {
            assert!(a.contains(l), "{l} in\n{a}");
        }
        // the room record: attr, 8 x 8, art, doors, types, 5 blocks
        assert!(a.contains("db $45,8,8\n        dw k_f_floor,k_f_wall_x,k_f_wall_y\n        db 16,0\n        dw k_types\n        db 5"), "{a}");
    }

    #[test]
    fn checks_find_tangles_and_overflow() {
        let mut it = item();
        assert!(checks(&Document::default(), &it).iter().all(|c| !c.error), "{:?}", checks(&Document::default(), &it));
        it.rooms[0].objs.push(Placed { key: 'c', x: 18, y: 18, z: 0 }); // into the stack at cell 2, 1
        let cs = checks(&Document::default(), &it);
        assert!(cs.iter().any(|c| c.error && c.text.contains("interpenetrate")), "{cs:?}");
        let (room, update) = costs(&Document::default(), &it, 0);
        assert!(room > 100_000 && update > 10_000, "{room} {update}");
    }

    /// The AI hook with a canned reply (no model is called).
    #[test]
    fn a_room_from_a_canned_reply() {
        let it = item();
        let p = prompt(&it, "a cellar with a crate by the door");
        assert!(p.contains("s = stone (block, 12 x 12 x 12)") && p.contains("a cellar with a crate"), "{p}");
        let reply = "Here is the room:\n```\nroom cellar attr 0x46 doors 2 5 \"Cellar\"\n|................|\n|....s1s1........|\n|................|\n|................|\n|..........s3....|\n|................|\n|................|\n|................|\nobj c 24 60 0\n```";
        let r = room_from_reply(&it, reply).unwrap();
        assert_eq!((r.name.as_str(), r.title.as_str(), r.door_x, r.door_y), ("cellar", "Cellar", Some(2), Some(5)));
        assert_eq!(r.cells[4][5], ('s', 3));
        assert_eq!(r.objs, vec![Placed { key: 'c', x: 24, y: 60, z: 0 }]);
        // refused: unknown keys, overlaps, no room
        assert!(room_from_reply(&it, "room x\n|q1..............|").unwrap_err().contains("unknown block key 'q'"));
        assert!(room_from_reply(&it, "room x\n|................|\n|..s1............|\nobj c 16 14 0").unwrap_err().contains("interpenetrate"));
        assert!(room_from_reply(&it, "I cannot help with that.").is_err());
    }
}

/// Room `r` as the Kit draws it (ink in the room's colours, paper
/// black), `AREA_W` x `AREA_H` pixels: the studio's view and the AI
/// tool's proposal pictures.
pub fn picture(doc: &Document, it: &IsoItem, r: usize) -> zx_gfx::Image {
    let s = scene(doc, it, r);
    let p = s.render();
    let attr = it.rooms.get(r).map_or(7, |r| r.attr);
    let ink = zx_gfx::palette::PALETTE[((attr & 7) | if attr & 64 != 0 { 8 } else { 0 }) as usize];
    let paper = zx_gfx::palette::PALETTE[((attr >> 3) & 7) as usize];
    let mut img = zx_gfx::Image::new(super::AREA_W, super::AREA_H);
    for y in 0..super::AREA_H {
        for x in 0..super::AREA_W {
            let c = if p.get(x, y) { ink } else { paper };
            img.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    img
}

/// The item with `room` added, or put in place of the room of its name.
pub fn with_room(it: &IsoItem, room: Room) -> IsoItem {
    let mut out = it.clone();
    match out.rooms.iter().position(|r| r.name == room.name) {
        Some(i) => out.rooms[i] = room,
        None => out.rooms.push(room),
    }
    out
}
