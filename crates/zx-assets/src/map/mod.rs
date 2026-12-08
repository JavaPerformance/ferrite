//! Maps (stage U5.4, the Game Kit's K4): flick-screen rooms built from
//! meta-tiles (2 x 2 tiles with their attributes), with exits, entities
//! (spawns, actors, triggers, exits, items, moving platforms), tile
//! animation and the platform physics constants the game runs with.
//!
//! A map is an item of kind [`Kind::Map`] in an asset document. The text
//! is the item's `~` lines (the stub the format already reads and writes
//! verbatim), so a map written by an older studio, or edited by hand,
//! survives every round trip; [`MapItem::from_stub`] and
//! [`MapItem::to_stub`] convert. The grammar:
//!
//! ```text
//! map world flick                       # kind: flick (scroll, topdown: later stages)
//! ~ tiles tiles glyph 128               # the tiles item; tile 0's glyph code
//! ~ size 16 11                          # meta-tiles a room (flick: 16 x 11)
//! ~ physics grav 40 ghold 16 jump 800 fall 1024 walk 320 accel 48 decel 64 coyote 6 climb 1 body 8 14
//! ~ meta . 0 0 0 0 attr 7 7 7 7         # key, tiles TL TR BL BR, attributes
//! ~ anim 5 every 8 tiles 5 6 7          # tile 5 shows tiles 5, 6, 7 in turn
//! ~ type gem item 1                     # entity type: name, class, the game's number
//! ~ auto ground 0=# 1== 5=%             # auto-tiling: neighbour mask = meta key
//! ~ start hall 24 150                   # start room and position (pixels)
//! ~ banks 1 3                           # 128K banks for the 128K-only rooms
//! ~ room hall at 0 0 48k border 1 tag 0 "The Hall"
//! ~ exit left none                      # (exits default to the grid neighbours)
//! ~ |................|                  # size.1 rows of size.0 meta keys
//! ~ ent gem 120 96
//! ```
//!
//! Coordinates of entities and the start are screen pixels (the body's
//! top left, as the Kit's pf_body). Unknown lines are kept as they are.
//!
//! [`export`] makes the Kit's data (map.asm's format), [`phys`] is the
//! Kit's platform physics (plat.asm) in Rust, [`reach`] the jump arcs and
//! the reachability check, [`tools`] auto-tiling and duplicate finding,
//! [`make`] rooms from a description (the AI's `make_map`).
//!
//! Extension points: [`MapKind::Scroll`] (K6, built: [`scroll`], one
//! wide world of the rooms side by side shown as parallax strip layers;
//! no platform physics) and [`MapKind::TopDown`] (K12: no gravity, 4-way
//! movement), which parses and edits like a flick map; its export and
//! physics say "not built yet" until that stage fills them in.

pub mod export;
pub mod make;
pub mod phys;
pub mod reach;
pub mod scroll;
pub mod tools;

use crate::model::{Document, Item, Kind, StubItem, TilesItem};

/// How the game shows the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKind {
    /// Room by room, the whole screen flips (K4).
    Flick,
    /// One big map scrolled (K6: [`scroll`]).
    Scroll,
    /// Seen from above, no gravity (K12: not built yet).
    TopDown,
}

impl MapKind {
    pub fn word(self) -> &'static str {
        match self {
            MapKind::Flick => "flick",
            MapKind::Scroll => "scroll",
            MapKind::TopDown => "topdown",
        }
    }
    pub fn from_word(w: &str) -> Option<MapKind> {
        [MapKind::Flick, MapKind::Scroll, MapKind::TopDown].into_iter().find(|k| k.word() == w)
    }
    /// The stage that builds it (None: built).
    pub fn later(self) -> Option<&'static str> {
        match self {
            MapKind::Flick | MapKind::Scroll => None,
            MapKind::TopDown => Some("K12"),
        }
    }
    /// It has the platform physics (plat.asm), jump arcs and the
    /// reachability search: flick maps.
    pub fn physics(self) -> bool {
        self == MapKind::Flick
    }
}

/// Tile flags (map.asm's MAP_SOLID ...), by their word in the tiles item.
pub const FLAGS: [(&str, u8); 8] = [
    ("solid", 1),
    ("platform", 2),
    ("ladder", 4),
    ("hazard", 8),
    ("slope_r", 16),
    ("slope_l", 32),
    ("anim", 64),
    ("user", 128),
];
pub const SOLID: u8 = 1;
pub const PLATFORM: u8 = 2;
pub const LADDER: u8 = 4;
pub const HAZARD: u8 = 8;
pub const SLOPE_R: u8 = 16;
pub const SLOPE_L: u8 = 32;
pub const ANIM: u8 = 64;
pub const USER: u8 = 128;

