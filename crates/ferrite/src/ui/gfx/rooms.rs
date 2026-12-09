//! The map editor (stage U5.4; the Game Kit's K4): flick-screen maps on
//! the common frame, a plug-in like the Animation editor. The model is
//! `zx_assets::map`: a map is a `map` stub of the document, converted with
//! `MapItem::from_stub` / `to_stub`, and changed only with `Op::Put` of
//! the whole item, so every edit is one named undo step (a paint stroke
//! included: one step when the button comes up).
//!
//! * The room view (the central view, at the canvas's zoom): the room drawn
//!   from its meta-tiles as the Kit draws it, the rows above the map shown
//!   as the game's HUD, the meta-tile grid (the toolbar's grid button), a
//!   flag overlay (S P L H / \ letters, hazards hatched: never colour
//!   alone), the entity layer, the start, the exits round the edges (click
//!   one to go there), jump arcs and the reachability overlay. Modes, in
//!   the tool strip and on keys while the view has them: paint (B; a right
//!   click picks), fill (G), auto-tile (A), pick (I), entities (N), start
//!   (S), jump arcs (J).
//! * The world view: every room at its grid place with the links between
//!   them, for the 128K and the 48K; click a room to select it,
//!   double-click to edit it.
//! * Properties: the map; rooms (add next to the selected, duplicate,
//!   delete, rename, move, title, border, tag, on the 48K, each exit for
//!   both machines and where it leads, new rooms from a description with
//!   `map::make`); meta-tiles (the palette, a meta's four tiles and
//!   attributes); tile flags; auto-tiling groups; tidy (duplicate tiles and
//!   meta-tiles, flips included, with Merge; unused ones); entity types and
//!   the room's entities; the start; the physics and the jump heights;
//!   banks; the map's checks with the reachability on the 128K and the 48K
//!   (searched on a worker thread); Play from here.
//! * The cost bar: main RAM, each bank's fill of 16 KB, rooms on the 48K
//!   and the 128K, and what a room change costs from the Kit's contracts
//!   (`room_load` + `room_show`, map.asm) in 48K frames.
//!
//! Scroll maps (K6) add their layer panel, a Parallax view and their own
//! cost bar (scrollmap.rs); they have no platform physics
//! (`MapKind::physics`): no jump arcs, reachability or Play from here.
//! Top-down maps (`MapKind::later`) open and edit like flick maps with a
//! note that their export and physics come in K12.

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use zx_assets::Op;
use zx_assets::cost::{KitCosts, fmt_bytes, fmt_pct, fmt_thousands};
use zx_assets::map::phys;
use zx_assets::map::{self, AutoGroup, EntClass, EntType, Entity, Exit, MapItem, Meta, Room, export, reach, tools};
use zx_assets::model::{Document, Item, Kind, TilesItem};
use zx_gfx::Image;

use super::canvas::{self, CanvasState, Grid, ZOOMS};
use super::{Plugin, Session};
use crate::ui::studio::{CachedTexture, hash_of};
use crate::ui::theme::{self, Status};

/// The screen in Spectrum pixels.
const SCREEN_W: f32 = 256.0;
const SCREEN_H: f32 = 192.0;
/// The rows above the map (the game's HUD) in the room picture.
const HUD: [u8; 4] = [34, 36, 44, 255];
/// A 48K frame, T-states (a room change in frames).
pub const FRAME_48K: f64 = 69_888.0;
/// The 128K RAM banks a map's rooms may go in (2 and 5 are the screen and
/// the program's).
pub const BANKS: [u8; 6] = [0, 1, 3, 4, 6, 7];
/// A bank's bytes.
pub const BANK_BYTES: usize = 16_384;
/// Room around the room picture for the exits (points).
const MARGIN: f32 = 28.0;

/// The Kit's map routines' contracts (`;@ cost` lines in map.asm): a room
/// change is `room_load` and `room_show`.
pub fn map_costs() -> &'static KitCosts {
    static K: OnceLock<KitCosts> = OnceLock::new();
    K.get_or_init(|| KitCosts::from_sources(&[("map.asm", include_str!("../../../../../games/kit/map.asm"))]))
}

/// What a room change costs: T-states (low, high) and where it says so.
pub fn room_change_cost() -> Option<(u64, u64, String)> {
    let k = map_costs();
    let (l, lf) = k.get("room_load")?;
    let (sh, _) = k.get("room_show")?;
    let (a, b) = l.bounds(&|_| 1);
    let (c, d) = sh.bounds(&|_| 1);
    Some(((a + c).round() as u64, (b + d).round() as u64, format!("contracts room_load (cost {l}) and room_show (cost {sh}) in {lf}")))
}

fn zx_rgba(c: u8) -> [u8; 4] {
    let [r, g, b] = zx_gfx::palette::PALETTE[(c & 15) as usize];
    [r, g, b, 255]
}

/// Ink and paper (0-15) of an attribute.
fn attr_colours(a: u8) -> (u8, u8) {
    let bright = (a >> 6) & 1;
    ((a & 7) | bright << 3, ((a >> 3) & 7) | bright << 3)
}

/// Each tile's 8 glyph lines.
fn tile_lines(tiles: Option<&TilesItem>) -> Vec<[u8; 8]> {
    tiles.map(|t| t.tiles.iter().map(|x| export::tile_lines(&x.sprite)).collect()).unwrap_or_default()
}

/// Draw an 8×8 glyph with an attribute at x, y.
fn put_glyph(img: &mut Image, x: usize, y: usize, lines: [u8; 8], attr: u8) {
    let (ink, paper) = attr_colours(attr);
    let (ink, paper) = (zx_rgba(ink), zx_rgba(paper));
    for (yy, l) in lines.iter().enumerate() {
        for xx in 0..8 {
            img.set(x + xx, y + yy, if l & (0x80 >> xx) != 0 { ink } else { paper });
        }
    }
}

/// Room `r` as the Kit shows it: 256 × 192 pixels, its meta-tiles from
/// the map's top row down, the rows above (the game's HUD) blank.
pub fn room_picture(map: &MapItem, tiles: Option<&TilesItem>, r: usize) -> Image {
    let mut img = Image::filled(256, 192, HUD);
    if r >= map.rooms.len() {
        return img;
    }
    let (g, a) = export::room_cells(map, r);
    let lines = tile_lines(tiles);
    for cy in map.top_row()..24 {
        for cx in 0..32 {
            let i = cy * 32 + cx;
            let t = g[i].wrapping_sub(map.glyph0) as usize;
            put_glyph(&mut img, cx * 8, cy * 8, lines.get(t).copied().unwrap_or([0; 8]), a[i]);
        }
    }
    img
}

/// A meta-tile's 16 × 16 picture.
fn meta_picture(m: &Meta, lines: &[[u8; 8]]) -> Image {
    let mut img = Image::new(16, 16);
    for k in 0..4 {
        put_glyph(&mut img, (k & 1) * 8, (k / 2) * 8, lines.get(m.tiles[k] as usize).copied().unwrap_or([0; 8]), m.attrs[k]);
    }
    img
}

/// Every meta-tile side by side (16 px each): the palette's texture.
pub fn metas_strip(map: &MapItem, tiles: Option<&TilesItem>) -> Image {
    let lines = tile_lines(tiles);
    let mut img = Image::filled(16 * map.metas.len().max(1), 16, HUD);
    for (i, m) in map.metas.iter().enumerate() {
        img.blit(&meta_picture(m, &lines), i * 16, 0);
    }
    img
}

/// Every tile side by side (8 px each), white on black.
pub fn tiles_strip(tiles: Option<&TilesItem>) -> Image {
    let lines = tile_lines(tiles);
    let mut img = Image::filled(8 * lines.len().max(1), 8, HUD);
    for (i, l) in lines.iter().enumerate() {
        put_glyph(&mut img, i * 8, 0, *l, 0x07);
    }
    img
}

/// The world: every room's map rows at its grid place. Returns the
/// picture, the grid's top left (`at` of its first cell), its size in
/// rooms and the pixels a room takes in it (halved for big worlds).
pub fn world_picture(map: &MapItem, tiles: Option<&TilesItem>) -> (Image, (i32, i32), (usize, usize), (usize, usize)) {
    let (x0, y0) = (map.rooms.iter().map(|r| r.at.0).min().unwrap_or(0), map.rooms.iter().map(|r| r.at.1).min().unwrap_or(0));
    let (x1, y1) = (map.rooms.iter().map(|r| r.at.0).max().unwrap_or(0), map.rooms.iter().map(|r| r.at.1).max().unwrap_or(0));
    let (cols, rows) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let (rw, rh) = (map.size.0 * 16, map.size.1 * 16);
    let mut f = 1;
    while (cols * rw / f > 4096 || rows * rh / f > 4096) && f < 16 {
        f *= 2;
    }
    let (cw, ch) = (rw / f, rh / f);
    let mut img = Image::filled(cols * cw, rows * ch, [20, 21, 25, 255]);
    let top = map.top_row() * 8;
    for (i, r) in map.rooms.iter().enumerate() {
        let pic = room_picture(map, tiles, i);
        let (ox, oy) = ((r.at.0 - x0) as usize * cw, (r.at.1 - y0) as usize * ch);
        for y in 0..ch {
            for x in 0..cw {
                let (sx, sy) = (x * f, top + y * f);
                if sx < 256 && sy < 192 {
                    img.set(ox + x, oy + y, pic.get(sx, sy));
                }
            }
        }
    }
    (img, (x0, y0), (cols, rows), (cw, ch))
}

/// The cells of the same meta-tile touching (x, y), four ways.
pub fn flood_cells(map: &MapItem, room: usize, x: usize, y: usize) -> Vec<(usize, usize)> {
    let (w, h) = map.size;
    let cells = &map.rooms[room].cells;
    let want = cells[y * w + x];
    let mut seen = vec![false; w * h];
    let mut stack = vec![(x, y)];
    let mut out = Vec::new();
    while let Some((x, y)) = stack.pop() {
        if seen[y * w + x] || cells[y * w + x] != want {
            continue;
        }
        seen[y * w + x] = true;
        out.push((x, y));
        if x > 0 {
            stack.push((x - 1, y));
        }
        if y > 0 {
            stack.push((x, y - 1));
        }
        if x + 1 < w {
            stack.push((x + 1, y));
        }
        if y + 1 < h {
            stack.push((x, y + 1));
        }
    }
    out
}

/// Rename room `r` (exits naming it and the start follow).
pub fn rename_room(map: &mut MapItem, r: usize, to: &str) -> Result<(), String> {
    let to = to.trim();
    if to.is_empty() || !to.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("'{to}': a room's name is letters, digits and _"));
    }
    if map.rooms.iter().enumerate().any(|(i, x)| i != r && x.name == to) {
        return Err(format!("there is a room {to} already"));
    }
    let from = std::mem::replace(&mut map.rooms[r].name, to.to_string());
    for room in &mut map.rooms {
        for e in room.exits.iter_mut().chain(room.exits48.iter_mut().flatten()) {
            if *e == Exit::Room(from.clone()) {
                *e = Exit::Room(to.to_string());
            }
        }
    }
    if map.start.0 == from {
        map.start.0 = to.to_string();
    }
    Ok(())
}

/// Delete room `r` (exits to it go back to the grid's; the start moves to
/// the first room). Refused for the last room.
pub fn delete_room(map: &mut MapItem, r: usize) -> Result<(), String> {
    if map.rooms.len() < 2 {
        return Err("a map keeps at least one room".into());
    }
    let gone = map.rooms.remove(r).name;
    for room in &mut map.rooms {
        for e in room.exits.iter_mut().chain(room.exits48.iter_mut().flatten()) {
            if *e == Exit::Room(gone.clone()) {
                *e = Exit::Auto;
            }
        }
    }
    if map.start.0 == gone {
        map.start.0 = map.rooms[0].name.clone();
    }
    Ok(())
}

/// A new room next to room `r` (the first free grid place: right, down,
/// left, up), of the first meta-tile, linked by the grid. Its index.
pub fn add_room(map: &mut MapItem, r: usize) -> usize {
    let name = (map.rooms.len()..).map(|i| format!("r{i}")).find(|n| map.room(n).is_none()).expect("a free name");
    let fill = map.metas.first().map(|m| m.key).unwrap_or('.');
    let mut room = Room::new(&name, map.size.0, map.size.1, fill);
    if r < map.rooms.len() {
        room.at = tools::free_place_near(map, r);
        room.border = map.rooms[r].border;
    }
    map.rooms.push(room);
    map.rooms.len() - 1
}

/// Play from here's build: the open game project built with this document
/// as edited (its export made in memory; nothing is written), the map's
/// start moved to room `room` at `at` (the body's top left). Rooms the 48K
/// has not run on the 128K. Returns the tape's name and bytes, the
/// machine, and a note when the game does not include the export.
pub fn play_build(dir: &Path, doc: &Document, map: &MapItem, room: usize, at: (u8, u8)) -> Result<(String, Vec<u8>, zx::Model, Option<String>), String> {
    let e = doc.export.clone().ok_or("Play from here builds the game with this file's export: set File settings > Export to (the .asm the game includes)")?;
    let mut m = map.clone();
    let r = m.rooms.get(room).ok_or("no such room")?;
    let on48 = r.on48;
    m.start = (r.name.clone(), at.0, at.1);
    let mut d = doc.clone();
    let i = d.index_of(&m.name).ok_or_else(|| format!("no map {}", m.name))?;
    d.items[i] = m.to_item();
    let (asm, files) = export::doc_asm(&d, &e.prefix, &e.path)?;
    let p = crate::project::Project::open(dir)?;
    let mut over: HashMap<String, Vec<u8>> = files.into_iter().collect();
    over.insert(e.path.clone(), asm.into_bytes());
    let b = p.build_replacing(&over).map_err(|f| format!("The game does not build: {}", f.message))?;
    let out = &b.project.output.files;
    let f = out.iter().find(|f| f.name.ends_with(".tap")).or_else(|| out.first()).ok_or("the build made no tape")?;
    let model = match p.manifest.model {
        _ if !on48 => zx::Model::Spectrum128k,
        zx_pack::Target::Spectrum128k => zx::Model::Spectrum128k,
        zx_pack::Target::Spectrum48k => zx::Model::Spectrum48k,
    };
    let path = zx_pack::include::normalise(&e.path);
    let note = (!b.files.iter().any(|f| *f == path)).then(|| format!("the game does not include {}: it runs without this file's changes", e.path));
    Ok((f.name.clone(), f.data.clone(), model, note))
}

/// The editor's modes (the tool strip).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Paint,
    Fill,
    Auto,
    Pick,
    Entity,
    Start,
    Arcs,
}