/// The flag bits of a tile's flag words.
pub fn flag_bits(words: &[String]) -> u8 {
    words.iter().filter_map(|w| FLAGS.iter().find(|(n, _)| n == w).map(|(_, b)| *b)).fold(0, |a, b| a | b)
}

/// The words of flag bits.
pub fn flag_words(bits: u8) -> Vec<String> {
    FLAGS.iter().filter(|(_, b)| bits & b != 0).map(|(n, _)| n.to_string()).collect()
}

/// The platform physics constants (plat.asm's pf_params) and the
/// player's box (for jump arcs and reachability).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Physics {
    /// Gravity, 1/256 px a frame per frame.
    pub grav: u8,
    /// Gravity while rising with jump held (the variable jump).
    pub ghold: u8,
    /// Jump speed, 1/256 px a frame.
    pub jump: u16,
    /// Fastest fall.
    pub fall: u16,
    /// Walking speed.
    pub walk: u16,
    pub accel: u8,
    pub decel: u8,
    /// Coyote frames (a jump is allowed coyote - 1 frames after an edge).
    pub coyote: u8,
    /// Ladder speed, px a frame.
    pub climb: u8,
    /// The player's box.
    pub body_w: u8,
    pub body_h: u8,
}

impl Default for Physics {
    fn default() -> Physics {
        Physics { grav: 40, ghold: 18, jump: 820, fall: 1024, walk: 320, accel: 48, decel: 64, coyote: 6, climb: 1, body_w: 8, body_h: 14 }
    }
}

impl Physics {
    /// pf_params' 12 bytes.
    pub fn params(&self) -> [u8; 12] {
        let j = self.jump.to_le_bytes();
        let f = self.fall.to_le_bytes();
        let w = self.walk.to_le_bytes();
        [self.grav, self.ghold, j[0], j[1], f[0], f[1], w[0], w[1], self.accel, self.decel, self.coyote, self.climb]
    }
}

/// A meta-tile: 2 x 2 tiles (indices into the tiles item) and their
/// attributes, top left, top right, bottom left, bottom right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    /// Its character in room rows (printable, not `|`).
    pub key: char,
    pub tiles: [u16; 4],
    pub attrs: [u8; 4],
}

/// An animated tile: it shows `frames` (tiles) in turn, `period` frames
/// each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileAnim {
    pub tile: u16,
    pub period: u8,
    pub frames: Vec<u16>,
}

/// What an entity type is, for the editor's layer and the export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntClass {
    /// Where the player starts or re-enters.
    Spawn,
    /// A moving thing the game drives (Kit actors).
    Actor,
    /// An area that does something when touched.
    Trigger,
    /// A door or teleport to another room.
    Exit,
    /// A thing to collect: it stays collected (the Kit's MAP_ITEM bit).
    Item,
    /// A moving platform (plat.asm's pf_plat).
    Platform,
}

impl EntClass {
    pub const ALL: [EntClass; 6] = [EntClass::Spawn, EntClass::Actor, EntClass::Trigger, EntClass::Exit, EntClass::Item, EntClass::Platform];
    pub fn word(self) -> &'static str {
        match self {
            EntClass::Spawn => "spawn",
            EntClass::Actor => "actor",
            EntClass::Trigger => "trigger",
            EntClass::Exit => "exit",
            EntClass::Item => "item",
            EntClass::Platform => "platform",
        }
    }
    pub fn from_word(w: &str) -> Option<EntClass> {
        EntClass::ALL.into_iter().find(|c| c.word() == w)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntType {
    pub name: String,
    pub class: EntClass,
    /// The game's type number (0-127).
    pub id: u8,
}

/// An entity in a room: its type, position (screen pixels) and the
/// game's parameter (items: their bit, given by the export).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entity {
    pub kind: String,
    pub x: u8,
    pub y: u8,
    pub param: u8,
}

/// Where an exit leads.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Exit {
    /// The room next to it on the grid, if any.
    #[default]
    Auto,
    None,
    Room(String),
}

impl Exit {
    fn word(&self) -> String {
        match self {
            Exit::Auto => "auto".into(),
            Exit::None => "none".into(),
            Exit::Room(r) => r.clone(),
        }
    }
    fn parse(w: &str) -> Exit {
        match w {
            "auto" => Exit::Auto,
            "none" | "-" => Exit::None,
            r => Exit::Room(r.to_string()),
        }
    }
}