impl Mode {
    pub const ALL: [Mode; 7] = [Mode::Paint, Mode::Fill, Mode::Auto, Mode::Pick, Mode::Entity, Mode::Start, Mode::Arcs];

    pub fn key(self) -> egui::Key {
        use egui::Key as K;
        match self {
            Mode::Paint => K::B,
            Mode::Fill => K::G,
            Mode::Auto => K::A,
            Mode::Pick => K::I,
            Mode::Entity => K::N,
            Mode::Start => K::S,
            Mode::Arcs => K::J,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Mode::Paint => "✏",
            Mode::Fill => "▓",
            Mode::Auto => "✨",
            Mode::Pick => "💧",
            Mode::Entity => "✚",
            Mode::Start => "▶",
            Mode::Arcs => "⤴",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Paint => "Paint meta-tiles: drag paints the chosen one, a right click picks (B)",
            Mode::Fill => "Fill: the touching cells of the same meta-tile (G)",
            Mode::Auto => "Auto-tile: paint the chosen auto group; the cells round it follow their neighbours (A)",
            Mode::Pick => "Pick: take the meta-tile under the pointer as the brush (I, or a right click)",
            Mode::Entity => "Entities: click places the chosen type, drag moves one, Delete removes the selected (N)",
            Mode::Start => "Start: click where the player stands at the start (S)",
            Mode::Arcs => "Jump arcs: click a standing place to see every jump from it with the map's physics (J)",
        }
    }
}

/// The central view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Room,
    World,
    /// A scroll map's layers at a camera x (scrollmap.rs).
    Parallax,
}

/// The reachability of one map version (on a worker thread: the search
/// tries thousands of jumps).
#[derive(Clone, Debug)]
pub struct Checked {
    pub summary128: String,
    pub ok128: bool,
    pub reach128: reach::Reach,
    /// When some rooms are on the 48K.
    pub summary48: Option<String>,
    pub ok48: bool,
    pub reach48: Option<reach::Reach>,
}

/// Search the map for both machines.
pub fn check_reach(doc: &Document, m: &MapItem) -> Result<Checked, String> {
    if let Some(st) = m.kind.later() {
        return Err(format!("{} maps: physics in {st}", m.kind.word()));
    }
    if !m.kind.physics() {
        return Err(format!("{} maps have no platform physics: no reachability", m.kind.word()));
    }
    let r = reach::reach(doc, m, false)?;
    let ok128 = r.all_rooms(m, false) && r.missed_items().is_empty();
    let summary128 = r.summary(m, false);
    let (summary48, ok48, reach48) = if m.rooms.iter().any(|x| x.on48) {
        let r4 = reach::reach(doc, m, true)?;
        let ok = r4.all_rooms(m, true) && r4.missed_items().iter().all(|(room, _)| !m.rooms[*room].on48);
        (Some(r4.summary(m, true)), ok, Some(r4))
    } else {
        (None, true, None)
    };
    Ok(Checked { summary128, ok128, reach128: r, summary48, ok48, reach48 })
}

/// One search at a time on a worker; the newest version asked for runs
/// next.
#[derive(Default)]
struct ReachJob {
    running: Option<(u64, Receiver<Result<Checked, String>>)>,
    done: Option<(u64, Result<Checked, String>)>,
    wanted: Option<(u64, Document, MapItem)>,
}

impl ReachJob {
    fn ask(&mut self, key: u64, doc: &Document, m: &MapItem) {
        if self.done.as_ref().is_some_and(|d| d.0 == key) || self.running.as_ref().is_some_and(|r| r.0 == key) {
            return;
        }
        if self.wanted.as_ref().is_some_and(|w| w.0 == key) {
            return;
        }
        self.wanted = Some((key, doc.clone(), m.clone()));
        self.start();
    }

    fn start(&mut self) {
        if self.running.is_some() {
            return;
        }
        let Some((key, doc, m)) = self.wanted.take() else { return };
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new().name("map-reach".into()).spawn(move || {
            let _ = tx.send(check_reach(&doc, &m));
        });
        match spawned {
            Ok(_) => self.running = Some((key, rx)),
            Err(_) => self.done = Some((key, Err("no thread for the reachability check".into()))),
        }
    }

    /// Results (call every frame); true when one came in.
    fn poll(&mut self) -> bool {
        let Some((key, rx)) = &self.running else { return false };
        match rx.try_recv() {
            Ok(r) => {
                self.done = Some((*key, r));
                self.running = None;
                self.start();
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.done = Some((*key, Err("the reachability check stopped".into())));
                self.running = None;
                self.start();
                true
            }
        }
    }

    fn busy(&self) -> bool {
        self.running.is_some() || self.wanted.is_some()
    }

    fn result(&self, key: u64) -> Option<&Result<Checked, String>> {
        self.done.as_ref().filter(|d| d.0 == key).map(|d| &d.1)
    }

    /// The latest result, of this version or an older one (shown greyed
    /// while the new one runs).
    fn latest(&self) -> Option<(u64, &Result<Checked, String>)> {
        self.done.as_ref().map(|d| (d.0, &d.1))
    }

    /// Wait for the work asked (tests and headless screenshots).
    #[cfg_attr(not(test), allow(dead_code))]
    fn settle(&mut self) {
        for _ in 0..4 {
            let Some((key, rx)) = &self.running else { return };
            let key = *key;
            match rx.recv_timeout(Duration::from_secs(120)) {
                Ok(r) => self.done = Some((key, r)),
                Err(_) => self.done = Some((key, Err("the reachability check took too long".into()))),
            }
            self.running = None;
            self.start();
        }
    }
}

/// The arcs' kinds in `reach::Sim::arcs`'s order: (direction, held, run-up).
fn arc_kinds() -> Vec<(u8, bool, bool)> {
    let mut v = Vec::new();
    for dir in [phys::RIGHT, phys::LEFT, 0] {
        for hold in [true, false] {
            for run in [false, true] {
                if run && dir == 0 {
                    continue;
                }
                v.push((dir, hold, run));
            }
        }
    }
    v
}

/// What the entity layer draws for a type: its box in pixels.
fn ent_size(m: &MapItem, kind: &str) -> (f32, f32) {
    match m.etype(kind).map(|t| t.class) {
        Some(EntClass::Spawn) => (m.physics.body_w as f32, m.physics.body_h as f32),
        Some(EntClass::Platform) => (24.0, 8.0),
        Some(EntClass::Actor) => (16.0, 16.0),
        _ => (8.0, 8.0),
    }
}

fn class_colour(c: Option<EntClass>) -> Color32 {
    match c {
        Some(EntClass::Spawn) => theme::BLUISH_GREEN,
        Some(EntClass::Actor) => theme::VERMILION,
        Some(EntClass::Trigger) => theme::PURPLE,
        Some(EntClass::Exit) => theme::SKY,
        Some(EntClass::Item) => theme::YELLOW,
        Some(EntClass::Platform) => theme::ORANGE,
        None => theme::ERROR,
    }
}

/// The flag letters of a cell (S solid, P platform, L ladder, H hazard,
/// / and \ slopes).
pub fn flag_letters(f: u8) -> String {
    let mut s = String::new();
    for (bit, l) in [(map::SOLID, 'S'), (map::PLATFORM, 'P'), (map::LADDER, 'L'), (map::HAZARD, 'H'), (map::SLOPE_R, '/'), (map::SLOPE_L, '\\')] {
        if f & bit != 0 {
            s.push(l);
        }
    }
    s
}

/// A drag of an entity: which, and the grab point from its corner.
#[derive(Clone, Copy, Debug)]
struct EntDrag {
    index: usize,
    off: (i32, i32),
}

/// New rooms from a description (`map::make`).
struct MakeForm {
    description: String,
    rooms: usize,
    rooms48: usize,
    seed: u64,
}

/// The map editor.
pub struct Rooms {
    pub view: View,
    pub mode: Mode,
    /// The selected room.
    pub room: usize,
    /// The meta-tile painted.
    pub brush: char,
    /// The auto-tiling group painted.
    pub group: usize,
    /// The selected tile (flags).
    pub tile: usize,
    /// The entity type placed and the selected entity of the room.
    pub ent_type: String,
    pub ent_sel: Option<usize>,
    /// Overlays.
    pub show_flags: bool,
    pub show_ents: bool,
    pub show_arcs: bool,
    pub show_reach: bool,
    /// Where the arcs start: room and the body's top left (settled).
    pub arcs_from: Option<(usize, i16, i16)>,
    /// The view's rectangle (scripts click in it) and the pixel under the
    /// pointer.
    pub rect: Rect,
    pub hover: Option<(i32, i32)>,
    parsed: Option<(u64, Rc<Result<MapItem, String>>)>,
    exported: Option<(u64, Rc<Result<export::MapExport, String>>)>,
    arcs: Option<(u64, Rc<Vec<reach::Trace>>)>,
    reach: ReachJob,
    tex: CachedTexture,
    world_tex: CachedTexture,
    metas_tex: CachedTexture,
    tiles_tex: CachedTexture,
    last_cell: Option<(i32, i32)>,
    drag: Option<EntDrag>,
    fitted: bool,
    /// A name being typed: (what, text).
    edit: Option<(String, String)>,
    new_type: String,
    rule: [bool; 4],
    make: MakeForm,
    /// The world view's room rectangles (clicks).
    world_rooms: Vec<(usize, Rect)>,
    /// The map last shown (a map opened shows its start room).
    seen: Option<String>,
    /// A scroll map's layer panel and Parallax view.
    pub scroll: super::scrollmap::ScrollUi,
}

impl Default for Rooms {
    fn default() -> Rooms {
        Rooms {
            view: View::Room,
            mode: Mode::Paint,
            room: 0,
            brush: '.',
            group: 0,
            tile: 0,
            ent_type: String::new(),
            ent_sel: None,
            show_flags: false,
            show_ents: true,
            show_arcs: true,
            show_reach: false,
            arcs_from: None,
            rect: Rect::NOTHING,
            hover: None,
            parsed: None,
            exported: None,
            arcs: None,
            reach: ReachJob::default(),
            tex: CachedTexture::default(),
            world_tex: CachedTexture::default(),
            metas_tex: CachedTexture::default(),
            tiles_tex: CachedTexture::default(),
            last_cell: None,
            drag: None,
            fitted: false,
            edit: None,
            new_type: "enemy".into(),
            rule: [false; 4],
            make: MakeForm { description: "4 rooms with ladders".into(), rooms: 4, rooms48: 2, seed: 1 },
            world_rooms: Vec::new(),
            seen: None,
            scroll: Default::default(),
        }
    }
}

/// The selected item's name when it is a map.
fn map_name(s: &Session) -> Option<String> {
    match s.selected_item() {
        Some(Item::Stub(st)) if st.kind == Kind::Map => Some(st.name.clone()),
        _ => None,
    }
}

/// The document's tiles item named `name`.
fn tiles_of<'a>(doc: &'a Document, name: &str) -> Option<&'a TilesItem> {
    doc.items.iter().find_map(|i| match i {
        Item::Tiles(t) if t.name == name => Some(t),
        _ => None,
    })
}

/// Apply a widget's change: a drag is one stroke, anything else a step.
fn edit_map(s: &mut Session, r: &egui::Response, label: &str, m: &MapItem) {
    let op = Op::Put { item: m.to_item(), at: None };
    if r.dragged() {
        s.stroke(label, op);
    } else {
        s.apply(label, op);
    }
}

fn put(s: &mut Session, label: &str, m: &MapItem) -> bool {
    s.apply(label, Op::Put { item: m.to_item(), at: None })
}

fn weak(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).small().color(theme::TEXT_WEAK)
}

fn exit_word(e: &Exit) -> String {
    match e {
        Exit::Auto => "auto".into(),
        Exit::None => "none".into(),
        Exit::Room(r) => r.clone(),
    }
}

const ARROWS: [&str; 4] = ["⏴", "⏵", "⏶", "⏷"];

impl Rooms {
    /// The selected map, parsed (cached by the document's version).
    pub fn current(&mut self, s: &Session) -> Option<Rc<Result<MapItem, String>>> {
        let name = map_name(s)?;
        let key = hash_of(&(s.version, &name));
        if self.parsed.as_ref().is_none_or(|p| p.0 != key) {
            let m = MapItem::find(&s.doc, &name);
            self.parsed = Some((key, Rc::new(m)));
        }
        self.parsed.as_ref().map(|p| p.1.clone())
    }

    /// The selected map when it reads.
    pub fn map(&mut self, s: &Session) -> Option<MapItem> {
        match &*self.current(s)? {
            Ok(m) => Some(m.clone()),
            Err(_) => None,
        }
    }

    /// Keep the selections valid.
    fn fix(&mut self, m: &MapItem) {
        if self.seen.as_deref() != Some(m.name.as_str()) {
            self.seen = Some(m.name.clone());
            self.room = m.room_index(&m.start.0).unwrap_or(0);
            (self.arcs_from, self.ent_sel, self.drag, self.fitted) = (None, None, None, false);
        }
        self.room = self.room.min(m.rooms.len().saturating_sub(1));
        if m.meta(self.brush).is_none() {
            self.brush = m.metas.first().map(|x| x.key).unwrap_or('.');
        }
        if m.etype(&self.ent_type).is_none() {
            self.ent_type = m.types.iter().find(|t| t.class == EntClass::Item).or(m.types.first()).map(|t| t.name.clone()).unwrap_or_default();
        }
        if self.group >= m.autos.len() {
            self.group = 0;
        }
        if let Some(e) = self.ent_sel
            && m.rooms.get(self.room).is_none_or(|r| e >= r.ents.len())
        {
            self.ent_sel = None;
        }
        if self.arcs_from.is_some_and(|(r, ..)| r >= m.rooms.len()) {
            self.arcs_from = None;
        }
        if self.view == View::Parallax && m.kind != map::MapKind::Scroll {
            self.view = View::Room;
        }
    }

    /// The map's export for the cost bar (cached).
    pub fn exported(&mut self, s: &Session, m: &MapItem) -> Rc<Result<export::MapExport, String>> {
        let prefix = s.doc.export.as_ref().map_or("map_".to_string(), |e| e.prefix.clone());
        let key = hash_of(&(s.version, &m.name, &prefix));
        if self.exported.as_ref().is_none_or(|e| e.0 != key) {
            self.exported = Some((key, Rc::new(export::export(&s.doc, m, &prefix, &m.banks))));
        }
        self.exported.as_ref().expect("export").1.clone()
    }

    /// The reachability of this version: ask for it (on the worker).
    pub fn ask_reach(&mut self, s: &Session, m: &MapItem) {
        let key = hash_of(&(s.version, &m.name));
        if m.kind.physics() {
            self.reach.ask(key, &s.doc, m);
        }
    }