/// Directions in the Kit's order (room_exits).
pub const DIRS: [&str; 4] = ["left", "right", "up", "down"];

#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub name: String,
    pub title: String,
    /// Its place on the world grid (the links overview; auto exits).
    pub at: (i32, i32),
    /// Part of the 48K's (smaller) world.
    pub on48: bool,
    pub border: u8,
    pub tag: u8,
    pub exits: [Exit; 4],
    /// The 48K's exits where they differ (None: as `exits`, closed where
    /// they lead to a room the 48K has not).
    pub exits48: [Option<Exit>; 4],
    /// Meta keys, `size.0` x `size.1`, row by row.
    pub cells: Vec<char>,
    pub ents: Vec<Entity>,
}

impl Room {
    pub fn new(name: &str, w: usize, h: usize, fill: char) -> Room {
        Room {
            name: name.to_string(),
            title: String::new(),
            at: (0, 0),
            on48: false,
            border: 0,
            tag: 0,
            exits: Default::default(),
            exits48: Default::default(),
            cells: vec![fill; w * h],
            ents: Vec::new(),
        }
    }
}

/// Auto-tiling: which meta a cell of the group gets for the group's
/// neighbours around it (mask: 1 up, 2 right, 4 down, 8 left).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoGroup {
    pub name: String,
    pub rules: Vec<(u8, char)>,
}

/// A map.
#[derive(Clone, Debug, PartialEq)]
pub struct MapItem {
    pub name: String,
    pub kind: MapKind,
    /// The tiles item (in the same document).
    pub tiles: String,
    /// Tile 0's glyph code (the font has 32-127).
    pub glyph0: u8,
    /// Meta-tiles a room.
    pub size: (usize, usize),
    pub physics: Physics,
    pub metas: Vec<Meta>,
    pub anims: Vec<TileAnim>,
    pub types: Vec<EntType>,
    pub autos: Vec<AutoGroup>,
    pub start: (String, u8, u8),
    /// The 128K's RAM banks for the rooms not on the 48K (zx-pack bank
    /// blocks; none: every room in main RAM).
    pub banks: Vec<u8>,
    pub rooms: Vec<Room>,
    /// Lines the parser did not know (kept).
    pub other: Vec<String>,
    /// A scroll map's wrap and layers ([`scroll`]).
    pub scroll: scroll::Scroll,
}

/// The most meta-tiles (map.asm: 64).
pub const MAX_METAS: usize = 64;

impl MapItem {
    /// An empty flick map on `tiles`, with one room of `fill`.
    pub fn new(name: &str, tiles: &str) -> MapItem {
        MapItem {
            name: name.to_string(),
            kind: MapKind::Flick,
            tiles: tiles.to_string(),
            glyph0: 128,
            size: (16, 11),
            physics: Physics::default(),
            metas: vec![Meta { key: '.', tiles: [0; 4], attrs: [7; 4] }],
            anims: Vec::new(),
            types: vec![EntType { name: "start".into(), class: EntClass::Spawn, id: 0 }],
            autos: Vec::new(),
            start: ("r0".into(), 16, 150),
            banks: Vec::new(),
            rooms: vec![Room::new("r0", 16, 11, '.')],
            other: Vec::new(),
            scroll: scroll::Scroll::default(),
        }
    }

    pub fn meta(&self, key: char) -> Option<&Meta> {
        self.metas.iter().find(|m| m.key == key)
    }
    pub fn meta_index(&self, key: char) -> Option<usize> {
        self.metas.iter().position(|m| m.key == key)
    }
    pub fn room(&self, name: &str) -> Option<&Room> {
        self.rooms.iter().find(|r| r.name == name)
    }
    pub fn room_index(&self, name: &str) -> Option<usize> {
        self.rooms.iter().position(|r| r.name == name)
    }
    pub fn etype(&self, name: &str) -> Option<&EntType> {
        self.types.iter().find(|t| t.name == name)
    }
    /// The first row of the map on the screen (the HUD above): 24 - 2h.
    pub fn top_row(&self) -> usize {
        24usize.saturating_sub(2 * self.size.1)
    }

    /// The map in a document's item (a `map` stub).
    pub fn from_item(it: &Item) -> Option<Result<MapItem, String>> {
        match it {
            Item::Stub(s) if s.kind == Kind::Map => Some(MapItem::from_stub(s)),
            _ => None,
        }
    }

    /// The document's map named `name`.
    pub fn find(doc: &Document, name: &str) -> Result<MapItem, String> {
        let it = doc.items.iter().find(|i| i.name() == name).ok_or(format!("no item '{name}'"))?;
        MapItem::from_item(it).ok_or(format!("'{name}' is no map"))?
    }

    /// The tiles item it uses.
    pub fn tiles_item<'a>(&self, doc: &'a Document) -> Result<&'a TilesItem, String> {
        doc.items
            .iter()
            .find_map(|i| match i {
                Item::Tiles(t) if t.name == self.tiles => Some(t),
                _ => None,
            })
            .ok_or(format!("map {}: no tiles item '{}'", self.name, self.tiles))
    }

    /// The map as the document stores it.
    pub fn to_item(&self) -> Item {
        Item::Stub(self.to_stub())
    }

    pub fn from_stub(s: &StubItem) -> Result<MapItem, String> {
        let mut m = MapItem::new(&s.name, "");
        m.metas.clear();
        m.types.clear();
        m.rooms.clear();
        m.start = (String::new(), 0, 0);
        let kw = s.args.split_whitespace().next().unwrap_or("flick");
        m.kind = MapKind::from_word(kw).ok_or(format!("map {}: unknown kind '{kw}' (flick, scroll, topdown)", s.name))?;
        let mut room: Option<Room> = None;
        for (n, line) in s.lines.iter().enumerate() {
            let at = |msg: String| format!("map {} line {}: {msg}", s.name, n + 1);
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                m.other.push(line.clone());
                continue;
            }
            if let Some(row) = t.strip_prefix('|') {
                let r = room.as_mut().ok_or_else(|| at("a row outside a room".into()))?;
                let row = row.strip_suffix('|').ok_or_else(|| at("a row ends with |".into()))?;
                let chars: Vec<char> = row.chars().collect();
                if chars.len() != m.size.0 {
                    return Err(at(format!("a row of {} meta-tiles, the map's are {}", chars.len(), m.size.0)));
                }
                let filled = r.cells.iter().position(|&c| c == '\0').unwrap_or(r.cells.len());
                if filled + m.size.0 > r.cells.len() {
                    return Err(at(format!("room {}: more than {} rows", r.name, m.size.1)));
                }
                r.cells[filled..filled + m.size.0].copy_from_slice(&chars);
                continue;
            }
            let mut w = t.split_whitespace();
            let word = w.next().unwrap_or("");
            let num = |v: Option<&str>, what: &str| -> Result<i64, String> {
                v.and_then(|x| x.parse::<i64>().ok()).ok_or_else(|| at(format!("{word}: {what} (a number)")))
            };
            match word {
                "tiles" => {
                    m.tiles = w.next().ok_or_else(|| at("tiles: the tiles item".into()))?.to_string();
                    while let Some(k) = w.next() {
                        match k {
                            "glyph" => m.glyph0 = num(w.next(), "glyph")?.clamp(32, 255) as u8,
                            _ => return Err(at(format!("tiles: unknown word '{k}'"))),
                        }
                    }
                }
                "size" => {
                    let a = num(w.next(), "width")? as usize;
                    let b = num(w.next(), "height")? as usize;
                    if !(1..=16).contains(&a) || !(1..=12).contains(&b) {
                        return Err(at("size: 1-16 x 1-12 meta-tiles".into()));
                    }
                    m.size = (a, b);
                }
                "physics" => {
                    let p = &mut m.physics;
                    while let Some(k) = w.next() {
                        match k {
                            "grav" => p.grav = num(w.next(), k)? as u8,
                            "ghold" => p.ghold = num(w.next(), k)? as u8,
                            "jump" => p.jump = num(w.next(), k)? as u16,
                            "fall" => p.fall = num(w.next(), k)? as u16,
                            "walk" => p.walk = num(w.next(), k)? as u16,
                            "accel" => p.accel = num(w.next(), k)? as u8,
                            "decel" => p.decel = num(w.next(), k)? as u8,
                            "coyote" => p.coyote = num(w.next(), k)? as u8,
                            "climb" => p.climb = num(w.next(), k)? as u8,
                            "body" => {
                                p.body_w = num(w.next(), "body width")? as u8;
                                p.body_h = num(w.next(), "body height")? as u8;
                            }
                            _ => return Err(at(format!("physics: unknown word '{k}'"))),
                        }
                    }
                }
                "meta" => {
                    let key = w.next().and_then(|k| k.chars().next()).ok_or_else(|| at("meta: a key".into()))?;
                    let mut tiles = [0u16; 4];
                    for t in &mut tiles {
                        *t = num(w.next(), "tile")? as u16;
                    }
                    let mut attrs = [7u8; 4];
                    if let Some(k) = w.next() {
                        if k != "attr" {
                            return Err(at(format!("meta: unknown word '{k}'")));
                        }
                        for a in &mut attrs {
                            *a = num(w.next(), "attribute")? as u8;
                        }
                    }
                    if m.meta(key).is_some() {
                        return Err(at(format!("meta '{key}' twice")));
                    }
                    m.metas.push(Meta { key, tiles, attrs });
                }
                "anim" => {
                    let tile = num(w.next(), "tile")? as u16;
                    let mut a = TileAnim { tile, period: 8, frames: Vec::new() };
                    while let Some(k) = w.next() {
                        match k {
                            "every" => a.period = num(w.next(), "every")?.clamp(1, 255) as u8,
                            "tiles" => {
                                for v in w.by_ref() {
                                    a.frames.push(v.parse::<u16>().map_err(|_| at("anim: tiles (numbers)".into()))?);
                                }
                            }
                            _ => return Err(at(format!("anim: unknown word '{k}'"))),
                        }
                    }
                    if a.frames.is_empty() {
                        a.frames.push(tile);
                    }
                    m.anims.push(a);
                }
                "type" => {
                    let name = w.next().ok_or_else(|| at("type: a name".into()))?.to_string();
                    let cw = w.next().unwrap_or("actor");
                    let class = EntClass::from_word(cw).ok_or_else(|| at(format!("type: unknown class '{cw}'")))?;
                    let id = num(w.next(), "number")?;
                    if !(0..=127).contains(&id) {
                        return Err(at("type: numbers 0-127".into()));
                    }
                    m.types.push(EntType { name, class, id: id as u8 });
                }
                "auto" => {
                    let name = w.next().ok_or_else(|| at("auto: a name".into()))?.to_string();
                    let mut rules = Vec::new();
                    for r in w {
                        let (mask, key) = r.split_once('=').ok_or_else(|| at("auto: mask=key".into()))?;
                        let mask = mask.parse::<u8>().map_err(|_| at("auto: masks 0-15".into()))?;
                        let key = key.chars().next().ok_or_else(|| at("auto: a key".into()))?;
                        rules.push((mask & 15, key));
                    }
                    m.autos.push(AutoGroup { name, rules });
                }
                "start" => {
                    let r = w.next().ok_or_else(|| at("start: a room".into()))?.to_string();
                    let x = num(w.next(), "x")? as u8;
                    let y = num(w.next(), "y")? as u8;
                    m.start = (r, x, y);
                }
                "banks" => {
                    m.banks.clear();
                    for b in w.by_ref() {
                        let b = b.parse::<u8>().ok().filter(|b| *b < 8 && *b != 2 && *b != 5).ok_or_else(|| at("banks: 0-7, not 2 or 5".into()))?;
                        m.banks.push(b);
                    }
                }
                "room" => {
                    if let Some(r) = room.take() {
                        m.rooms.push(finish_room(r, &m)?);
                    }
                    let (head, title) = match t.find('"') {
                        Some(q) => (&t[..q], t[q + 1..].trim_end().trim_end_matches('"').to_string()),
                        None => (t, String::new()),
                    };
                    let rest: Vec<&str> = head.split_whitespace().skip(1).collect();
                    let name = rest.first().ok_or_else(|| at("room: a name".into()))?.to_string();
                    let mut r = Room::new(&name, m.size.0, m.size.1, '\0');
                    r.title = title;
                    let mut i = 1;
                    while i < rest.len() {
                        match rest[i] {
                            "at" => {
                                let x = rest.get(i + 1).and_then(|v| v.parse().ok()).ok_or_else(|| at("room: at x y".into()))?;
                                let y = rest.get(i + 2).and_then(|v| v.parse().ok()).ok_or_else(|| at("room: at x y".into()))?;
                                r.at = (x, y);
                                i += 3;
                            }
                            "48k" => {
                                r.on48 = true;
                                i += 1;
                            }
                            "border" | "tag" => {
                                let v = rest.get(i + 1).and_then(|v| v.parse::<u8>().ok()).ok_or_else(|| at(format!("room: {} n", rest[i])))?;
                                if rest[i] == "border" {
                                    r.border = v & 7;
                                } else {
                                    r.tag = v;
                                }
                                i += 2;
                            }
                            k => return Err(at(format!("room: unknown word '{k}'"))),
                        }
                    }
                    room = Some(r);
                }
                "exit" | "exit48" => {
                    let r = room.as_mut().ok_or_else(|| at(format!("{word} outside a room")))?;
                    let d = w.next().ok_or_else(|| at(format!("{word}: a direction")))?;
                    let di = DIRS.iter().position(|x| *x == d).ok_or_else(|| at(format!("{word}: left, right, up or down, not '{d}'")))?;
                    let to = Exit::parse(w.next().ok_or_else(|| at(format!("{word}: where to (a room, none, auto)")))?);
                    if word == "exit" {
                        r.exits[di] = to;
                    } else {
                        r.exits48[di] = Some(to);
                    }
                }
                "ent" => {
                    let r = room.as_mut().ok_or_else(|| at("ent outside a room".into()))?;
                    let kind = w.next().ok_or_else(|| at("ent: a type".into()))?.to_string();
                    let x = num(w.next(), "x")?.clamp(0, 255) as u8;
                    let y = num(w.next(), "y")?.clamp(0, 255) as u8;
                    let mut param = 0u8;
                    while let Some(k) = w.next() {
                        match k {
                            "param" => param = num(w.next(), "param")? as u8,
                            _ => return Err(at(format!("ent: unknown word '{k}'"))),
                        }
                    }
                    r.ents.push(Entity { kind, x, y, param });
                }
                _ => {
                    let rest = t[word.len()..].trim();
                    if !m.scroll.read_line(word, rest).map_err(at)? {
                        m.other.push(line.clone());
                    }
                }
            }
        }
        if let Some(r) = room.take() {
            m.rooms.push(finish_room(r, &m)?);
        }
        Ok(m)
    }

    pub fn to_stub(&self) -> StubItem {
        let mut l: Vec<String> = Vec::new();
        l.push(format!("tiles {} glyph {}", self.tiles, self.glyph0));
        l.push(format!("size {} {}", self.size.0, self.size.1));
        let p = &self.physics;
        l.push(format!(
            "physics grav {} ghold {} jump {} fall {} walk {} accel {} decel {} coyote {} climb {} body {} {}",
            p.grav, p.ghold, p.jump, p.fall, p.walk, p.accel, p.decel, p.coyote, p.climb, p.body_w, p.body_h
        ));
        for m in &self.metas {
            let t = m.tiles;
            let a = m.attrs;
            l.push(format!("meta {} {} {} {} {} attr {} {} {} {}", m.key, t[0], t[1], t[2], t[3], a[0], a[1], a[2], a[3]));
        }
        for a in &self.anims {
            let f: Vec<String> = a.frames.iter().map(|x| x.to_string()).collect();
            l.push(format!("anim {} every {} tiles {}", a.tile, a.period, f.join(" ")));
        }
        for t in &self.types {
            l.push(format!("type {} {} {}", t.name, t.class.word(), t.id));
        }
        for g in &self.autos {
            let r: Vec<String> = g.rules.iter().map(|(m, k)| format!("{m}={k}")).collect();
            l.push(format!("auto {} {}", g.name, r.join(" ")));
        }
        l.push(format!("start {} {} {}", self.start.0, self.start.1, self.start.2));
        if !self.banks.is_empty() {
            let b: Vec<String> = self.banks.iter().map(|b| b.to_string()).collect();
            l.push(format!("banks {}", b.join(" ")));
        }
        l.extend(self.scroll.lines());
        for o in &self.other {
            l.push(o.clone());
        }
        for r in &self.rooms {
            let mut head = format!("room {} at {} {}", r.name, r.at.0, r.at.1);
            if r.on48 {
                head += " 48k";
            }
            if r.border != 0 {
                head += &format!(" border {}", r.border);
            }
            if r.tag != 0 {
                head += &format!(" tag {}", r.tag);
            }
            if !r.title.is_empty() {
                head += &format!(" \"{}\"", r.title);
            }
            l.push(head);
            for (d, e) in r.exits.iter().enumerate() {
                if *e != Exit::Auto {
                    l.push(format!("exit {} {}", DIRS[d], e.word()));
                }
            }
            for (d, e) in r.exits48.iter().enumerate() {
                if let Some(e) = e {
                    l.push(format!("exit48 {} {}", DIRS[d], e.word()));
                }
            }
            for row in r.cells.chunks(self.size.0) {
                l.push(format!("|{}|", row.iter().collect::<String>()));
            }
            for e in &r.ents {
                let mut s = format!("ent {} {} {}", e.kind, e.x, e.y);
                if e.param != 0 {
                    s += &format!(" param {}", e.param);
                }
                l.push(s);
            }
        }
        StubItem { kind: Kind::Map, name: self.name.clone(), args: self.kind.word().to_string(), lines: l }
    }

    /// Where an exit of room `r` leads (None: closed), on a 48K or not.
    pub fn exit_target(&self, r: usize, dir: usize, on48: bool) -> Option<usize> {
        let room = &self.rooms[r];
        let resolve = |e: &Exit| -> Option<usize> {
            match e {
                Exit::None => None,
                Exit::Room(n) => self.room_index(n),
                Exit::Auto => {
                    let (dx, dy) = [(-1, 0), (1, 0), (0, -1), (0, 1)][dir];
                    let want = (room.at.0 + dx, room.at.1 + dy);
                    self.rooms.iter().position(|o| o.at == want)
                }
            }
        };
        if on48 {
            if let Some(e) = &room.exits48[dir] {
                return resolve(e).filter(|&t| self.rooms[t].on48);
            }
            return resolve(&room.exits[dir]).filter(|&t| self.rooms[t].on48);
        }
        resolve(&room.exits[dir])
    }

    /// Problems that stop an export (and the editor's checks list).
    pub fn check(&self, doc: Option<&Document>) -> Vec<String> {
        let mut out = Vec::new();
        if self.metas.is_empty() {
            out.push("no meta-tiles".into());
        }
        if self.metas.len() > MAX_METAS {
            out.push(format!("{} meta-tiles: the Kit has room for {MAX_METAS}", self.metas.len()));
        }
        if self.rooms.is_empty() {
            out.push("no rooms".into());
        }
        if self.rooms.len() > 255 {
            out.push("more than 255 rooms".into());
        }
        let ntiles = doc.and_then(|d| self.tiles_item(d).ok()).map(|t| t.tiles.len());
        if let Some(d) = doc
            && let Err(e) = self.tiles_item(d)
        {
            out.push(e);
        }
        if let Some(n) = ntiles {
            if self.glyph0 as usize + n > 256 {
                out.push(format!("{n} tiles from glyph {}: past 255", self.glyph0));
            }
            for m in &self.metas {
                if let Some(t) = m.tiles.iter().find(|&&t| t as usize >= n) {
                    out.push(format!("meta '{}': no tile {t} ({n} tiles)", m.key));
                }
            }
            for a in &self.anims {
                if let Some(t) = std::iter::once(&a.tile).chain(&a.frames).find(|&&t| t as usize >= n) {
                    out.push(format!("anim of tile {}: no tile {t}", a.tile));
                }
                if a.frames.len() > 32 {
                    out.push(format!("anim of tile {}: more than 32 frames", a.tile));
                }
            }
        }
        if self.anims.len() > 8 {
            out.push(format!("{} animated tiles: the Kit animates 8 (MAP_ANIMS)", self.anims.len()));
        }
        let mut names = std::collections::HashSet::new();
        let mut places = std::collections::HashMap::new();
        for (i, r) in self.rooms.iter().enumerate() {
            if !names.insert(r.name.as_str()) {
                out.push(format!("room {} twice", r.name));
            }
            if let Some(o) = places.insert(r.at, i) {
                out.push(format!("rooms {} and {} at the same place {:?}", self.rooms[o].name, r.name, r.at));
            }
            for (k, c) in r.cells.iter().enumerate() {
                if self.meta(*c).is_none() {
                    out.push(format!("room {}: '{c}' at {},{} is no meta-tile", r.name, k % self.size.0, k / self.size.0));
                    break;
                }
            }
            for e in r.exits.iter().chain(r.exits48.iter().flatten()) {
                if let Exit::Room(n) = e
                    && self.room(n).is_none()
                {
                    out.push(format!("room {}: an exit to '{n}', no such room", r.name));
                }
            }
            if r.ents.len() > 16 {
                out.push(format!("room {}: {} entities, the Kit keeps 16 (MAP_SPAWNS)", r.name, r.ents.len()));
            }
            for e in &r.ents {
                if self.etype(&e.kind).is_none() {
                    out.push(format!("room {}: entity type '{}' not declared", r.name, e.kind));
                }
            }
        }
        if self.room(&self.start.0).is_none() {
            out.push(format!("start room '{}' not found", self.start.0));
        }
        let items: usize = self.rooms.iter().flat_map(|r| &r.ents).filter(|e| self.etype(&e.kind).is_some_and(|t| t.class == EntClass::Item)).count();
        if items > 256 {
            out.push(format!("{items} items: the Kit keeps 256 bits"));
        }
        if let Some(st) = self.kind.later() {
            out.push(format!("{} maps are built in {st}: edit only for now", self.kind.word()));
        }
        out.extend(self.scroll_check());
        out
    }

    /// The meta-tile keys a new meta may take, in order.
    pub fn free_key(&self) -> Option<char> {
        const KEYS: &str = ".#=-_+*%@&$!?:;,'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789<>/\\^~()[]{}";
        KEYS.chars().find(|c| self.meta(*c).is_none())
    }
}