    /// Wait for the reachability search (tests, screenshots).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn settle(&mut self) {
        self.reach.settle();
    }

    /// The reachability of this version, when known.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn reached(&self, s: &Session, m: &MapItem) -> Option<&Result<Checked, String>> {
        self.reach.result(hash_of(&(s.version, &m.name)))
    }

    /// The arcs from `arcs_from` (cached).
    pub fn arcs(&mut self, s: &Session, m: &MapItem) -> Rc<Vec<reach::Trace>> {
        let Some((r, x, y)) = self.arcs_from.filter(|_| m.kind.physics()) else { return Rc::new(Vec::new()) };
        let key = hash_of(&(s.version, &m.name, r, x, y));
        if self.arcs.as_ref().is_none_or(|a| a.0 != key) {
            // Settled again: the standing body with its flags (on the ground).
            let traces = reach::Sim::new(&s.doc, m, false)
                .map(|sim| match sim.settle(r, x, y) {
                    Some((sr, b)) => sim.arcs(sr, b),
                    None => Vec::new(),
                })
                .unwrap_or_default();
            self.arcs = Some((key, Rc::new(traces)));
        }
        self.arcs.as_ref().expect("arcs").1.clone()
    }

    /// Start the arcs where a body with its feet at (fx, fy) of the room
    /// comes to stand (it falls to the floor). False: no floor there.
    pub fn arcs_at(&mut self, s: &mut Session, m: &MapItem, fx: i32, fy: i32) -> bool {
        if !m.kind.physics() {
            s.note(Status::Warn, format!("{} maps have no platform physics: no jump arcs", m.kind.word()));
            return false;
        }
        let p = &m.physics;
        let (x, y) = ((fx - p.body_w as i32 / 2) as i16, (fy - p.body_h as i32) as i16);
        let settled = reach::Sim::new(&s.doc, m, false).ok().and_then(|sim| sim.settle(self.room, x, y));
        match settled {
            Some((r, b)) => {
                self.arcs_from = Some((r, b.x, b.y));
                self.show_arcs = true;
                if r != self.room {
                    self.room = r;
                }
                s.note(Status::Info, format!("Jump arcs from {} at {},{}", m.rooms[r].name, b.x, b.y));
                true
            }
            None => {
                s.note(Status::Warn, "No floor below there (or a hazard): click above a floor, platform or ladder");
                false
            }
        }
    }

    // ---- edits (each one undo step; a drag one stroke) ----

    /// Paint the brush on cells of the selected room.
    pub fn paint(&mut self, s: &mut Session, m: &MapItem, cells: &[(i32, i32)], stroke: bool) {
        let (w, h) = (m.size.0 as i32, m.size.1 as i32);
        let mut n = m.clone();
        let mut changed = false;
        for &(x, y) in cells {
            if x >= 0 && y >= 0 && x < w && y < h {
                let c = &mut n.rooms[self.room].cells[(y * w + x) as usize];
                if *c != self.brush {
                    *c = self.brush;
                    changed = true;
                }
            }
        }
        if changed {
            let label = format!("Paint '{}' in {}", self.brush, m.rooms[self.room].name);
            let op = Op::Put { item: n.to_item(), at: None };
            if stroke {
                s.stroke(&label, op);
            } else {
                s.apply(&label, op);
            }
        }
    }

    /// Auto-tile the group at cells of the selected room.
    pub fn auto(&mut self, s: &mut Session, m: &MapItem, cells: &[(i32, i32)], stroke: bool) {
        if m.autos.get(self.group).is_none_or(|g| g.rules.is_empty()) {
            s.note(Status::Warn, "No auto-tiling group with rules: add one under Auto-tiling");
            return;
        }
        let (w, h) = (m.size.0 as i32, m.size.1 as i32);
        let mut n = m.clone();
        for &(x, y) in cells {
            if x >= 0 && y >= 0 && x < w && y < h {
                tools::auto_paint(&mut n, self.room, self.group, x as usize, y as usize);
            }
        }
        if n.rooms[self.room].cells != m.rooms[self.room].cells {
            let label = format!("Auto-tile {} in {}", m.autos[self.group].name, m.rooms[self.room].name);
            let op = Op::Put { item: n.to_item(), at: None };
            if stroke {
                s.stroke(&label, op);
            } else {
                s.apply(&label, op);
            }
        }
    }

    /// Fill from a cell.
    pub fn fill(&mut self, s: &mut Session, m: &MapItem, x: usize, y: usize) {
        let cells = flood_cells(m, self.room, x, y);
        let mut n = m.clone();
        for (cx, cy) in cells {
            n.rooms[self.room].cells[cy * m.size.0 + cx] = self.brush;
        }
        if n != *m {
            put(s, &format!("Fill '{}' in {}", self.brush, m.rooms[self.room].name), &n);
        }
    }

    /// Place an entity of the chosen type at x, y (its top left).
    pub fn place(&mut self, s: &mut Session, m: &MapItem, x: i32, y: i32) {
        if m.etype(&self.ent_type).is_none() {
            s.note(Status::Warn, "No entity type: add one under Entities");
            return;
        }
        let mut n = m.clone();
        let ents = &mut n.rooms[self.room].ents;
        ents.push(Entity { kind: self.ent_type.clone(), x: x.clamp(0, 255) as u8, y: y.clamp(0, 255) as u8, param: 0 });
        let k = ents.len() - 1;
        if put(s, &format!("Place {} in {}", self.ent_type, m.rooms[self.room].name), &n) {
            self.ent_sel = Some(k);
        }
    }

    /// The entity under a pixel of the selected room (the topmost).
    fn ent_at(&self, m: &MapItem, px: i32, py: i32) -> Option<usize> {
        let r = m.rooms.get(self.room)?;
        r.ents.iter().enumerate().rev().find(|(_, e)| {
            let (w, h) = ent_size(m, &e.kind);
            let (x, y) = (e.x as f32, e.y as f32);
            (px as f32) >= x - 1.0 && (px as f32) < x + w.max(4.0) + 1.0 && (py as f32) >= y - 1.0 && (py as f32) < y + h.max(4.0) + 1.0
        })
        .map(|(i, _)| i)
    }

    pub fn delete_entity(&mut self, s: &mut Session, m: &MapItem) {
        let Some(k) = self.ent_sel else { return };
        let mut n = m.clone();
        if k < n.rooms[self.room].ents.len() {
            let e = n.rooms[self.room].ents.remove(k);
            put(s, &format!("Delete {} from {}", e.kind, m.rooms[self.room].name), &n);
            self.ent_sel = None;
        }
    }

    /// The start: the body's feet at (fx, fy) of the selected room.
    pub fn set_start(&mut self, s: &mut Session, m: &MapItem, fx: i32, fy: i32) {
        let mut n = m.clone();
        let p = &m.physics;
        let (x, y) = ((fx - p.body_w as i32 / 2).clamp(0, 255) as u8, (fy - p.body_h as i32).clamp(0, 255) as u8);
        n.start = (m.rooms[self.room].name.clone(), x, y);
        put(s, &format!("Start in {} at {x},{y}", m.rooms[self.room].name), &n);
    }

    /// Where Play from here starts: the arcs' standing place in this room,
    /// else the start when it is here, else the room's first spawn, else
    /// the top left of its map (the game lets the player fall).
    pub fn here(&self, m: &MapItem) -> (usize, u8, u8) {
        let r = self.room.min(m.rooms.len().saturating_sub(1));
        if m.rooms.is_empty() {
            return (0, 16, 16);
        }
        if let Some((ar, x, y)) = self.arcs_from
            && ar == r
        {
            return (r, x.clamp(0, 255) as u8, y.clamp(0, 255) as u8);
        }
        if m.room_index(&m.start.0) == Some(r) {
            return (r, m.start.1, m.start.2);
        }
        if let Some(e) = m.rooms[r].ents.iter().find(|e| m.etype(&e.kind).is_some_and(|t| t.class == EntClass::Spawn)) {
            return (r, e.x, e.y);
        }
        (r, 16, (m.top_row() * 8 + 8) as u8)
    }

    /// Play from here: build the game with the document as edited, start
    /// in this room, run it in the studio's machine.
    pub fn play(&mut self, s: &mut Session, m: &MapItem) -> bool {
        if !m.kind.physics() {
            s.note(Status::Warn, format!("{} maps have no platform physics: no Play from here (run the game instead)", m.kind.word()));
            return false;
        }
        let Some(dir) = s.project().map(Path::to_path_buf) else {
            s.note(Status::Error, "Play from here builds the open game project: open it first (Project > Open…)");
            return false;
        };
        let (r, x, y) = self.here(m);
        match play_build(&dir, &s.doc, m, r, (x, y)) {
            Ok((name, data, model, note)) => {
                let text = format!("Playing {} from {x},{y} on the {} ({name}, as edited; nothing saved)", m.rooms[r].name, model.name());
                match note {
                    Some(n) => s.note(Status::Warn, format!("{text}; {n}")),
                    None => s.note(Status::Ok, text),
                }
                s.play = Some((name, data, model));
                true
            }
            Err(e) => {
                s.note(Status::Error, e);
                false
            }
        }
    }

    // ---- the central views ----

    fn header(&mut self, ui: &mut egui::Ui, s: &mut Session, m: &MapItem) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.view, View::Room, RichText::new("Room").strong()).on_hover_text("Edit the selected room");
            ui.selectable_value(&mut self.view, View::World, RichText::new("World").strong()).on_hover_text("Every room on its grid place and the links between them (W)");
            if m.kind == map::MapKind::Scroll {
                ui.selectable_value(&mut self.view, View::Parallax, RichText::new("Parallax").strong()).on_hover_text("The layers as the Kit shows them at a camera x; Play moves the camera");
            }
            ui.separator();
            let mut pick = self.room;
            egui::ComboBox::from_id_salt("map-room-pick")
                .selected_text(m.rooms.get(self.room).map_or(String::new(), |r| format!("{} ({},{})", r.name, r.at.0, r.at.1)))
                .width(120.0)
                .show_ui(ui, |ui| {
                    for (i, r) in m.rooms.iter().enumerate() {
                        let t = if r.title.is_empty() { r.name.clone() } else { format!("{}: {}", r.name, r.title) };
                        ui.selectable_value(&mut pick, i, t);
                    }
                })
                .response
                .on_hover_text("The room shown (, and . step through them)");
            if pick != self.room {
                self.go(pick);
            }
            ui.separator();
            ui.toggle_value(&mut self.show_flags, "Flags").on_hover_text("Each cell's tile flags: S solid, P platform, L ladder, H hazard (hatched), / \\ slopes (F)");
            ui.toggle_value(&mut self.show_ents, "Entities").on_hover_text("The entity layer and the start (E)");
            if m.kind.physics() {
                ui.toggle_value(&mut self.show_arcs, "Arcs").on_hover_text("The jump arcs from the place clicked in Jump arcs mode (J)");
                ui.toggle_value(&mut self.show_reach, "Reach").on_hover_text("Where the reachability search stood, and items out of reach (R)");
                ui.separator();
                if ui.button("▶ Play from here").on_hover_text("Build the game with this file as edited (nothing is saved), starting in this room at the clicked place or the start, and run it in the studio's machine").clicked() {
                    self.play(s, m);
                }
            }
            if let Some(st) = m.kind.later() {
                ui.label(theme::status_text(Status::Warn, format!("{} map: edited here; its export and physics are built in {st}", m.kind.word())));
            }
            if m.kind == map::MapKind::Scroll {
                ui.label(weak(super::scrollmap::note(m)));
            }
        });
    }

    /// Go to room `r`.
    pub fn go(&mut self, r: usize) {
        if r != self.room {
            self.room = r;
            self.ent_sel = None;
            self.drag = None;
        }
    }

    /// Fit the zoom: the largest step showing the whole screen.
    fn fit(&mut self, cv: &mut CanvasState, rect: Rect) {
        if (!self.fitted || cv.fit_pending) && rect.height() > 140.0 {
            let room = rect.size() - vec2(2.0, 2.0) * MARGIN;
            cv.view.zoom = ZOOMS.iter().rev().find(|&&z| SCREEN_W * z <= room.x && SCREEN_H * z <= room.y).copied().unwrap_or(1.0);
            cv.view.pan = Vec2::ZERO;
            cv.fit_pending = false;
            self.fitted = true;
        }
    }

    fn room_view(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, m: &MapItem) {
        let status_h = ui.text_style_height(&egui::TextStyle::Small) + 8.0;
        let avail = ui.available_size() - vec2(0.0, status_h);
        let (rect, _) = ui.allocate_exact_size(vec2(avail.x.max(160.0), avail.y.max(140.0)), Sense::hover());
        let resp = ui.interact(rect, canvas::canvas_id(), Sense::click_and_drag());
        cv.rect = rect;
        self.rect = rect;
        self.fit(cv, rect);
        if resp.clicked() || resp.drag_started() || resp.secondary_clicked() {
            resp.request_focus();
        }
        cv.focused = resp.has_focus() || (resp.hovered() && ui.memory(|mm| mm.focused().is_none()));
        let size = |z: f32| vec2(SCREEN_W * z, SCREEN_H * z);
        let origin_of = |pan: Vec2, z: f32| (rect.center() - size(z) / 2.0 + pan).round();
        let mut origin = origin_of(cv.view.pan, cv.view.zoom);
        if resp.hovered() {
            let wheel = ui.input(|i| i.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum::<f32>());
            if wheel != 0.0
                && let Some(p) = resp.hover_pos()
            {
                let before = cv.view.zoom;
                cv.zoom_step(if wheel > 0.0 { 1 } else { -1 });
                let after = cv.view.zoom;
                if after != before {
                    let o_new = p - (p - origin) * (after / before);
                    cv.view.pan = o_new - (rect.center() - size(after) / 2.0);
                    origin = origin_of(cv.view.pan, after);
                }
            }
        }
        let z = cv.view.zoom;
        let to_px = |p: Pos2| (((p.x - origin.x) / z).floor() as i32, ((p.y - origin.y) / z).floor() as i32);
        self.hover = resp.hover_pos().map(to_px);
        let (w, h) = (m.size.0 as i32, m.size.1 as i32);
        let top = m.top_row() as i32 * 8;
        let cell_of = |(px, py): (i32, i32)| -> Option<(i32, i32)> {
            let (cx, cy) = (px.div_euclid(16), (py - top).div_euclid(16));
            (px >= 0 && py >= top && cx < w && cy < h).then_some((cx, cy))
        };

        // Input.
        let (primary, secondary, middle, alt, space) =
            ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down(), i.pointer.middle_down(), i.modifiers.alt, i.key_down(egui::Key::Space)));
        let pos = ui.input(|i| i.pointer.interact_pos()).map(to_px);
        let panning = middle || (space && cv.focused);
        let exits = self.exit_labels(ui, m, origin, z);
        let exit_hit = resp.clicked().then(|| resp.interact_pointer_pos()).flatten().and_then(|p| exits.iter().find(|(r, _)| r.contains(p)).map(|x| x.1));
        // A press on an exit's label is not a paint stroke.
        let on_label = self.last_cell.is_none() && self.drag.is_none() && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| exits.iter().any(|(r, _)| r.contains(p)));
        if panning && resp.dragged() {
            cv.view.pan += resp.drag_delta();
        } else if let Some(hit) = exit_hit {
            if let Some(t) = hit {
                self.go(t);
            }
        } else if !on_label && m.rooms.get(self.room).is_some() {
            let painting = matches!(self.mode, Mode::Paint | Mode::Fill | Mode::Auto | Mode::Pick);
            if painting && (resp.secondary_clicked() || (alt && resp.clicked())) {
                if let Some((cx, cy)) = pos.and_then(cell_of) {
                    self.brush = m.rooms[self.room].cells[(cy * w + cx) as usize];
                    s.note(Status::Info, format!("Brush: meta-tile '{}'", self.brush));
                }
            } else {
                self.mouse(s, m, &resp, primary, pos, &cell_of);
            }
        }
        if !primary && !secondary {
            let (a, b) = (self.last_cell.take(), self.drag.take());
            if a.is_some() || b.is_some() {
                s.end_stroke();
            }
        }

        // The picture (as the document is now: the input may have changed it).
        let m = match self.map(s) {
            Some(n) => n,
            None => m.clone(),
        };
        let m = &m;
        if m.rooms.get(self.room).is_none() {
            return;
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let tiles = tiles_of(&s.doc, &m.tiles);
        let key = hash_of(&(s.version, &m.name, self.room, s.vision.word()));
        let (vision, room) = (s.vision, self.room);
        let tex = self.tex.get(ui.ctx(), "map-room", key, || {
            let pic = room_picture(m, tiles, room);
            if vision == zx_assets::cvd::Vision::Normal { pic } else { zx_assets::cvd::simulate(&pic, vision) }
        });
        let pic = Rect::from_min_size(origin, size(z));
        p.image(tex.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        p.rect_stroke(pic.expand(1.0), 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
        let at = |x: f32, y: f32| pos2(origin.x + x * z, origin.y + y * z);
        if top > 0 {
            let band = Rect::from_min_max(at(0.0, 0.0), at(256.0, top as f32));
            canvas::hatch(&p, band, theme::LINE, 10.0);
            let g = p.layout_no_wrap(format!("HUD: rows 0–{} (the game's own)", top / 8 - 1), FontId::proportional(12.0), theme::TEXT_WEAK);
            p.galley(band.center() - g.size() / 2.0, g, theme::TEXT_WEAK);
        }

        // The grid (the toolbar's grid button): meta-tiles, and cells.
        if cv.view.grid != Grid::Off {
            let fine = Stroke::new(1.0, Color32::from_white_alpha(30));
            let meta = Stroke::new(1.0, theme::ACCENT_TEXT.gamma_multiply(0.45));
            if cv.view.grid == Grid::PixelsCells && z >= 3.0 {
                for x in 0..=w * 2 {
                    p.line_segment([at(x as f32 * 8.0, top as f32), at(x as f32 * 8.0, (top + h * 16) as f32)], fine);
                }
                for y in 0..=h * 2 {
                    p.line_segment([at(0.0, (top + y * 8) as f32), at((w * 16) as f32, (top + y * 8) as f32)], fine);
                }
            }
            for x in 0..=w {
                p.line_segment([at(x as f32 * 16.0, top as f32), at(x as f32 * 16.0, (top + h * 16) as f32)], meta);
            }
            for y in 0..=h {
                p.line_segment([at(0.0, (top + y * 16) as f32), at((w * 16) as f32, (top + y * 16) as f32)], meta);
            }
        }

        // Flags: letters per cell, hazards hatched (not colour alone).
        if self.show_flags
            && let Ok(tf) = export::tile_flags(&s.doc, m)
        {
            let world = export::room_world(m, self.room, &tf);
            let font = FontId::monospace((z * 4.0).clamp(7.0, 13.0));
            for cy in (top / 8) as usize..24 {
                for cx in 0..32usize {
                    let f = world.flags[cy * 32 + cx] & !(map::ANIM | map::USER);
                    if f == 0 {
                        continue;
                    }
                    let r = Rect::from_min_size(at(cx as f32 * 8.0, cy as f32 * 8.0), vec2(8.0 * z, 8.0 * z));
                    if f & map::HAZARD != 0 {
                        canvas::hatch(&p, r.shrink(1.0), theme::ERROR, (z * 2.0).max(4.0));
                    } else {
                        p.rect_stroke(r.shrink(1.0), 0.0, Stroke::new(1.0, theme::YELLOW.gamma_multiply(0.7)), StrokeKind::Inside);
                    }
                    if z * 8.0 >= 14.0 {
                        let g = p.layout_no_wrap(flag_letters(f), font.clone(), Color32::WHITE);
                        let br = Rect::from_min_size(r.min + vec2(1.0, 1.0), g.size() + vec2(2.0, 0.0));
                        p.rect_filled(br, 1.0, Color32::from_black_alpha(170));
                        p.galley(br.min + vec2(1.0, 0.0), g, Color32::WHITE);
                    }
                }
            }
        }

        // Reachability: standing places found, items out of reach.
        let reach_key = hash_of(&(s.version, &m.name));
        if self.show_reach {
            self.ask_reach(s, m);
        }
        if self.show_reach
            && let Some(Ok(c)) = self.reach.result(reach_key)
        {
            let bw = m.physics.body_w as f32;
            let bh = m.physics.body_h as f32;
            for &(r, x, y) in &c.reach128.places {
                if r == self.room {
                    let foot = at(x as f32 + bw / 2.0, y as f32 + bh);
                    p.line_segment([foot - vec2(2.0 * z, 0.0), foot + vec2(2.0 * z, 0.0)], Stroke::new(2.0, theme::BLUISH_GREEN));
                }
            }
            for (r, e) in c.reach128.missed_items() {
                if r == self.room
                    && let Some(en) = m.rooms[r].ents.get(e)
                {
                    let rr = Rect::from_min_size(at(en.x as f32, en.y as f32), vec2(8.0 * z, 8.0 * z)).expand(3.0);
                    p.rect_stroke(rr, 0.0, Stroke::new(2.5, theme::ERROR), StrokeKind::Outside);
                    p.text(rr.right_top() + vec2(2.0, -2.0), Align2::LEFT_BOTTOM, "✖ out of reach", FontId::proportional(12.0), theme::ERROR);
                }
            }
        }

        // The entity layer and the start.
        if self.show_ents {
            for (i, e) in m.rooms[self.room].ents.iter().enumerate() {
                let (ew, eh) = ent_size(m, &e.kind);
                let r = Rect::from_min_size(at(e.x as f32, e.y as f32), vec2(ew * z, eh * z));
                let c = class_colour(m.etype(&e.kind).map(|t| t.class));
                let sel = self.ent_sel == Some(i);
                p.rect_filled(r, 1.0, c.gamma_multiply(0.25));
                p.rect_stroke(r, 1.0, Stroke::new(if sel { 3.0 } else { 1.5 }, if sel { Color32::WHITE } else { c }), StrokeKind::Outside);
                let g = p.layout_no_wrap(e.kind.clone(), FontId::proportional(11.0), Color32::WHITE);
                let lr = Rect::from_min_size(r.left_top() - vec2(0.0, g.size().y + 2.0), g.size() + vec2(4.0, 0.0));
                p.rect_filled(lr, 2.0, Color32::from_black_alpha(170));
                p.galley(lr.min + vec2(2.0, 0.0), g, c);
            }
            if m.room_index(&m.start.0) == Some(self.room) {
                let r = Rect::from_min_size(at(m.start.1 as f32, m.start.2 as f32), vec2(m.physics.body_w as f32 * z, m.physics.body_h as f32 * z));
                p.rect_stroke(r, 0.0, Stroke::new(2.0, theme::BLUISH_GREEN), StrokeKind::Outside);
                let g = p.layout_no_wrap("START".to_string(), FontId::proportional(11.0), theme::BLUISH_GREEN);
                let lr = Rect::from_min_size(r.left_top() - vec2(0.0, g.size().y + 3.0), g.size() + vec2(4.0, 0.0));
                p.rect_filled(lr, 2.0, Color32::from_black_alpha(190));
                p.galley(lr.min + vec2(2.0, 0.0), g, theme::BLUISH_GREEN);
            }
        }

        // Jump arcs: held solid, tapped dashed; a run-up thicker.
        if self.show_arcs && self.arcs_from.is_some_and(|a| a.0 == self.room) {
            let traces = self.arcs(s, m);
            let (bw, bh) = (m.physics.body_w as f32, m.physics.body_h as f32);
            for (t, (dir, hold, run)) in traces.iter().zip(arc_kinds()) {
                let colour = match dir {
                    phys::RIGHT => theme::ORANGE,
                    phys::LEFT => theme::SKY,
                    _ => theme::YELLOW,
                };
                let stroke = Stroke::new(if run { 2.5 } else { 1.5 }, colour);
                let mut seg: Vec<Pos2> = Vec::new();
                let mut segs = Vec::new();
                for (r, b) in &t.frames {
                    if *r == self.room {
                        seg.push(at(b.x as f32 + bw / 2.0, b.y as f32 + bh / 2.0));
                    } else if !seg.is_empty() {
                        segs.push(std::mem::take(&mut seg));
                    }
                }
                segs.push(seg);
                for sg in segs.iter().filter(|x| x.len() > 1) {
                    if hold {
                        p.line(sg.clone(), stroke);
                    } else {
                        p.extend(Shape::dashed_line(sg, stroke, 5.0, 4.0));
                    }
                }
                if let Some((r, b)) = t.frames.last()
                    && *r == self.room
                {
                    let end = at(b.x as f32 + bw / 2.0, b.y as f32 + bh / 2.0);
                    if t.died {
                        p.text(end, Align2::CENTER_CENTER, "✖", FontId::proportional(14.0), theme::ERROR);
                    } else {
                        p.circle_stroke(end, 3.0, Stroke::new(1.5, colour));
                    }
                }
            }
            if let Some((_, x, y)) = self.arcs_from {
                let r = Rect::from_min_size(at(x as f32, y as f32), vec2(bw * z, bh * z));
                p.rect_stroke(r, 0.0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
            }
        }

        // The exits round the edges (click one to go there).
        for (r, (text, _)) in exits.iter().zip(self.exit_texts(m)) {
            p.rect_filled(r.0, 3.0, Color32::from_black_alpha(190));
            p.text(r.0.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.0), if r.1.is_some() { theme::ACCENT_TEXT } else { theme::TEXT_WEAK });
        }

        // The cell under the pointer, and the brush.
        if let Some((cx, cy)) = self.hover.and_then(cell_of) {
            let r = Rect::from_min_size(at(cx as f32 * 16.0, (top + cy * 16) as f32), vec2(16.0 * z, 16.0 * z));
            if matches!(self.mode, Mode::Paint | Mode::Fill | Mode::Auto | Mode::Pick) {
                p.rect_stroke(r, 0.0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
                p.rect_stroke(r.expand(2.0), 0.0, Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
            }
        }
        if cv.focused {
            p.rect_stroke(rect, 0.0, Stroke::new(1.5, theme::ACCENT_TEXT.gamma_multiply(0.7)), StrokeKind::Inside);
        }
        let label = format!("Room view: {} of map {}, zoom ×{}, mode {}", m.rooms[self.room].name, m.name, z as u32, self.mode.name());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &label));
        self.status_line(ui, s, m, z);
    }

    /// What each exit of the room says: (text, the room it leads to).
    fn exit_texts(&self, m: &MapItem) -> Vec<(String, Option<usize>)> {
        (0..4)
            .map(|d| {
                let t128 = m.exit_target(self.room, d, false);
                let t48 = m.exit_target(self.room, d, true);
                let name = |t: Option<usize>| t.map_or("closed".to_string(), |t| m.rooms[t].name.clone());
                let mut text = format!("{} {}", ARROWS[d], name(t128));
                if m.rooms[self.room].on48 && t48 != t128 {
                    text += &format!(" (48K: {})", name(t48));
                }
                (text, t128)
            })
            .collect()
    }

    /// The exits' label rectangles round the picture.
    fn exit_labels(&self, ui: &egui::Ui, m: &MapItem, origin: Pos2, z: f32) -> Vec<(Rect, Option<usize>)> {
        if self.room >= m.rooms.len() {
            return Vec::new();
        }
        let top = m.top_row() as f32 * 8.0;
        let pic = Rect::from_min_size(origin, vec2(SCREEN_W * z, SCREEN_H * z));
        let mid_y = origin.y + (top + (SCREEN_H - top) / 2.0) * z;
        self.exit_texts(m)
            .into_iter()
            .enumerate()
            .map(|(d, (text, t))| {
                let g = ui.painter().layout_no_wrap(text, FontId::proportional(12.0), Color32::WHITE);
                let sz = g.size() + vec2(10.0, 4.0);
                let c = match d {
                    0 => pos2(pic.left() + sz.x / 2.0 + 2.0, mid_y),
                    1 => pos2(pic.right() - sz.x / 2.0 - 2.0, mid_y),
                    2 => pos2(pic.center().x, origin.y + top * z + sz.y / 2.0 + 2.0),
                    _ => pos2(pic.center().x, pic.bottom() - sz.y / 2.0 - 2.0),
                };
                (Rect::from_center_size(c, sz), t)
            })
            .collect()
    }

    /// The mouse in the room, by mode.
    fn mouse(&mut self, s: &mut Session, m: &MapItem, resp: &egui::Response, primary: bool, pos: Option<(i32, i32)>, cell_of: &dyn Fn((i32, i32)) -> Option<(i32, i32)>) {
        let Some(at) = pos else { return };
        match self.mode {
            Mode::Paint | Mode::Auto => {
                if !resp.is_pointer_button_down_on() || !primary {
                    return;
                }
                let Some(c) = cell_of(at) else { return };
                let path = match self.last_cell {
                    Some(l) if l != c => canvas::line(l, c),
                    Some(_) => return,
                    None => vec![c],
                };
                self.last_cell = Some(c);
                if self.mode == Mode::Paint {
                    self.paint(s, m, &path, true);
                } else {
                    self.auto(s, m, &path, true);
                }
            }
            Mode::Fill => {
                if resp.clicked()
                    && let Some((cx, cy)) = cell_of(at)
                {
                    self.fill(s, m, cx as usize, cy as usize);
                }
            }
            Mode::Pick => {
                if resp.clicked()
                    && let Some((cx, cy)) = cell_of(at)
                {
                    self.brush = m.rooms[self.room].cells[cy as usize * m.size.0 + cx as usize];
                    self.mode = Mode::Paint;
                }
            }
            Mode::Entity => {
                if resp.drag_started() {
                    self.drag = self.ent_at(m, at.0, at.1).map(|i| {
                        self.ent_sel = Some(i);
                        let e = &m.rooms[self.room].ents[i];
                        EntDrag { index: i, off: (at.0 - e.x as i32, at.1 - e.y as i32) }
                    });
                }
                if let Some(d) = self.drag
                    && resp.dragged()
                    && let Some(e) = m.rooms[self.room].ents.get(d.index)
                {
                    let (x, y) = ((at.0 - d.off.0).clamp(0, 255) as u8, (at.1 - d.off.1).clamp(0, 255) as u8);
                    if (x, y) != (e.x, e.y) {
                        let mut n = m.clone();
                        n.rooms[self.room].ents[d.index].x = x;
                        n.rooms[self.room].ents[d.index].y = y;
                        s.stroke(&format!("Move {} in {}", e.kind, m.rooms[self.room].name), Op::Put { item: n.to_item(), at: None });
                    }
                }
                if resp.clicked() {
                    match self.ent_at(m, at.0, at.1) {
                        Some(i) => self.ent_sel = Some(i),
                        None => self.place(s, m, at.0, at.1),
                    }
                }
            }
            Mode::Start => {
                if resp.clicked() {
                    self.set_start(s, m, at.0, at.1);
                }
            }
            Mode::Arcs => {
                if resp.clicked() {
                    self.arcs_at(s, m, at.0, at.1);
                }
            }
        }
    }

    fn status_line(&self, ui: &mut egui::Ui, s: &Session, m: &MapItem, z: f32) {
        let mut parts = Vec::new();
        let top = m.top_row() as i32 * 8;
        if let Some((x, y)) = self.hover.filter(|&(x, y)| (0..256).contains(&x) && (0..192).contains(&y)) {
            parts.push(format!("x {x} y {y}"));
            if y >= top && x < m.size.0 as i32 * 16 && y < top + m.size.1 as i32 * 16 {
                let (cx, cy) = (x / 16, (y - top) / 16);
                let key = m.rooms[self.room].cells[cy as usize * m.size.0 + cx as usize];
                parts.push(format!("meta-tile {cx},{cy} '{key}'"));
                if let Some(mt) = m.meta(key) {
                    let k = ((y - top) / 8 % 2 * 2 + x / 8 % 2) as usize;
                    let tile = mt.tiles[k];
                    let flags = tiles_of(&s.doc, &m.tiles).and_then(|t| t.tiles.get(tile as usize)).map(|t| t.flags.join(" ")).unwrap_or_default();
                    parts.push(format!("tile {tile}{}", if flags.is_empty() { String::new() } else { format!(" ({flags})") }));
                    let (ink, paper) = attr_colours(mt.attrs[k]);
                    parts.push(format!("ink {} paper {}{}", ink & 7, paper & 7, if mt.attrs[k] & 64 != 0 { " bright" } else { "" }));
                }
            } else if y < top {
                parts.push("the HUD rows (not the map)".into());
            }
        }
        let r = &m.rooms[self.room];
        parts.push(format!("room {} at {},{}{}", r.name, r.at.0, r.at.1, if r.on48 { ", on the 48K" } else { ", 128K only" }));
        parts.push(format!("brush '{}'", self.brush));
        if self.show_arcs && self.arcs_from.is_some() {
            parts.push("arcs: held solid, tapped dashed, run-up thick; right orange, left sky, up yellow".into());
        }
        parts.push(format!("×{}", z as u32));
        ui.label(weak(parts.join(" · ")));
    }

    fn world_view(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, m: &MapItem) {
        let status_h = ui.text_style_height(&egui::TextStyle::Small) + 8.0;
        let avail = ui.available_size() - vec2(0.0, status_h);
        let (rect, _) = ui.allocate_exact_size(vec2(avail.x.max(160.0), avail.y.max(140.0)), Sense::hover());
        let resp = ui.interact(rect, canvas::canvas_id(), Sense::click());
        cv.rect = rect;
        self.rect = rect;
        if resp.clicked() {
            resp.request_focus();
        }
        cv.focused = resp.has_focus() || (resp.hovered() && ui.memory(|mm| mm.focused().is_none()));
        let tiles = tiles_of(&s.doc, &m.tiles);
        let key = hash_of(&(s.version, &m.name, s.vision.word(), "world"));
        let vision = s.vision;
        let tex = self.world_tex.get(ui.ctx(), "map-world", key, || {
            let pic = world_picture(m, tiles).0;
            if vision == zx_assets::cvd::Vision::Normal { pic } else { zx_assets::cvd::simulate(&pic, vision) }
        });
        let (x0, y0) = (m.rooms.iter().map(|r| r.at.0).min().unwrap_or(0), m.rooms.iter().map(|r| r.at.1).min().unwrap_or(0));
        let (x1, y1) = (m.rooms.iter().map(|r| r.at.0).max().unwrap_or(0), m.rooms.iter().map(|r| r.at.1).max().unwrap_or(0));
        let (cols, rows) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
        let (rw, rh) = (m.size.0 as f32 * 16.0, m.size.1 as f32 * 16.0);
        // A scroll map's rooms are one world: a strip without gaps.
        let gap = if m.kind == map::MapKind::Scroll { 0.0 } else { 18.0 };
        let room_w =((rect.width() - 2.0 * MARGIN - gap * (cols - 1.0)) / cols).min((rect.height() - 2.0 * MARGIN - gap * (rows - 1.0)) / rows * rw / rh).clamp(24.0, 2.0 * rw);
        let room_h = room_w * rh / rw;
        let total = vec2(cols * room_w + (cols - 1.0) * gap, rows * room_h + (rows - 1.0) * gap);
        let o = (rect.center() - total / 2.0).round();
        let place = |r: &Room| Rect::from_min_size(o + vec2((r.at.0 - x0) as f32 * (room_w + gap), (r.at.1 - y0) as f32 * (room_h + gap)), vec2(room_w, room_h));
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let tex_size = tex.size_vec2();
        let (cw, ch) = (tex_size.x / cols, tex_size.y / rows);
        self.world_rooms.clear();
        for (i, r) in m.rooms.iter().enumerate() {
            let rr = place(r);
            let (gx, gy) = ((r.at.0 - x0) as f32 * cw, (r.at.1 - y0) as f32 * ch);
            let uv = Rect::from_min_max(pos2(gx / tex_size.x, gy / tex_size.y), pos2((gx + cw) / tex_size.x, (gy + ch) / tex_size.y));
            p.image(tex.id(), rr, uv, Color32::WHITE);
            let sel = i == self.room;
            p.rect_stroke(rr, 0.0, Stroke::new(if sel { 3.0 } else { 1.0 }, if sel { Color32::WHITE } else { theme::LINE }), StrokeKind::Outside);
            let label = format!("{}{}{}", r.name, if r.title.is_empty() { String::new() } else { format!(": {}", r.title) }, if r.on48 { "  [48K]" } else { "" });
            let g = p.layout_no_wrap(label, FontId::proportional(12.0), Color32::WHITE);
            let lr = Rect::from_min_size(rr.left_top() + vec2(3.0, 3.0), g.size() + vec2(6.0, 2.0));
            p.rect_filled(lr, 2.0, Color32::from_black_alpha(190));
            p.galley(lr.min + vec2(3.0, 1.0), g, if r.on48 { theme::YELLOW } else { Color32::WHITE });
            if m.start.0 == r.name {
                let g = p.layout_no_wrap("START".to_string(), FontId::proportional(11.0), theme::BLUISH_GREEN);
                let lr = Rect::from_min_size(rr.left_bottom() + vec2(3.0, -g.size().y - 5.0), g.size() + vec2(6.0, 2.0));
                p.rect_filled(lr, 2.0, Color32::from_black_alpha(190));
                p.galley(lr.min + vec2(3.0, 1.0), g, theme::BLUISH_GREEN);
            }
            self.world_rooms.push((i, rr));
        }
        // Links: the 128K's solid, the 48K's dashed beside them; an exit to
        // a room that is not the grid neighbour is an arrow to it (a scroll
        // map has none: its rooms join left to right).
        for (i, r) in m.rooms.iter().enumerate().filter(|_| m.kind != map::MapKind::Scroll) {
            let a = place(r);
            for d in 0..4 {
                for on48 in [false, true] {
                    if on48 && !r.on48 {
                        continue;
                    }
                    let Some(t) = m.exit_target(i, d, on48) else { continue };
                    let b = place(&m.rooms[t]);
                    let (dx, dy) = [(-1, 0), (1, 0), (0, -1), (0, 1)][d];
                    let neighbour = m.rooms[t].at == (r.at.0 + dx, r.at.1 + dy);
                    let colour = if on48 { theme::YELLOW } else { theme::ACCENT_TEXT };
                    let off = if on48 { 6.0 } else { -6.0 };
                    let (from, to) = match d {
                        0 => (pos2(a.left(), a.center().y + off), pos2(b.right(), b.center().y + off)),
                        1 => (pos2(a.right(), a.center().y + off), pos2(b.left(), b.center().y + off)),
                        2 => (pos2(a.center().x + off, a.top()), pos2(b.center().x + off, b.bottom())),
                        _ => (pos2(a.center().x + off, a.bottom()), pos2(b.center().x + off, b.top())),
                    };
                    if neighbour {
                        // Each side draws its half: both halves are a two-way link.
                        let mid = from + (to - from) / 2.0;
                        let stroke = Stroke::new(3.0, colour);
                        if on48 {
                            p.extend(Shape::dashed_line(&[from, mid], stroke, 3.0, 2.0));
                        } else {
                            p.line_segment([from, mid], stroke);
                        }
                    } else {
                        let target = b.center();
                        p.arrow(from, (target - from) * 0.92, Stroke::new(2.0, colour));
                    }
                }
            }
        }
        let caption = if m.kind == map::MapKind::Scroll {
            super::scrollmap::world_caption(m)
        } else {
            "Links: 128K solid blue, 48K dashed yellow ([48K] rooms); arrows lead to rooms off the grid. Double-click a room to edit it.".to_string()
        };
        let g = p.layout_no_wrap(caption, FontId::proportional(12.0), theme::TEXT_WEAK);
        p.galley(rect.left_bottom() + vec2(8.0, -g.size().y - 6.0), g, theme::TEXT_WEAK);
        if let Some(pt) = resp.interact_pointer_pos()
            && let Some(&(i, _)) = self.world_rooms.iter().find(|(_, r)| r.contains(pt))
        {
            if resp.double_clicked() {
                self.go(i);
                self.view = View::Room;
            } else if resp.clicked() {
                self.go(i);
            }
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, format!("World view of map {}: {} rooms", m.name, m.rooms.len())));
        ui.label(weak(format!("{} rooms ({} on the 48K) on a {}×{} grid · selected {}", m.rooms.len(), m.rooms.iter().filter(|r| r.on48).count(), cols, rows, m.rooms[self.room].name)));
    }

    // ---- Properties ----

    fn map_ui(&mut self, ui: &mut egui::Ui, s: &mut Session, m: &MapItem) {
        ui.horizontal_wrapped(|ui| {
            let maps: Vec<String> = s.doc.items.iter().filter(|i| i.kind() == Kind::Map).map(|i| i.name().to_string()).collect();
            if maps.len() > 1 {
                let mut pick = m.name.clone();
                egui::ComboBox::from_id_salt("map-pick").selected_text(&pick).show_ui(ui, |ui| {
                    for n in &maps {
                        ui.selectable_value(&mut pick, n.clone(), n);
                    }
                });
                if pick != m.name {
                    s.select(&pick);
                }
            } else {
                ui.label(RichText::new(format!("Map {}", m.name)).strong());
            }
            ui.label(weak(format!("{}: {} rooms of {}×{} meta-tiles, tiles from {} (glyph {})", m.kind.word(), m.rooms.len(), m.size.0, m.size.1, m.tiles, m.glyph0)));
        });
        if let Some(st) = m.kind.later() {
            ui.label(theme::status_text(Status::Warn, format!("{} maps are built in {st}: they open and edit like flick maps here; no export, physics or jump arcs yet", m.kind.word())));
        }
        if m.kind == map::MapKind::Scroll {
            ui.label(weak(super::scrollmap::note(m)));
        }
        if tiles_of(&s.doc, &m.tiles).is_none() {
            ui.label(theme::status_text(Status::Error, format!("No tiles item '{}' in this file: the map draws blank", m.tiles)));
        }
    }

    fn rooms_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        let r = self.room;
        let room = m.rooms[r].clone();
        ui.horizontal_wrapped(|ui| {
            if ui.button("+ Room").on_hover_text("A new room next to this one (the first free place right, down, left or up), linked by the grid").clicked() {
                let mut n = m.clone();
                let k = add_room(&mut n, r);
                let name = n.rooms[k].name.clone();
                if put(s, &format!("Add room {name} next to {}", room.name), &n) {
                    self.go(k);
                }
            }
            if ui.button("Duplicate").on_hover_text("A copy of this room (cells and entities) at the next free place").clicked() {
                let mut n = m.clone();
                let k = add_room(&mut n, r);
                let name = n.rooms[k].name.clone();
                let (at, border) = (n.rooms[k].at, n.rooms[k].border);
                n.rooms[k] = Room { name: name.clone(), at, border, exits: Default::default(), exits48: Default::default(), ..room.clone() };
                if put(s, &format!("Duplicate room {} as {name}", room.name), &n) {
                    self.go(k);
                }
            }
            if ui.add_enabled(m.rooms.len() > 1, egui::Button::new("Delete room")).on_hover_text("Exits to it go back to the grid's; the start moves to the first room").on_disabled_hover_text("A map keeps one room at least").clicked() {
                let mut n = m.clone();
                if delete_room(&mut n, r).is_ok() && put(s, &format!("Delete room {}", room.name), &n) {
                    self.go(r.saturating_sub(1));
                }
            }
        });
        egui::Grid::new("map-room-grid").num_columns(2).show(ui, |ui| {
            ui.label("name");
            let what = format!("room:{}", room.name);
            let mut text = match &self.edit {
                Some((w, t)) if *w == what => t.clone(),
                _ => room.name.clone(),
            };
            let resp = ui.add(egui::TextEdit::singleline(&mut text).desired_width(110.0)).on_hover_text("The room's name (letters, digits, _); exits and the start follow; Enter renames");
            if resp.changed() {
                self.edit = Some((what.clone(), text.clone()));
            }
            if resp.lost_focus() {
                if text.trim() != room.name {
                    let mut n = m.clone();
                    match rename_room(&mut n, r, &text) {
                        Ok(()) => {
                            put(s, &format!("Rename room {} to {}", room.name, text.trim()), &n);
                        }
                        Err(e) => s.note(Status::Error, e),
                    }
                }
                self.edit = None;
            }
            ui.end_row();
            ui.label("title");
            let what = format!("title:{}", room.name);
            let mut text = match &self.edit {
                Some((w, t)) if *w == what => t.clone(),
                _ => room.title.clone(),
            };
            let resp = ui.add(egui::TextEdit::singleline(&mut text).desired_width(170.0)).on_hover_text("What the game may show (the room's text)");
            if resp.changed() {
                self.edit = Some((what.clone(), text.clone()));
            }
            if resp.lost_focus() {
                let t = text.replace('"', "'");
                if t != room.title {
                    let mut n = m.clone();
                    n.rooms[r].title = t;
                    put(s, &format!("Title of room {}", room.name), &n);
                }
                self.edit = None;
            }
            ui.end_row();
            ui.label("place");
            ui.horizontal(|ui| {
                let (mut x, mut y) = room.at;
                let a = ui.add(egui::DragValue::new(&mut x).range(-64..=64).prefix("x ")).on_hover_text("Its place on the world grid (exits set to auto lead to the grid neighbours)");
                let b = ui.add(egui::DragValue::new(&mut y).range(-64..=64).prefix("y "));
                if (x, y) != room.at {
                    let mut n = m.clone();
                    n.rooms[r].at = (x, y);
                    edit_map(s, if a.changed() { &a } else { &b }, &format!("Move room {}", room.name), &n);
                }
                if let Some(o) = m.rooms.iter().find(|o| o.at == room.at && o.name != room.name) {
                    ui.label(theme::status_text(Status::Error, format!("{} is there too", o.name)));
                }
            });
            ui.end_row();
            ui.label("border");
            ui.horizontal(|ui| {
                let mut b = room.border;
                let rb = ui.add(egui::DragValue::new(&mut b).range(0..=7)).on_hover_text("The border colour while in this room (0-7)");
                let (sw, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                ui.painter().rect_filled(sw, 2.0, crate::ui::studio::zx_colour(b));
                let mut t = room.tag;
                ui.label("tag");
                let rt = ui.add(egui::DragValue::new(&mut t).range(0..=255)).on_hover_text("The game's own number for the room (music, darkness...)");
                let mut on48 = room.on48;
                let r48 = ui.checkbox(&mut on48, "on the 48K").on_hover_text("Part of the 48K's (smaller) world; the others need a 128K and go in its banks");
                if b != room.border || t != room.tag || on48 != room.on48 {
                    let mut n = m.clone();
                    (n.rooms[r].border, n.rooms[r].tag, n.rooms[r].on48) = (b, t, on48);
                    let label = if on48 != room.on48 {
                        format!("Room {} {} the 48K", room.name, if on48 { "on" } else { "off" })
                    } else if b != room.border {
                        format!("Border of room {}", room.name)
                    } else {
                        format!("Tag of room {}", room.name)
                    };
                    let resp = if rb.changed() { rb } else if rt.changed() { rt } else { r48 };
                    edit_map(s, &resp, &label, &n);
                }
            });
            ui.end_row();
        });
        // Exits.
        ui.label(RichText::new("Exits").strong()).on_hover_text("auto: the room next to it on the grid; none: a wall; or a room by name. The 48K's: as the 128K's unless set (closed where they lead to a room it has not)");
        let names: Vec<String> = m.rooms.iter().map(|x| x.name.clone()).collect();
        let mut change: Option<(String, MapItem)> = None;
        egui::Grid::new("map-exits").num_columns(4).striped(true).show(ui, |ui| {
            ui.label("");
            ui.label(weak("128K"));
            ui.label(weak("48K"));
            ui.label(weak("leads to"));
            ui.end_row();
            for d in 0..4 {
                ui.label(format!("{} {}", ARROWS[d], map::DIRS[d]));
                let cur = room.exits[d].clone();
                let mut pick = exit_word(&cur);
                egui::ComboBox::from_id_salt(("map-exit", d)).width(70.0).selected_text(&pick).show_ui(ui, |ui| {
                    for w in ["auto", "none"].iter().map(|x| x.to_string()).chain(names.iter().filter(|n| **n != room.name).cloned()) {
                        ui.selectable_value(&mut pick, w.clone(), w);
                    }
                });
                if pick != exit_word(&cur) {
                    let mut n = m.clone();
                    n.rooms[r].exits[d] = match pick.as_str() {
                        "auto" => Exit::Auto,
                        "none" => Exit::None,
                        x => Exit::Room(x.to_string()),
                    };
                    change = Some((format!("Exit {} of {}: {pick}", map::DIRS[d], room.name), n));
                }
                let cur48 = room.exits48[d].clone();
                let mut p48 = cur48.as_ref().map_or("as 128K".to_string(), exit_word);
                egui::ComboBox::from_id_salt(("map-exit48", d)).width(70.0).selected_text(&p48).show_ui(ui, |ui| {
                    for w in ["as 128K", "auto", "none"].iter().map(|x| x.to_string()).chain(names.iter().filter(|n| **n != room.name).cloned()) {
                        ui.selectable_value(&mut p48, w.clone(), w);
                    }
                });
                if p48 != cur48.as_ref().map_or("as 128K".to_string(), exit_word) {
                    let mut n = m.clone();
                    n.rooms[r].exits48[d] = match p48.as_str() {
                        "as 128K" => None,
                        "auto" => Some(Exit::Auto),
                        "none" => Some(Exit::None),
                        x => Some(Exit::Room(x.to_string())),
                    };
                    change = Some((format!("48K exit {} of {}: {p48}", map::DIRS[d], room.name), n));
                }
                let lead = |on48: bool| m.exit_target(r, d, on48).map_or("closed".to_string(), |t| m.rooms[t].name.clone());
                let text = if room.on48 { format!("{} / {}", lead(false), lead(true)) } else { lead(false) };
                let t = m.exit_target(r, d, false);
                if ui.add_enabled(t.is_some(), egui::Button::new(text).small()).on_hover_text("Go there (128K / 48K)").clicked()
                    && let Some(t) = t
                {
                    self.go(t);
                }
                ui.end_row();
            }
        });
        if let Some((label, n)) = change {
            put(s, &label, &n);
        }
        // Bytes as exported.
        if let Ok(e) = &*self.exported(s, &m)
            && let Some(rd) = e.rooms.get(r)
        {
            ui.label(weak(format!(
                "{} raw, {} stored{}, {}",
                fmt_bytes(rd.raw.len()),
                fmt_bytes(rd.stored),
                if rd.packed { " (ZX0)" } else { "" },
                rd.bank.map_or("main RAM".to_string(), |b| format!("bank {b}"))
            )));
        }
    }

    /// New rooms from a description (map::make): one undo step.
    fn make_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        ui.add(egui::TextEdit::multiline(&mut self.make.description).desired_rows(2).desired_width(f32::INFINITY))
            .on_hover_text("A few words: how many rooms, ladders, slopes, spikes or lava, a tower or a corridor");
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::DragValue::new(&mut self.make.rooms).range(1..=32).prefix("rooms "));
            ui.add(egui::DragValue::new(&mut self.make.rooms48).range(0..=32).prefix("on the 48K "));
            ui.add(egui::DragValue::new(&mut self.make.seed).range(0..=9999).prefix("seed "));
            if ui.button("Make rooms").on_hover_text("New rooms to the right of (or, for a tower, below) the map's, built with its own meta-tiles and kept only if the reachability check passes; one undo step").clicked() {
                let spec = map::make::GenSpec {
                    description: self.make.description.clone(),
                    rooms: self.make.rooms,
                    rooms48: Some(self.make.rooms48.min(self.make.rooms)),
                    seed: self.make.seed,
                    prefix: "room".into(),
                };
                match map::make::generate(&s.doc, &m, &spec, Some(&s.style)) {
                    Ok(g) => {
                        let st = if g.reachable { Status::Ok } else { Status::Warn };
                        if put(s, &format!("Make {} rooms", g.new_rooms.len()), &g.map) {
                            s.note(st, format!("{} new rooms: {}", g.new_rooms.len(), g.summary));
                            if let Some(i) = g.new_rooms.first().and_then(|n| g.map.room_index(n)) {
                                self.go(i);
                            }
                        }
                    }
                    Err(e) => s.note(Status::Error, e),
                }
            }
        });
    }

    fn metas_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        let tiles = tiles_of(&s.doc, &m.tiles).cloned();
        let key = hash_of(&(s.version, &m.name, "metas"));
        let tex = self.metas_tex.get(ui.ctx(), "map-metas", key, || metas_strip(&m, tiles.as_ref())).clone();
        let n = m.metas.len().max(1) as f32;
        let used: HashMap<char, usize> = m.metas.iter().map(|x| (x.key, m.rooms.iter().map(|r| r.cells.iter().filter(|c| **c == x.key).count()).sum())).collect();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            for (i, mt) in m.metas.iter().enumerate() {
                let uv = Rect::from_min_max(pos2(i as f32 / n, 0.0), pos2((i + 1) as f32 / n, 1.0));
                let img = egui::Image::new((tex.id(), vec2(32.0, 32.0))).uv(uv);
                let r = ui.add(egui::Button::image_and_text(img, mt.key.to_string()).selected(self.brush == mt.key)).on_hover_text(format!(
                    "Meta-tile '{}': tiles {} {} {} {}; used {} times",
                    mt.key,
                    mt.tiles[0],
                    mt.tiles[1],
                    mt.tiles[2],
                    mt.tiles[3],
                    used.get(&mt.key).copied().unwrap_or(0)
                ));
                if r.clicked() {
                    self.brush = mt.key;
                    if !matches!(self.mode, Mode::Paint | Mode::Fill) {
                        self.mode = Mode::Paint;
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let can = m.metas.len() < map::MAX_METAS;
            if ui.add_enabled(can, egui::Button::new("+ Meta-tile")).on_hover_text("A copy of the brush to change (the Kit has room for 64)").on_disabled_hover_text("The Kit has room for 64 meta-tiles").clicked()
                && let Some(k) = m.free_key()
            {
                let mut n = m.clone();
                let base = m.meta(self.brush).cloned().unwrap_or(Meta { key: k, tiles: [0; 4], attrs: [7; 4] });
                n.metas.push(Meta { key: k, ..base });
                if put(s, &format!("New meta-tile '{k}'"), &n) {
                    self.brush = k;
                }
            }
            let uses = used.get(&self.brush).copied().unwrap_or(0) + m.autos.iter().filter(|g| g.rules.iter().any(|r| r.1 == self.brush)).count();
            if ui.add_enabled(uses == 0 && m.metas.len() > 1, egui::Button::new("Delete meta-tile")).on_disabled_hover_text("Only an unused meta-tile (not in a room or an auto group): Merge it into another under Tidy").clicked() {
                let mut n = m.clone();
                n.metas.retain(|x| x.key != self.brush);
                put(s, &format!("Delete meta-tile '{}'", self.brush), &n);
            }
        });
        // The brush's four tiles and attributes.
        let Some(mt) = m.meta(self.brush).cloned() else { return };
        let ntiles = tiles.as_ref().map_or(0, |t| t.tiles.len());
        let tkey = hash_of(&(s.version, &m.tiles, "tiles"));
        let ttex = self.tiles_tex.get(ui.ctx(), "map-tiles", tkey, || tiles_strip(tiles.as_ref())).clone();
        let tn = ntiles.max(1) as f32;
        let mut new = mt.clone();
        let mut resp: Option<egui::Response> = None;
        ui.label(RichText::new(format!("Meta-tile '{}'", mt.key)).strong());
        egui::Grid::new("map-meta-edit").num_columns(6).show(ui, |ui| {
            for (k, corner) in ["top left", "top right", "bottom left", "bottom right"].iter().enumerate() {
                ui.label(weak(*corner));
                let t = new.tiles[k] as usize;
                let uv = Rect::from_min_max(pos2(t as f32 / tn, 0.0), pos2((t + 1) as f32 / tn, 1.0));
                if ui.add(egui::Button::image(egui::Image::new((ttex.id(), vec2(20.0, 20.0))).uv(uv)).selected(self.tile == t)).on_hover_text("Its tile: click to edit the tile's flags").clicked() {
                    self.tile = t;
                }
                let r1 = ui.add(egui::DragValue::new(&mut new.tiles[k]).range(0..=ntiles.saturating_sub(1) as u16).prefix("tile "));
                let (mut ink, mut paper, mut bright) = (new.attrs[k] & 7, (new.attrs[k] >> 3) & 7, new.attrs[k] & 64 != 0);
                let r2 = ui.add(egui::DragValue::new(&mut ink).range(0..=7).prefix("ink "));
                let r3 = ui.add(egui::DragValue::new(&mut paper).range(0..=7).prefix("paper "));
                let r4 = ui.checkbox(&mut bright, "bright");
                new.attrs[k] = (new.attrs[k] & 0x80) | ink | paper << 3 | (bright as u8) << 6;
                for r in [r1, r2, r3, r4] {
                    if r.changed() {
                        resp = Some(r);
                    }
                }
                ui.end_row();
            }
        });
        if new != mt
            && let Some(r) = resp
        {
            let mut n = m.clone();
            if let Some(x) = n.metas.iter_mut().find(|x| x.key == mt.key) {
                *x = new;
            }
            edit_map(s, &r, &format!("Meta-tile '{}'", mt.key), &n);
        }
    }

    fn tiles_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        let Some(t) = tiles_of(&s.doc, &m.tiles).cloned() else {
            ui.label(theme::status_text(Status::Error, format!("No tiles item '{}'", m.tiles)));
            return;
        };
        if t.tiles.is_empty() {
            ui.label("The tiles item has no tiles.");
            return;
        }
        self.tile = self.tile.min(t.tiles.len() - 1);
        let tkey = hash_of(&(s.version, &m.tiles, "tiles"));
        let ttex = self.tiles_tex.get(ui.ctx(), "map-tiles", tkey, || tiles_strip(Some(&t))).clone();
        let tn = t.tiles.len() as f32;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
            for (i, tile) in t.tiles.iter().enumerate() {
                let uv = Rect::from_min_max(pos2(i as f32 / tn, 0.0), pos2((i + 1) as f32 / tn, 1.0));
                let bits = map::flag_bits(&tile.flags);
                let text = format!("{i}{}", if bits & !(map::ANIM | map::USER) != 0 { format!(" {}", flag_letters(bits)) } else { String::new() });
                if ui.add(egui::Button::image_and_text(egui::Image::new((ttex.id(), vec2(16.0, 16.0))).uv(uv), text).selected(self.tile == i)).on_hover_text(format!("Tile {i}: {}", if tile.flags.is_empty() { "no flags".to_string() } else { tile.flags.join(", ") })).clicked() {
                    self.tile = i;
                }
            }
        });
        let i = self.tile;
        let bits = map::flag_bits(&t.tiles[i].flags);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("Tile {i}:")).strong());
            for (word, bit) in map::FLAGS.iter().take(6) {
                let mut on = bits & bit != 0;
                let tip = match *word {
                    "solid" => "Walls and floors: nothing goes through",
                    "platform" => "Stand on it from above; jump up through it",
                    "ladder" => "Climb with up and down",
                    "hazard" => "Touching it kills (spikes, lava)",
                    "slope_r" => "A slope rising to the right",
                    _ => "A slope rising to the left",
                };
                if ui.checkbox(&mut on, *word).on_hover_text(tip).changed() {
                    let mut n = t.clone();
                    let nb = if on { bits | bit } else { bits & !bit };
                    // Keep words the map does not know (anim, user, others).
                    let mut words: Vec<String> = n.tiles[i].flags.iter().filter(|w| !map::FLAGS.iter().take(6).any(|(f, _)| f == *w)).cloned().collect();
                    words.extend(map::flag_words(nb & !(map::ANIM | map::USER)));
                    n.tiles[i].flags = words;
                    s.apply(&format!("Tile {i} {}{word}", if on { "" } else { "not " }), Op::Put { item: Item::Tiles(n), at: None });
                }
            }
        });
    }

    fn auto_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        ui.label(weak("A group paints by its neighbours: each rule gives the meta-tile for the group's cells up, right, down and left of a cell (Auto-tile mode, A)."));
        ui.horizontal_wrapped(|ui| {
            for (i, g) in m.autos.iter().enumerate() {
                if ui.selectable_label(self.group == i, &g.name).clicked() {
                    self.group = i;
                    self.mode = Mode::Auto;
                }
            }
            if ui.button("+ Group").on_hover_text("A new auto-tiling group (rules from the brush)").clicked() {
                let mut n = m.clone();
                let name = (1..).map(|k| format!("group{k}")).find(|x| !m.autos.iter().any(|g| g.name == *x)).expect("a name");
                n.autos.push(AutoGroup { name: name.clone(), rules: vec![(15, self.brush)] });
                if put(s, &format!("New auto group {name}"), &n) {
                    self.group = n.autos.len() - 1;
                }
            }
        });
        let Some(g) = m.autos.get(self.group).cloned() else { return };
        let mut remove = None;
        egui::Grid::new("map-auto-rules").num_columns(3).striped(true).show(ui, |ui| {
            for (k, (mask, key)) in g.rules.iter().enumerate() {
                let dirs: String = ["⏶", "⏵", "⏷", "⏴"].iter().enumerate().map(|(b, a)| if mask & (1 << b) != 0 { *a } else { "·" }).collect();
                ui.label(RichText::new(dirs).monospace()).on_hover_text("The group's neighbours: up, right, down, left (· none)");
                ui.label(format!("'{key}'"));
                if ui.small_button("✖").on_hover_text("Remove the rule").clicked() {
                    remove = Some(k);
                }
                ui.end_row();
            }
        });
        if let Some(k) = remove {
            let mut n = m.clone();
            n.autos[self.group].rules.remove(k);
            put(s, &format!("Remove a rule of {}", g.name), &n);
        }
        ui.horizontal_wrapped(|ui| {
            for (b, w) in ["up", "right", "down", "left"].iter().enumerate() {
                ui.checkbox(&mut self.rule[b], *w);
            }
            if ui.button(format!("+ Rule: '{}'", self.brush)).on_hover_text("Neighbours of the group as ticked give the brush").clicked() {
                let mask = self.rule.iter().enumerate().fold(0u8, |a, (b, on)| a | (*on as u8) << b);
                let mut n = m.clone();
                let rules = &mut n.autos[self.group].rules;
                rules.retain(|r| r.0 != mask);
                rules.push((mask, self.brush));
                put(s, &format!("Rule of {}: {mask} = '{}'", g.name, self.brush), &n);
            }
        });
    }

    fn tidy_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        let tiles = tiles_of(&s.doc, &m.tiles).cloned();
        let mut change: Option<(String, MapItem)> = None;
        if let Some(t) = &tiles {
            let dups = tools::duplicate_tiles(t);
            ui.label(RichText::new(format!("Duplicate tiles ({})", dups.len())).strong());
            for (later, earlier, how) in dups.iter().take(24) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("tile {later} is {} tile {earlier}", how.word()));
                    let tip = if *how == tools::Same::Exact {
                        "Use the earlier tile wherever this one is used (meta-tiles, animations); the tile stays, unused"
                    } else {
                        "Use the earlier tile instead (the picture is then the earlier one, unflipped: the Kit draws no flipped tiles); the tile stays, unused"
                    };
                    if ui.small_button(format!("Merge {later}")).on_hover_text(tip).clicked() {
                        let mut n = m.clone();
                        let k = tools::merge_tile(&mut n, *later as u16, *earlier as u16);
                        if k > 0 {
                            change = Some((format!("Merge tile {later} into {earlier}"), n));
                        } else {
                            s.note(Status::Info, format!("Tile {later} is not used by this map: nothing to merge"));
                        }
                    }
                });
            }
        }
        let dm = tools::duplicate_metas(&m, tiles.as_ref());
        ui.label(RichText::new(format!("Duplicate meta-tiles ({})", dm.len())).strong());
        for (later, earlier, how) in &dm {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("'{later}' is {} '{earlier}'", how.word()));
                if ui.small_button(format!("Merge '{later}'")).on_hover_text("Use the earlier meta-tile in every room and auto group, and remove this one").clicked() {
                    let mut n = m.clone();
                    tools::merge_meta(&mut n, *later, *earlier);
                    change = Some((format!("Merge meta-tile '{later}' into '{earlier}'"), n));
                }
            });
        }
        let ut = tools::unused_tiles(&m, tiles.as_ref().map_or(0, |t| t.tiles.len()));
        let um = tools::unused_metas(&m);
        ui.label(format!(
            "Unused tiles: {}",
            if ut.is_empty() { "none".to_string() } else { ut.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", ") }
        ));
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Unused meta-tiles: {}", if um.is_empty() { "none".to_string() } else { um.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(" ") }));
            let removable: Vec<char> = um.iter().copied().filter(|k| !m.autos.iter().any(|g| g.rules.iter().any(|r| r.1 == *k))).collect();
            if !removable.is_empty() && removable.len() < m.metas.len() && ui.small_button("Delete them").on_hover_text("Remove the meta-tiles no room and no auto group uses").clicked() {
                let mut n = m.clone();
                n.metas.retain(|x| !removable.contains(&x.key));
                change = Some((format!("Delete {} unused meta-tiles", removable.len()), n));
            }
        });
        if let Some((label, n)) = change {
            put(s, &label, &n);
        }
    }

    fn ents_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        let r = self.room;
        // Types.
        ui.label(RichText::new("Types").strong()).on_hover_text("Spawn: where the player starts or comes back; actor: a thing the game moves; trigger: an area; exit: a door; item: collected once; platform: moves and carries");
        let mut change: Option<(String, MapItem)> = None;
        egui::Grid::new("map-types").num_columns(4).striped(true).show(ui, |ui| {
            for (i, t) in m.types.iter().enumerate() {
                if ui.radio(self.ent_type == t.name, &t.name).on_hover_text("Place this type (Entities mode, N)").clicked() {
                    self.ent_type = t.name.clone();
                    self.mode = Mode::Entity;
                }
                let mut class = t.class;
                egui::ComboBox::from_id_salt(("map-type-class", i)).width(70.0).selected_text(class.word()).show_ui(ui, |ui| {
                    for c in EntClass::ALL {
                        ui.selectable_value(&mut class, c, c.word());
                    }
                });
                let mut id = t.id;
                let rid = ui.add(egui::DragValue::new(&mut id).range(0..=127).prefix("# ")).on_hover_text("The game's number for this type (0-127)");
                if class != t.class || id != t.id {
                    let mut n = m.clone();
                    n.types[i].class = class;
                    n.types[i].id = id;
                    change = Some((format!("Type {}", t.name), n));
                    let _ = rid;
                }
                let used = m.rooms.iter().flat_map(|x| &x.ents).filter(|e| e.kind == t.name).count();
                if ui.add_enabled(used == 0, egui::Button::new("✖").small()).on_hover_text("Delete the type").on_disabled_hover_text(format!("{used} entities are of this type")).clicked() {
                    let mut n = m.clone();
                    n.types.remove(i);
                    change = Some((format!("Delete type {}", t.name), n));
                }
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.new_type).desired_width(90.0));
            if ui.button("+ Type").on_hover_text("A new entity type (an actor; change its class)").clicked() {
                let name = self.new_type.trim().to_string();
                if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    s.note(Status::Error, "A type's name is letters, digits and _");
                } else if m.etype(&name).is_some() {
                    s.note(Status::Error, format!("There is a type {name} already"));
                } else {
                    let mut n = m.clone();
                    let id = (0..=127u8).find(|k| !m.types.iter().any(|t| t.id == *k)).unwrap_or(127);
                    n.types.push(EntType { name: name.clone(), class: EntClass::Actor, id });
                    change = Some((format!("New type {name}"), n));
                    self.ent_type = name;
                }
            }
        });
        if let Some((label, n)) = change.take() {
            put(s, &label, &n);
            return;
        }
        // The room's entities.
        let room = &m.rooms[r];
        ui.label(RichText::new(format!("In {} ({} of 16)", room.name, room.ents.len())).strong());
        for (i, e) in room.ents.iter().enumerate() {
            if ui.selectable_label(self.ent_sel == Some(i), format!("{} at {},{}{}", e.kind, e.x, e.y, if e.param != 0 { format!(" param {}", e.param) } else { String::new() })).clicked() {
                self.ent_sel = Some(i);
                self.mode = Mode::Entity;
            }
        }
        if let Some(i) = self.ent_sel
            && let Some(e) = room.ents.get(i).cloned()
        {
            ui.horizontal_wrapped(|ui| {
                let mut ne = e.clone();
                egui::ComboBox::from_id_salt("map-ent-kind").width(80.0).selected_text(&ne.kind).show_ui(ui, |ui| {
                    for t in &m.types {
                        ui.selectable_value(&mut ne.kind, t.name.clone(), &t.name);
                    }
                });
                let a = ui.add(egui::DragValue::new(&mut ne.x).range(0..=255).prefix("x ")).on_hover_text("Its left edge, screen pixels");
                let b = ui.add(egui::DragValue::new(&mut ne.y).range(0..=255).prefix("y ")).on_hover_text("Its top edge, screen pixels");
                let c = ui.add(egui::DragValue::new(&mut ne.param).range(0..=255).prefix("param ")).on_hover_text("The game's parameter (items: their bit is given by the export)");
                if ne != e {
                    let mut n = m.clone();
                    n.rooms[r].ents[i] = ne;
                    let resp = if a.changed() { a } else if b.changed() { b } else { c };
                    edit_map(s, &resp, &format!("Entity {} in {}", e.kind, room.name), &n);
                }
                if ui.button("Delete").on_hover_text("Remove it (Delete)").clicked() {
                    self.delete_entity(s, &m);
                }
            });
        }
        // The start.
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Start: {} at {},{}", m.start.0, m.start.1, m.start.2));
            if ui.selectable_label(self.mode == Mode::Start, "Set…").on_hover_text("Click where the player stands (Start mode, S)").clicked() {
                self.mode = Mode::Start;
            }
            if m.kind.physics()
                && ui.button("⤴ Arcs from it").on_hover_text("Every jump from the start with the map's physics (Jump arcs mode, J)").clicked()
                && let Some(r) = m.room_index(&m.start.0)
            {
                self.go(r);
                self.mode = Mode::Arcs;
                let (fx, fy) = (m.start.1 as i32 + m.physics.body_w as i32 / 2, m.start.2 as i32 + m.physics.body_h as i32);
                self.arcs_at(s, &m, fx, fy);
            }
        });
    }

    fn physics_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        if !m.kind.physics() {
            ui.label(weak(format!("{} maps have no platform physics (plat.asm's gravity and jumps): no jump arcs, reachability or Play from here; the game moves its own things", m.kind.word())));
            return;
        }
        let (hi, lo) = phys::jump_heights(&m.physics);
        ui.label(format!("Highest jump {hi} px ({:.1} meta-tiles); a tap hops {lo} px", hi as f32 / 16.0)).on_hover_text("From the free-flight arithmetic of the Kit's pf_step (zx_assets::map::phys)");
        let mut p = m.physics;
        let mut resp: Option<(egui::Response, &str)> = None;
        egui::Grid::new("map-physics").num_columns(4).show(ui, |ui| {
            let mut row = |ui: &mut egui::Ui, label: &'static str, tip: &str, v: &mut dyn FnMut(&mut egui::Ui) -> egui::Response| {
                ui.label(label).on_hover_text(tip);
                let r = v(ui);
                if r.changed() {
                    resp = Some((r, label));
                }
            };
            row(ui, "gravity", "1/256 px a frame per frame", &mut |ui| ui.add(egui::DragValue::new(&mut p.grav).range(1..=255)));
            row(ui, "held", "Gravity while rising with jump held (the variable jump)", &mut |ui| ui.add(egui::DragValue::new(&mut p.ghold).range(1..=255)));
            ui.end_row();
            row(ui, "jump", "Jump speed, 1/256 px a frame", &mut |ui| ui.add(egui::DragValue::new(&mut p.jump).range(0..=4000)));
            row(ui, "fall", "Fastest fall, 1/256 px a frame", &mut |ui| ui.add(egui::DragValue::new(&mut p.fall).range(64..=4000)));
            ui.end_row();
            row(ui, "walk", "Walking speed, 1/256 px a frame", &mut |ui| ui.add(egui::DragValue::new(&mut p.walk).range(0..=2000)));
            row(ui, "accel", "Speeding up a frame", &mut |ui| ui.add(egui::DragValue::new(&mut p.accel).range(1..=255)));
            ui.end_row();
            row(ui, "decel", "Slowing down a frame", &mut |ui| ui.add(egui::DragValue::new(&mut p.decel).range(1..=255)));
            row(ui, "coyote", "Frames after an edge a jump is still allowed", &mut |ui| ui.add(egui::DragValue::new(&mut p.coyote).range(0..=30)));
            ui.end_row();
            row(ui, "climb", "Ladder speed, px a frame", &mut |ui| ui.add(egui::DragValue::new(&mut p.climb).range(1..=8)));
            row(ui, "body", "The player's box, width × height in pixels", &mut |ui| {
                ui.horizontal(|ui| {
                    let a = ui.add(egui::DragValue::new(&mut p.body_w).range(2..=32));
                    let b = ui.add(egui::DragValue::new(&mut p.body_h).range(2..=32));
                    if b.changed() { b } else { a }
                })
                .inner
            });
            ui.end_row();
        });
        if p != m.physics
            && let Some((r, what)) = resp
        {
            let mut n = m.clone();
            n.physics = p;
            edit_map(s, &r, &format!("Physics: {what}"), &n);
        }
    }

    fn banks_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        ui.label(weak("Rooms not on the 48K go in these 128K RAM banks (zx-pack bank blocks, packed); none: every room in main RAM. Save writes <export>-bankN.bin for each."));
        ui.horizontal_wrapped(|ui| {
            for b in BANKS {
                let mut on = m.banks.contains(&b);
                if ui.checkbox(&mut on, format!("bank {b}")).changed() {
                    let mut n = m.clone();
                    if on {
                        n.banks.push(b);
                    } else {
                        n.banks.retain(|x| *x != b);
                    }
                    put(s, &format!("Banks of {}: {}", m.name, if n.banks.is_empty() { "none".to_string() } else { n.banks.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ") }), &n);
                }
            }
        });
    }

    /// The map's checks: its problems, the reachability on both machines.
    fn checks_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        // Reachability updates on a worker. Keep the controls below the report stationary
        // as results arrive; long lists still scroll and their item links remain usable.
        let height = ui.text_style_height(&egui::TextStyle::Body) * 6.0;
        egui::ScrollArea::vertical().id_salt("map-check-results").max_height(height)
            .auto_shrink([false, false]).show(ui, |ui| self.checks_report(ui, s));
    }

    fn checks_report(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        let problems = m.check(Some(&s.doc));
        for p in &problems {
            ui.label(theme::status_text(Status::Error, p));
        }
        if !problems.is_empty() {
            ui.label(weak("The build refuses the map until these are fixed."));
        }
        if !m.kind.physics() {
            if problems.is_empty() {
                ui.label(theme::status_text(Status::Ok, "no problems"));
            }
            ui.label(weak(format!("No reachability: {} maps have no platform physics", m.kind.word())));
            return;
        }
        self.ask_reach(s, &m);
        let key = hash_of(&(s.version, &m.name));
        let (busy, res) = (self.reach.busy(), self.reach.latest().map(|(k, r)| (k == key, r.clone())));
        if busy {
            ui.label(theme::status_text(Status::Info, "Checking reachability (every walk, jump and climb from the start)…"));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let Some((fresh, res)) = res else { return };
        let mut go = None;
        match res {
            Err(e) => {
                ui.label(theme::status_text(Status::Error, format!("Reachability: {e}")));
            }
            Ok(c) => {
                let line = |ok: bool, text: &str| {
                    let t = theme::status_text(if ok { Status::Ok } else { Status::Warn }, text);
                    if fresh { t } else { t.color(theme::TEXT_DISABLED) }
                };
                ui.label(line(c.ok128, &c.summary128)).on_hover_text("The game's own physics from the start: walks, held and tapped jumps from a standstill and with a run-up, climbs, across exits");
                if let Some(s48) = &c.summary48 {
                    ui.label(line(c.ok48, s48));
                }
                for (found, on48) in [(Some(&c.reach128), false), (c.reach48.as_ref(), true)] {
                    let Some(found) = found else { continue };
                    for (r, e) in found.missed_items() {
                        if on48 && !m.rooms[r].on48 {
                            continue;
                        }
                        let en = &m.rooms[r].ents[e];
                        let text = theme::status_text(Status::Warn, format!("{}{} at {},{} in {}: out of reach", if on48 { "48K: " } else { "" }, en.kind, en.x, en.y, m.rooms[r].name));
                        if ui.add(egui::Label::new(text).sense(Sense::click())).on_hover_text("Click to show the room").clicked() {
                            go = Some(r);
                        }
                    }
                }
            }
        }
        if let Some(r) = go {
            self.go(r);
            self.view = View::Room;
            self.show_reach = true;
        }
    }
}

impl Plugin for Rooms {
    fn name(&self) -> &'static str {
        "Map"
    }

    fn edits(&self, kind: Kind) -> bool {
        kind == Kind::Map
    }

    fn own_view(&self, s: &Session) -> bool {
        map_name(s).is_some()
    }

    fn properties(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(cur) = self.current(s) else { return };
        let m = match &*cur {
            Ok(m) => m.clone(),
            Err(e) => {
                ui.label(theme::status_text(Status::Error, e));
                ui.label("The map's text does not read: fix it in the file (or Revert, or Undo).");
                return;
            }
        };
        self.fix(&m);
        self.map_ui(ui, s, &m);
        ui.separator();
        if m.kind == map::MapKind::Scroll {
            egui::CollapsingHeader::new(RichText::new("Scroll layers").strong()).id_salt(("map-section", "scroll")).default_open(true).show(ui, |ui| self.scroll.panel(ui, s, &m));
        }
        let sections:[(&str, bool, fn(&mut Rooms, &mut egui::Ui, &mut Session)); 10] = [
            ("Room", true, Rooms::rooms_ui),
            ("Meta-tiles", true, Rooms::metas_ui),
            ("Map checks and reachability", true, Rooms::checks_ui),
            ("Tile flags", false, Rooms::tiles_ui),
            ("Entities and start", false, Rooms::ents_ui),
            ("Physics", false, Rooms::physics_ui),
            ("Banks", false, Rooms::banks_ui),
            ("Auto-tiling", false, Rooms::auto_ui),
            ("Tidy: duplicates and unused", false, Rooms::tidy_ui),
            ("New rooms from a description", false, Rooms::make_ui),
        ];
        for (title, open, f) in sections {
            egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("map-section", title)).default_open(open).show(ui, |ui| f(self, ui, s));
        }
        ui.separator();
        // The sections may have changed the map (a room added...).
        let Some(m) = self.map(s) else { return };
        self.fix(&m);
        if !m.kind.physics() {
            return;
        }
        if ui.button("▶ Play from here").on_hover_text("Build the game with this file as edited (nothing is saved), starting in this room, and run it").clicked() {
            self.play(s, &m);
        }
        let (r, x, y) = self.here(&m);
        ui.label(weak(format!("From {} at {x},{y}: the jump arcs' standing place here, else the start, else the room's spawn", m.rooms.get(r).map_or("", |r| r.name.as_str()))));
    }

    fn tools(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        if map_name(s).is_none() {
            return;
        }
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        let cell = vec2(((ui.available_width() - 3.0) / 2.0).floor(), 24.0);
        for pair in Mode::ALL.chunks(2) {
            ui.horizontal(|ui| {
                for &md in pair {
                    if ui.add_sized(cell, egui::Button::selectable(self.mode == md, md.icon())).on_hover_text(md.name()).clicked() {
                        self.mode = md;
                    }
                }
            });
        }
        ui.separator();
        // The brush.
        if let Some(m) = self.map(s) {
            let tiles = tiles_of(&s.doc, &m.tiles).cloned();
            let key = hash_of(&(s.version, &m.name, "metas"));
            let tex = self.metas_tex.get(ui.ctx(), "map-metas", key, || metas_strip(&m, tiles.as_ref())).clone();
            if let Some(i) = m.meta_index(self.brush) {
                let n = m.metas.len().max(1) as f32;
                let uv = Rect::from_min_max(pos2(i as f32 / n, 0.0), pos2((i + 1) as f32 / n, 1.0));
                ui.add(egui::Image::new((tex.id(), vec2(48.0, 48.0))).uv(uv)).on_hover_text(format!("The brush: meta-tile '{}' ([ and ] step, a right click picks)", self.brush));
            }
            ui.label(RichText::new(format!("'{}'", self.brush)).monospace());
        }
    }

    fn tick(&mut self, ctx: &egui::Context, _s: &mut Session) {
        if self.reach.poll() {
            ctx.request_repaint();
        }
    }

    fn central(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState) -> bool {
        let Some(cur) = self.current(s) else { return false };
        let m = match &*cur {
            Ok(m) => m.clone(),
            Err(e) => {
                ui.add_space(theme::SPACE_L);
                ui.label(theme::status_text(Status::Error, e));
                ui.label("The map's text does not read: fix it in the file (or Revert, or Undo) to edit it here.");
                return true;
            }
        };
        self.fix(&m);
        self.header(ui, s, &m);
        match self.view {
            View::Room => self.room_view(ui, s, cv, &m),
            View::World => self.world_view(ui, s, cv, &m),
            View::Parallax => self.scroll.preview(ui, s, cv, &m),
        }
        true
    }

    fn cost_bar(&mut self, ui: &mut egui::Ui, s: &Session) -> bool {
        let Some(m) = self.map(s) else { return false };
        let e = self.exported(s, &m);
        if m.kind == map::MapKind::Scroll {
            super::scrollmap::cost_bar(ui, s, &m, e.as_ref().as_ref().map(|x| x.main_bytes).map_err(|err| err.clone()));
            return true;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}:", m.name)).strong());
            let x = match &*e {
                Ok(x) => x,
                Err(err) => {
                    ui.label(theme::status_text(Status::Error, format!("not exportable: {err}")));
                    return;
                }
            };
            ui.label(format!("main RAM {}", fmt_bytes(x.main_bytes))).on_hover_text("The map in main memory: descriptor, physics, tiles, animations, meta-tile and flag tables (page aligned: up to 510 bytes of alignment), the resource table and the rooms not in banks");
            ui.label("·");
            for b in &m.banks {
                let used: usize = x.rooms.iter().filter(|r| r.bank == Some(*b)).map(|r| r.stored).sum();
                let pct = 100.0 * used as f32 / BANK_BYTES as f32;
                let (bar, _) = ui.allocate_exact_size(vec2(60.0, 10.0), Sense::hover());
                ui.painter().rect_filled(bar, 2.0, theme::BG_FIELD);
                let fill = Rect::from_min_size(bar.min, vec2(bar.width() * (pct / 100.0).min(1.0), bar.height()));
                ui.painter().rect_filled(fill, 2.0, if used > BANK_BYTES { theme::ERROR } else { theme::ACCENT });
                ui.painter().rect_stroke(bar, 2.0, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
                ui.label(format!("bank {b}: {} B of 16 KB ({})", fmt_thousands(used as u64), fmt_pct(pct))).on_hover_text("ZX0-packed rooms in this 128K bank (16,384 bytes)");
                ui.label("·");
            }
            let n48 = m.rooms.iter().filter(|r| r.on48).count();
            let banked = x.rooms.iter().filter(|r| r.bank.is_some()).count();
            ui.label(format!("rooms: {n48} on the 48K, {} on the 128K{}", m.rooms.len(), if banked > 0 { format!(" ({banked} in banks)") } else { String::new() }))
                .on_hover_text("The 48K runs its rooms only (from main RAM); the 128K all of them");
            ui.label("·");
            match room_change_cost() {
                Some((lo, hi, src)) => {
                    ui.label(format!("room change {}–{} T ({:.1}–{:.1} frames)", fmt_thousands(lo), fmt_thousands(hi), lo as f64 / FRAME_48K, hi as f64 / FRAME_48K))
                        .on_hover_text(format!("Unpack and draw a room, each time the player goes through an exit; frames of the 48K's 69,888 T. Source: {src}"));
                }
                None => {
                    ui.label("room change –").on_hover_text("map.asm has no cost lines for room_load and room_show");
                }
            }
            ui.separator();
            ui.label(RichText::new(format!("file {}", fmt_bytes(zx_assets::cost::doc_bytes(&s.doc) + x.main_bytes))).color(theme::TEXT_WEAK)).on_hover_text("Every item of the file as exported, the map's main RAM included");
        });
        true
    }

    fn keys(&mut self, ctx: &egui::Context, s: &mut Session) {
        let Some(m) = self.map(s) else { return };
        use egui::{Key as K, Modifiers as M};
        let pressed = |k: K| ctx.input_mut(|i| i.consume_key(M::NONE, k));
        for md in Mode::ALL {
            if pressed(md.key()) {
                self.mode = md;
                if md == Mode::Arcs {
                    self.show_arcs = true;
                }
            }
        }
        if pressed(K::F) {
            self.show_flags = !self.show_flags;
        }
        if pressed(K::E) {
            self.show_ents = !self.show_ents;
        }
        if pressed(K::R) {
            self.show_reach = !self.show_reach;
        }
        if pressed(K::W) {
            self.view = if self.view == View::Room { View::World } else { View::Room };
        }
        if pressed(K::Comma) && !m.rooms.is_empty() {
            self.go((self.room + m.rooms.len() - 1) % m.rooms.len());
        }
        if pressed(K::Period) && !m.rooms.is_empty() {
            self.go((self.room + 1) % m.rooms.len());
        }
        let i = m.meta_index(self.brush).unwrap_or(0) as i32;
        let step = |by: i32| {
            m.metas.get((i + by).rem_euclid(m.metas.len().max(1) as i32) as usize).map(|x| x.key)
        };
        if pressed(K::OpenBracket)
            && let Some(k) = step(-1)
        {
            self.brush = k;
        }
        if pressed(K::CloseBracket)
            && let Some(k) = step(1)
        {
            self.brush = k;
        }
        if self.ent_sel.is_some() && (pressed(K::Delete) || pressed(K::Backspace)) {
            self.delete_entity(s, &m);
        }
    }
}

/// The map editor's keys for the Keys tab (single letters only while the
/// room view has the keys). Keep in step with `Rooms::keys`.
pub const KEYS: &[(&str, &str)] = &[
    ("B G A I", "Paint, fill, auto-tile, pick a meta-tile (a right click or Alt+click picks too)"),
    ("N S J", "Entities (click places, drag moves), set the start, jump arcs from a standing place"),
    ("[ / ]", "The previous / next meta-tile as the brush"),
    (", / .", "The previous / next room"),
    ("W", "The world view (every room and its links) / the room"),
    ("F E R", "Flag overlay, entity layer, reachability overlay on / off"),
    ("Delete", "Delete the selected entity"),
    ("Wheel, Space + drag, middle drag", "Zoom round the pointer, pan"),
];