fn finish_room(mut r: Room, m: &MapItem) -> Result<Room, String> {
    if let Some(i) = r.cells.iter().position(|&c| c == '\0') {
        if i == 0 {
            // No rows: all the first meta-tile.
            let fill = m.metas.first().map(|x| x.key).unwrap_or('.');
            r.cells.iter_mut().for_each(|c| *c = fill);
        } else {
            return Err(format!("map {}: room {} has {} rows, the map's rooms {}", m.name, r.name, i / m.size.0, m.size.1));
        }
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> MapItem {
        let s = StubItem {
            kind: Kind::Map,
            name: "world".into(),
            args: "flick".into(),
            lines: vec![
                "tiles tiles glyph 128".into(),
                "size 4 3".into(),
                "physics grav 40 ghold 16 jump 800 fall 1024 walk 320 accel 48 decel 64 coyote 6 climb 1 body 8 14".into(),
                "meta . 0 0 0 0 attr 7 7 7 7".into(),
                "meta # 1 1 1 1 attr 68 68 68 68".into(),
                "anim 1 every 4 tiles 1 2".into(),
                "type start spawn 0".into(),
                "type gem item 3".into(),
                "auto ground 0=# 4=#".into(),
                "start a 8 100".into(),
                "# a note".into(),
                "room a at 0 0 48k border 1 \"First room\"".into(),
                "|....|".into(),
                "|....|".into(),
                "|####|".into(),
                "ent gem 16 120".into(),
                "room b at 1 0".into(),
                "exit right none".into(),
                "exit48 left none".into(),
                "|....|".into(),
                "|.#..|".into(),
                "|####|".into(),
            ],
        };
        MapItem::from_stub(&s).unwrap()
    }

    #[test]
    fn text_round_trip() {
        let m = sample();
        assert_eq!(m.rooms.len(), 2);
        assert_eq!(m.rooms[0].title, "First room");
        assert!(m.rooms[0].on48 && !m.rooms[1].on48);
        assert_eq!(m.rooms[1].exits[1], Exit::None);
        assert_eq!(m.rooms[1].exits48[0], Some(Exit::None));
        assert_eq!(m.anims[0].frames, vec![1, 2]);
        assert_eq!(m.autos[0].rules, vec![(0, '#'), (4, '#')]);
        let again = MapItem::from_stub(&m.to_stub()).unwrap();
        assert_eq!(again, m);
        // Through a document's text too.
        let mut doc = Document::default();
        doc.items.push(m.to_item());
        let back = crate::text::parse(&doc.to_text()).unwrap();
        assert_eq!(MapItem::find(&back, "world").unwrap(), m);
    }

    #[test]
    fn exits_follow_the_grid_and_the_48k() {
        let m = sample();
        assert_eq!(m.exit_target(0, 1, false), Some(1));
        assert_eq!(m.exit_target(0, 1, true), None, "b is not on the 48K");
        assert_eq!(m.exit_target(1, 0, false), Some(0));
        assert_eq!(m.exit_target(1, 1, false), None);
        assert_eq!(m.exit_target(0, 2, false), None);
    }

    #[test]
    fn checks() {
        let mut m = sample();
        assert!(m.check(None).is_empty(), "{:?}", m.check(None));
        m.rooms[1].cells[0] = 'Z';
        m.rooms[1].ents.push(Entity { kind: "ghost".into(), x: 0, y: 0, param: 0 });
        let c = m.check(None);
        assert!(c.iter().any(|p| p.contains("'Z'")), "{c:?}");
        assert!(c.iter().any(|p| p.contains("ghost")), "{c:?}");
        m.kind = MapKind::TopDown;
        assert!(m.check(None).iter().any(|p| p.contains("K12")));
        m.kind = MapKind::Scroll;
        assert!(m.check(None).iter().any(|p| p.contains("no layers")));
    }
}
