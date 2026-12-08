//! The map studio's scroll maps (K6: U5.4's `MapKind::Scroll`): one wide
//! world, the map's rooms side by side (`at 0 0`, `at 1 0`, ...), shown by
//! the Kit's scroll module (games/kit/scroll.asm) as parallax strip
//! layers. The model is `zx_assets::map::scroll`; the map editor
//! (rooms.rs) calls in here for what is a scroll map's own:
//!
//! * the layer panel (Properties, "Scroll layers"): wrap, and the layers
//!   (add, delete, reorder; name, rows, top line, shift, 8-px steps,
//!   narrow rings, columns, width, chase), each with what it comes to
//!   (lines, its map's width: a pattern or a map, ring bytes, attribute)
//!   and the map's `scroll_check` problems. Every change is one named undo
//!   step (`Op::Put` of the whole map item; a drag one step);
//! * the parallax view (the central "Parallax" view): the 256 × 192
//!   screen as the Kit shows the layers at a camera x, each layer in its
//!   attribute's colours, from `scroll::layer_picture` (each layer's map
//!   read once into a strip, then cut at the camera: the same bytes), a
//!   camera slider, a drag pans, Play moves the camera 2 px a frame at 50
//!   frames a second (round the world when it wraps);
//! * the cost bar: scl_draw's `;@ cost` line for one update with every
//!   layer moving (`scroll::draw_cost`), its share of a 48K and a 128K
//!   frame, 50 or 25 fps, the rings' bytes, main RAM.
//!
//! Scroll maps have no platform physics: rooms.rs leaves out jump arcs,
//! the reachability and Play from here for them (`MapKind::physics`).

use std::rc::Rc;

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use zx_assets::Op;
use zx_assets::cost::{KitCosts, fmt_bytes, fmt_pct, fmt_thousands};
use zx_assets::map::MapItem;
use zx_assets::map::scroll::{self, Layer, SCL_MAX};
use zx_assets::model::Document;
use zx_gfx::Image;

use super::Session;
use super::canvas::{self, CanvasState, ZOOMS};
use crate::ui::studio::{COLOUR_NAMES, CachedTexture, hash_of};
use crate::ui::theme::{self, Status};

/// A 48K frame and a 128K frame, T-states.
pub const FRAME_48K: u32 = 69_888;
pub const FRAME_128K: u32 = 70_908;
/// Where no layer is (the game's own: sky, sprites, HUD).
pub const NOT_LAYER: [u8; 4] = [20, 21, 25, 255];
/// Room for the layer labels right of the picture (points).
const LABELS_W: f32 = 170.0;

fn zx_rgba(c: u8) -> [u8; 4] {
    let [r, g, b] = zx_gfx::palette::PALETTE[(c & 15) as usize];
    [r, g, b, 255]
}

/// Ink and paper (0-15) of an attribute.
fn attr_colours(a: u8) -> (u8, u8) {
    let bright = (a >> 6) & 1;
    ((a & 7) | bright << 3, ((a >> 3) & 7) | bright << 3)
}

/// "green on black, bright".
fn attr_words(a: u8) -> String {
    let name = |c: u8| COLOUR_NAMES[(c & 7) as usize].to_lowercase();
    format!("{} on {}{}{}", name(a), name(a >> 3), if a & 64 != 0 { ", bright" } else { "" }, if a & 128 != 0 { ", flash" } else { "" })
}

fn weak(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).small().color(theme::TEXT_WEAK)
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

/// The world's width in pixels.
pub fn world_px(m: &MapItem) -> usize {
    m.world_cols() * 8
}

/// The map's short note (the header, Properties): its world, wrap,
/// layers, rings.
pub fn note(m: &MapItem) -> String {
    let s = &m.scroll;
    let layers = match s.layers.len() {
        0 => "no layers".to_string(),
        1 => "1 layer".to_string(),
        n => format!("{n} layers"),
    };
    format!(
        "scroll map: a world {} px wide ({} rooms), {}; {layers}, rings {} B; no platform physics",
        fmt_thousands(world_px(m) as u64),
        m.rooms.len(),
        if s.wrap { "wraps" } else { "does not wrap" },
        fmt_thousands(s.ring_bytes() as u64)
    )
}

/// The world view's caption for a scroll map.
pub fn world_caption(m: &MapItem) -> String {
    let first = m.world_rooms().first().map_or(String::new(), |&r| m.rooms[r].name.clone());
    format!(
        "One world, left to right: {} rooms of {}×{} meta-tiles, {} px{}. Double-click a room to edit it.",
        m.rooms.len(),
        m.size.0,
        m.size.1,
        fmt_thousands(world_px(m) as u64),
        if m.scroll.wrap { format!("; it wraps: the last room joins the first ({first})") } else { String::new() }
    )
}

/// How fast a layer moves for its shift.
pub fn speed_words(shift: u8) -> String {
    match shift {
        0 => "with the camera".into(),
        16.. => "still".into(),
        s => format!("1/{} of its speed", 1u32 << s),
    }
}

/// What a layer comes to: lines, its map (a pattern of 32 columns or
/// fewer, filled once; a map, composed as it moves), ring bytes, colours.
pub fn layer_facts(m: &MapItem, l: &Layer) -> String {
    let w = m.layer_width(l);
    let kind = if m.layer_is_map(l) { "map" } else { "pattern" };
    format!("{} lines · {kind} {w} tile columns · ring {} B · {}", l.lines(), fmt_thousands(l.ring_bytes() as u64), attr_words(m.layer_attr(l)))
}

// ---- the picture ----

/// A layer's whole map, one period: `rows` lines of `width` bytes, as
/// `layer_picture` shows it; and its attribute.
#[derive(Clone, Debug)]
pub struct Strip {
    pub width: usize,
    pub rows: Vec<Vec<u8>>,
    pub attr: u8,
}

/// Each layer's strip, read from `scroll::layer_picture` (a copy of the
/// layer at x 0, 256, 512 ... in 8-px steps, all 32 columns).
pub fn layer_strips(doc: &Document, m: &MapItem) -> Result<Vec<Strip>, String> {
    m.scroll
        .layers
        .iter()
        .map(|l| {
            let w = m.layer_width(l).max(1);
            let probe = Layer { shift: 0, coarse: true, col: 0, cols: 32, width: Some(w), ..l.clone() };
            let mut rows = vec![Vec::with_capacity(w); l.lines()];
            let mut x = 0;
            while x < w {
                let pic = scroll::layer_picture(doc, m, &probe, (x * 8) as u32)?;
                for (row, line) in rows.iter_mut().zip(&pic) {
                    row.extend(line.iter().take(w - x));
                }
                x += 32;
            }
            Ok(Strip { width: w, rows, attr: m.layer_attr(l) })
        })
        .collect()
}

/// The layer's x at camera x `cam` (as the Kit: x >> shift, in its
/// steps, round its map's `w` tile columns).
pub fn layer_pos(l: &Layer, w: usize, cam: u32) -> usize {
    let pos = if l.shift >= 16 { 0 } else { (cam >> l.shift) as usize };
    (pos % (w.max(1) * 8)) & !(l.step() - 1)
}

/// The 8 pixels of a strip line from pixel `px` (round its period).
fn strip_byte(row: &[u8], px: usize) -> u8 {
    if row.is_empty() {
        return 0;
    }
    let px = px % (row.len() * 8);
    let (i, sh) = (px / 8, px % 8);
    if sh == 0 { row[i] } else { row[i] << sh | row[(i + 1) % row.len()] >> (8 - sh) }
}

/// A layer's bytes at camera x: `lines` lines of `cols` bytes, the same
/// as `scroll::layer_picture`.
pub fn layer_bytes(st: &Strip, l: &Layer, cam: u32) -> Vec<Vec<u8>> {
    let pos = layer_pos(l, st.width, cam);
    st.rows.iter().map(|row| (0..l.cols as usize).map(|j| strip_byte(row, pos + (l.col as usize + j) * 8)).collect()).collect()
}

/// The screen as the Kit shows the layers at camera x: each layer's
/// bytes from its top line and column in its attribute's ink and paper;
/// the rest `NOT_LAYER`.
pub fn compose(m: &MapItem, strips: &[Strip], cam: u32) -> Image {
    let mut img = Image::filled(256, 192, NOT_LAYER);
    for (l, st) in m.scroll.layers.iter().zip(strips) {
        let (ink, paper) = attr_colours(st.attr);
        let (ink, paper) = (zx_rgba(ink), zx_rgba(paper));
        for (k, row) in layer_bytes(st, l, cam).iter().enumerate() {
            let y = l.top as usize + k;
            if y >= 192 {
                break;
            }
            for (j, b) in row.iter().enumerate() {
                let cx = l.col as usize + j;
                if cx >= 32 {
                    break;
                }
                for bit in 0..8 {
                    img.set(cx * 8 + bit, y, if b & (0x80 >> bit) != 0 { ink } else { paper });
                }
            }
        }
    }
    img
}

/// The parallax picture at camera x (the strips read anew).
#[cfg_attr(not(test), allow(dead_code))]
pub fn parallax_image(doc: &Document, m: &MapItem, cam: u32) -> Result<Image, String> {
    Ok(compose(m, &layer_strips(doc, m)?, cam))
}

// ---- the cost ----

/// Frames scl_draw's upper bound takes, and the words: one frame is 50
/// fps (✔), two 25 fps (⚠), more slower (✖).
pub fn fps_verdict(hi: u32) -> (Status, String) {
    let n48 = hi.div_ceil(FRAME_48K).max(1);
    let n128 = hi.div_ceil(FRAME_128K).max(1);
    let words = |n: u32| match n {
        1 => "fits one frame: 50 fps".to_string(),
        2 => "two frames: 25 fps".to_string(),
        n => format!("{n} frames: {:.1} fps", 50.0 / n as f32),
    };
    let level = match n48 {
        1 => Status::Ok,
        2 => Status::Warn,
        _ => Status::Error,
    };
    if n48 == n128 { (level, format!("{} on both machines", words(n48))) } else { (level, format!("128K {}; 48K {}", words(n128), words(n48))) }
}

/// The cost bar for a scroll map: main RAM (or why it does not export),
/// the rings, scl_draw an update and its share of the frames, the fps.
pub fn cost_bar(ui: &mut egui::Ui, s: &Session, m: &MapItem, main: Result<usize, String>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{}:", m.name)).strong());
        match &main {
            Ok(b) => ui.label(format!("main RAM {}", fmt_bytes(*b))).on_hover_text("The layers' scl_def records, attributes and maps, the entities and the glyph planes (page aligned: up to 255 bytes of alignment); the rings are the game's"),
            Err(e) => ui.label(theme::status_text(Status::Error, format!("not exportable: {e}"))),
        };
        ui.label("·");
        ui.label(format!("rings {}", fmt_bytes(m.scroll.ring_bytes())))
            .on_hover_text(format!("{} bytes the game gives the rings: <label>_RING the pattern layers' (filled once), <label>_MRING the map layers' (written as it moves: below $C000 with the 128K's flip), 32-aligned; each layer phases × lines × 64 bytes (narrow: 32; char steps: one phase)", fmt_thousands(m.scroll.ring_bytes() as u64)));
        ui.label("·");
        match scroll::draw_cost(m, KitCosts::builtin()) {
            Some(d) => {
                let t = if d.lo == d.hi { fmt_thousands(d.hi as u64) } else { format!("{}–{}", fmt_thousands(d.lo as u64), fmt_thousands(d.hi as u64)) };
                let tip = format!(
                    "The `;@ cost` contract of scl_draw (scroll.asm), uncontended, for one update with every layer moving: {}. Contention adds 10-20 % while the picture is shown, and composing new map columns adds a little: about 90 T a line a column (270 with 2-pixel steps: all four phases)",
                    d.source
                );
                ui.label(format!("scl_draw {t} T an update")).on_hover_text(tip);
                ui.label(format!(
                    "{} of a 48K frame ({} T), {} of a 128K frame ({} T)",
                    fmt_pct(100.0 * d.hi as f32 / FRAME_48K as f32),
                    fmt_thousands(FRAME_48K as u64),
                    fmt_pct(100.0 * d.hi as f32 / FRAME_128K as f32),
                    fmt_thousands(FRAME_128K as u64)
                ))
                .on_hover_text("The upper bound's share of a frame; the rest is the sprites' and the game's");
                let (level, words) = fps_verdict(d.hi);
                ui.label(theme::status_text(level, words)).on_hover_text(format!(
                    "One frame: 50 updates a second; two: 25 (the 128K flips screens; the 48K races the beam). It leaves {} T of the 48K's frame",
                    fmt_thousands(FRAME_48K.saturating_sub(d.hi) as u64)
                ));
            }
            None => {
                ui.label("scl_draw –").on_hover_text("No layers to draw yet (or scroll.asm has no cost line)");
            }
        }
        ui.separator();
        let file = zx_assets::cost::doc_bytes(&s.doc) + main.as_ref().copied().unwrap_or(0);
        ui.label(RichText::new(format!("file {}", fmt_bytes(file))).color(theme::TEXT_WEAK)).on_hover_text("Every item of the file as exported, the map's main RAM included");
    });
}

// ---- edits ----

/// A new layer: the next tile rows below the last layer's, one row, under
/// it on the screen (the first: every row at the screen's bottom).
pub fn new_layer(m: &MapItem) -> Layer {
    let name = (m.scroll.layers.len()..).map(|i| format!("layer{i}")).find(|n| !m.scroll.layers.iter().any(|l| l.name == *n)).expect("a free name");
    let rows = m.world_rows().max(1);
    match m.scroll.layers.last() {
        None => {
            let k = rows.min(24);
            Layer::new(&name, 0, k, (192 - k * 8) as u8, 0)
        }
        Some(l) => {
            let row = if l.row + l.rows < rows { l.row + l.rows } else { 0 };
            let below = l.top as usize + l.lines();
            Layer::new(&name, row, 1, if below + 8 <= 192 { below as u8 } else { 0 }, 0)
        }
    }
}

/// The undo step's name for a layer changed from `a` to `b`.
pub fn change_label(a: &Layer, b: &Layer) -> String {
    let what = if (a.row, a.rows) != (b.row, b.rows) {
        "rows".to_string()
    } else if a.top != b.top {
        "top line".into()
    } else if a.shift != b.shift {
        "shift".into()
    } else if a.coarse != b.coarse {
        format!("char steps {}", on_off(b.coarse))
    } else if a.narrow != b.narrow {
        format!("narrow rings {}", on_off(b.narrow))
    } else if a.chase != b.chase {
        format!("chase {}", on_off(b.chase))
    } else if (a.col, a.cols) != (b.col, b.cols) {
        "columns".into()
    } else if a.width != b.width {
        if b.width.is_none() { "width auto".into() } else { "width".into() }
    } else {
        "settings".into()
    };
    format!("Layer {}: {what}", a.name)
}

/// A layer's name: letters, digits and _, not another layer's.
pub fn check_name(m: &MapItem, i: usize, to: &str) -> Result<(), String> {
    if to.is_empty() || !to.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("'{to}': a layer's name is letters, digits and _"));
    }
    if m.scroll.layers.iter().enumerate().any(|(k, l)| k != i && l.name == to) {
        return Err(format!("there is a layer {to} already"));
    }
    Ok(())
}

/// Apply a change: a drag is one stroke (the host ends it when the button
/// comes up), anything else a step.
fn edit(s: &mut Session, dragged: bool, label: &str, m: &MapItem) {
    let op = Op::Put { item: m.to_item(), at: None };
    if dragged {
        s.stroke(label, op);
    } else {
        s.apply(label, op);
    }
}

// ---- the editor's state ----

/// The scroll map's panel and parallax view (kept by the map editor).
pub struct ScrollUi {
    /// The camera's x, world pixels.
    pub cam: u32,
    pub playing: bool,
    /// Pixels a frame while playing.
    pub speed: u32,
    /// The layers' names and lines on the picture.
    pub labels: bool,
    /// The parallax view's rectangle (scripts click in it).
    pub rect: Rect,
    acc: f32,
    pan: f32,
    strips: Option<(u64, Rc<Result<Vec<Strip>, String>>)>,
    tex: CachedTexture,
    /// A layer's name being typed: (layer, text).
    edit: Option<(usize, String)>,
    seen: Option<String>,
}

impl Default for ScrollUi {
    fn default() -> ScrollUi {
        ScrollUi { cam: 0, playing: false, speed: 2, labels: true, rect: Rect::NOTHING, acc: 0.0, pan: 0.0, strips: None, tex: CachedTexture::default(), edit: None, seen: None }
    }
}

impl ScrollUi {
    /// The camera's furthest x: round the world when it wraps, else a
    /// screen short of its end.
    pub fn max_cam(&self, m: &MapItem) -> u32 {
        let w = world_px(m) as u32;
        if m.scroll.wrap { w.saturating_sub(1) } else { w.saturating_sub(256) }
    }

    /// Keep the camera in the world (a map opened starts at x 0).
    pub fn fix(&mut self, m: &MapItem) {
        if self.seen.as_deref() != Some(m.name.as_str()) {
            self.seen = Some(m.name.clone());
            (self.cam, self.playing, self.edit) = (0, false, None);
        }
        let w = world_px(m) as u32;
        if m.scroll.wrap && w > 0 {
            self.cam %= w;
        } else {
            self.cam = self.cam.min(self.max_cam(m));
        }
    }

    /// Move the camera `frames` frames on at `speed`: round the world when
    /// it wraps, else to its end, where playing stops.
    pub fn advance(&mut self, m: &MapItem, frames: u32) {
        let w = world_px(m) as u32;
        if w == 0 {
            self.playing = false;
            return;
        }
        for _ in 0..frames {
            let next = self.cam + self.speed;
            if m.scroll.wrap {
                self.cam = next % w;
            } else if next >= self.max_cam(m) {
                self.cam = self.max_cam(m);
                self.playing = false;
                break;
            } else {
                self.cam = next;
            }
        }
    }

    /// The layers' strips of this version (cached).
    fn strips(&mut self, s: &Session, m: &MapItem) -> Rc<Result<Vec<Strip>, String>> {
        let key = hash_of(&(s.version, &m.name));
        if self.strips.as_ref().is_none_or(|x| x.0 != key) {
            self.strips = Some((key, Rc::new(layer_strips(&s.doc, m))));
        }
        self.strips.as_ref().expect("strips").1.clone()
    }

    /// Properties' "Scroll layers": wrap, the layers and what they come
    /// to, the problems.
    pub fn panel(&mut self, ui: &mut egui::Ui, s: &mut Session, m: &MapItem) {
        self.fix(m);
        ui.label(weak(note(m)));
        let mut change: Option<(String, MapItem, bool)> = None;
        ui.horizontal_wrapped(|ui| {
            let mut wrap = m.scroll.wrap;
            if ui.checkbox(&mut wrap, "the world wraps").on_hover_text("The last room joins the first: the camera goes round and round (wrap)").changed() {
                let mut n = m.clone();
                n.scroll.wrap = wrap;
                change = Some((format!("World wraps: {}", on_off(wrap)), n, false));
            }
            let mut kit = m.scroll.kit_glyphs;
            if ui
                .checkbox(&mut kit, "tiles in the Kit's glyph planes")
                .on_hover_text("glyphs kit: the layers draw from the Kit's GLYPHS planes (the game puts the tiles there from glyph0); the export then has no planes of its own, only the tiles' bytes")
                .changed()
            {
                let mut n = m.clone();
                n.scroll.kit_glyphs = kit;
                change = Some((format!("Kit's glyph planes: {}", on_off(kit)), n, false));
            }
            if ui.button("+ Layer").on_hover_text("A new layer: the tile rows below the last layer's, under it on the screen").clicked() {
                let mut n = m.clone();
                let l = new_layer(m);
                let label = format!("Add layer {}", l.name);
                n.scroll.layers.push(l);
                change = Some((label, n, false));
            }
        });
        if m.scroll.layers.len() > SCL_MAX {
            ui.label(theme::status_text(Status::Warn, format!("{} layers: scroll.asm's SCL_MAX is {SCL_MAX}: raise it in the project (8 at most)", m.scroll.layers.len())));
        }
        let (rows, cols, len) = (m.world_rows().max(1), m.world_cols().max(1), m.scroll.layers.len());
        for (i, l) in m.scroll.layers.iter().enumerate() {
            ui.push_id(("scl-layer", i), |ui| {
                ui.group(|ui| {
                    let mut nl = l.clone();
                    let mut dragged = false;
                    let (mut rename, mut moved, mut delete) = (None, None, false);
                    ui.horizontal_wrapped(|ui| {
                        let mut text = match &self.edit {
                            Some((k, t)) if *k == i => t.clone(),
                            _ => l.name.clone(),
                        };
                        let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(80.0)).on_hover_text("The layer's name (letters, digits, _); Enter renames");
                        if r.changed() {
                            self.edit = Some((i, text.clone()));
                        }
                        if r.lost_focus() {
                            if text.trim() != l.name {
                                rename = Some(text.trim().to_string());
                            }
                            self.edit = None;
                        }
                        if ui.add_enabled(i > 0, egui::Button::new("⏶").small()).on_hover_text("Up: drawn earlier (scl_draw draws the layers in order)").clicked() {
                            moved = Some(i - 1);
                        }
                        if ui.add_enabled(i + 1 < len, egui::Button::new("⏷").small()).on_hover_text("Down: drawn later").clicked() {
                            moved = Some(i + 1);
                        }
                        if ui.add(egui::Button::new("✖").small()).on_hover_text("Delete the layer").clicked() {
                            delete = true;
                        }
                        let (ink, paper) = attr_colours(m.layer_attr(l));
                        let (sw, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        ui.painter().rect_filled(sw, 2.0, crate::ui::studio::zx_colour(paper));
                        ui.painter().rect_filled(sw.shrink(4.0), 1.0, crate::ui::studio::zx_colour(ink));
                        ui.label(weak(layer_facts(m, l))).on_hover_text("Lines on the screen; its map's width in tile columns (32 or fewer: a pattern, its ring filled once; more: a map, composed as it moves); its ring; the attribute most of its cells have (the game paints it)");
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("rows");
                        let a = ui.add(egui::DragValue::new(&mut nl.row).range(0..=rows - 1)).on_hover_text("The world's first tile row it shows (8 lines each)");
                        let b = ui.add(egui::DragValue::new(&mut nl.rows).range(1..=rows).prefix("× ")).on_hover_text("How many tile rows");
                        ui.label("top");
                        let c = ui.add(egui::DragValue::new(&mut nl.top).range(0..=191)).on_hover_text("Its top line on the screen (0-191)");
                        ui.label("shift");
                        let d = ui.add(egui::DragValue::new(&mut nl.shift).range(0..=16)).on_hover_text("It moves at the camera's x >> shift: 0 with the camera, 1 at half its speed, 2 a quarter ...; 16: still");
                        ui.label(weak(speed_words(nl.shift)));
                        dragged |= [&a, &b, &c, &d].iter().any(|r| r.dragged());
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut nl.coarse, "char steps").on_hover_text("8-pixel steps: one phase, a quarter of the ring; else 2-pixel steps (four phases)");
                        ui.checkbox(&mut nl.narrow, "narrow").on_hover_text("32-byte ring lines: half the memory, about 10 % slower (two copy runs a line)");
                        ui.checkbox(&mut nl.chase, "chase").on_hover_text("48K: copy behind the beam (a layer high on the screen)");
                        ui.label("cols");
                        let e = ui.add(egui::DragValue::new(&mut nl.col).range(0..=31)).on_hover_text("The first byte column on the screen");
                        let f = ui.add(egui::DragValue::new(&mut nl.cols).range(1..=32).prefix("× ")).on_hover_text("How many byte columns (all 32: the whole width)");
                        dragged |= e.dragged() || f.dragged();
                        ui.label("width");
                        let mut auto = nl.width.is_none();
                        if ui.checkbox(&mut auto, "auto").on_hover_text("Its map: the world's width >> shift (a layer at a quarter of the speed a quarter of the world wide, so it comes round with it); else a number of tile columns").changed() {
                            nl.width = if auto { None } else { Some(m.layer_width(l)) };
                        }
                        match &mut nl.width {
                            Some(w) => {
                                let g = ui.add(egui::DragValue::new(w).range(1..=cols).suffix(" tiles")).on_hover_text("Tile columns of its map (the world's first ones)");
                                dragged |= g.dragged();
                            }
                            None => {
                                ui.label(weak(format!("{} tiles", m.layer_width(l))));
                            }
                        }
                    });
                    if change.is_some() || !(delete || moved.is_some() || rename.is_some() || nl != *l) {
                        return;
                    }
                    let mut n = m.clone();
                    if delete {
                        n.scroll.layers.remove(i);
                        change = Some((format!("Delete layer {}", l.name), n, false));
                    } else if let Some(j) = moved {
                        n.scroll.layers.swap(i, j);
                        change = Some((format!("Move layer {} {}", l.name, if j < i { "up" } else { "down" }), n, false));
                    } else if let Some(to) = rename {
                        match check_name(m, i, &to) {
                            Ok(()) => {
                                n.scroll.layers[i].name = to.clone();
                                change = Some((format!("Rename layer {} to {to}", l.name), n, false));
                            }
                            Err(e) => s.note(Status::Error, e),
                        }
                    } else if nl != *l {
                        let label = change_label(l, &nl);
                        n.scroll.layers[i] = nl;
                        change = Some((label, n, dragged));
                    }
                });
            });
        }
        if let Some((label, n, dragged)) = change {
            edit(s, dragged, &label, &n);
        }
        let problems = m.scroll_check();
        for p in &problems {
            ui.label(theme::status_text(Status::Error, p));
        }
        if problems.is_empty() {
            ui.label(theme::status_text(Status::Ok, "the layers fit: no problems")).on_hover_text("scroll_check: rooms in a row, rows in the map, lines on the screen, patterns that fill the ring, no jump at the wrap, no overlaps");
        } else {
            ui.label(weak("The build refuses the map until these are fixed."));
        }
    }

    /// The central "Parallax" view: the screen as the Kit shows the layers
    /// at the camera, the camera's controls, Play.
    pub fn preview(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, m: &MapItem) {
        self.fix(m);
        let max = self.max_cam(m);
        ui.horizontal_wrapped(|ui| {
            let play = if self.playing { "Pause" } else { "▶ Play" };
            if ui.button(play).on_hover_text("Move the camera right, its speed in pixels a frame at 50 frames a second (round the world when it wraps; else it stops at the end)").clicked() {
                self.playing = !self.playing;
                if self.playing && !m.scroll.wrap && self.cam >= max {
                    self.cam = 0;
                }
                self.acc = 0.0;
            }
            if ui.button("⏴ x 0").on_hover_text("The camera back to the world's left edge").clicked() {
                self.cam = 0;
            }
            ui.label("camera x");
            ui.add(egui::Slider::new(&mut self.cam, 0..=max)).on_hover_text("The camera's x in world pixels (scl_move's); drag the picture to pan");
            ui.add(egui::DragValue::new(&mut self.speed).range(1..=16).suffix(" px a frame")).on_hover_text("Play's speed");
            ui.toggle_value(&mut self.labels, "Labels").on_hover_text("The layers' names and bands, and what is not a layer");
        });
        let status_h = ui.text_style_height(&egui::TextStyle::Small) + 8.0;
        let avail = ui.available_size() - vec2(0.0, status_h);
        let (rect, _) = ui.allocate_exact_size(vec2(avail.x.max(160.0), avail.y.max(140.0)), Sense::hover());
        let resp = ui.interact(rect, canvas::canvas_id(), Sense::click_and_drag());
        cv.rect = rect;
        self.rect = rect;
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
        }
        cv.focused = resp.has_focus() || (resp.hovered() && ui.memory(|mm| mm.focused().is_none()));
        let w = world_px(m) as i64;
        // A drag pans (the picture follows the pointer).
        if resp.dragged() && w > 0 {
            let z = self.zoom(rect);
            self.pan -= resp.drag_delta().x / z;
            let whole = self.pan.trunc();
            self.pan -= whole;
            let to = self.cam as i64 + whole as i64;
            self.cam = if m.scroll.wrap { to.rem_euclid(w) as u32 } else { to.clamp(0, max as i64) as u32 };
        }
        if self.playing {
            let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.1);
            self.acc += dt;
            let n = (self.acc * 50.0).floor();
            self.acc -= n / 50.0;
            self.advance(m, n as u32);
            ui.ctx().request_repaint();
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        if m.scroll.layers.is_empty() {
            p.text(rect.center(), Align2::CENTER_CENTER, "No layers yet: + Layer under Scroll layers (Properties)", FontId::proportional(14.0), theme::TEXT_WEAK);
            ui.label(weak(note(m)));
            return;
        }
        let strips_rc = self.strips(s, m);
        let strips = match &*strips_rc {
            Ok(st) => st,
            Err(e) => {
                p.text(rect.center(), Align2::CENTER_CENTER, format!("✖ {e}"), FontId::proportional(14.0), theme::ERROR);
                ui.label(weak(note(m)));
                return;
            }
        };
        let cam = self.cam;
        let poss: Vec<usize> = m.scroll.layers.iter().zip(strips).map(|(l, st)| layer_pos(l, st.width, cam)).collect();
        let z = self.zoom(rect);
        let size = vec2(256.0 * z, 192.0 * z);
        let origin = (rect.center() - vec2(size.x + if self.labels { LABELS_W } else { 0.0 }, size.y) / 2.0).round();
        let pic = Rect::from_min_size(origin, size);
        let key = hash_of(&(s.version, &m.name, &poss, s.vision.word(), "parallax"));
        let vision = s.vision;
        let id = self
            .tex
            .get(ui.ctx(), "map-parallax", key, || {
                let pic = compose(m, strips, cam);
                if vision == zx_assets::cvd::Vision::Normal { pic } else { zx_assets::cvd::simulate(&pic, vision) }
            })
            .id();
        p.image(id, pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        p.rect_stroke(pic.expand(1.0), 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
        let at = |x: f32, y: f32| pos2(origin.x + x * z, origin.y + y * z);
        if self.labels {
            overlay(&p, m, &poss, at, pic);
        }
        if cv.focused {
            p.rect_stroke(rect, 0.0, Stroke::new(1.5, theme::ACCENT_TEXT.gamma_multiply(0.7)), StrokeKind::Inside);
        }
        let label = format!("Parallax view of map {} at camera x {cam}", m.name);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &label));
        let mut parts = vec![format!("camera x {cam} of {} px{}", fmt_thousands(w as u64), if m.scroll.wrap { " (wraps)" } else { "" })];
        for (l, pos) in m.scroll.layers.iter().zip(&poss) {
            parts.push(format!("{} at {pos}{}", l.name, if l.coarse { " (8-px steps)" } else { "" }));
        }
        parts.push(format!("×{}", z as u32));
        ui.label(weak(parts.join(" · ")));
    }

    /// The largest zoom showing the screen (and the labels beside it).
    fn zoom(&self, rect: Rect) -> f32 {
        let room = rect.size() - vec2(16.0 + if self.labels { LABELS_W } else { 0.0 }, 16.0);
        ZOOMS.iter().rev().find(|&&z| 256.0 * z <= room.x && 192.0 * z <= room.y).copied().unwrap_or(1.0)
    }
}

/// The layers' bands and names beside the picture; the lines no layer
/// covers hatched (the game's own).
fn overlay(p: &egui::Painter, m: &MapItem, poss: &[usize], at: impl Fn(f32, f32) -> Pos2, pic: Rect) {
    let mut covered = [false; 192];
    for l in &m.scroll.layers {
        for y in l.top as usize..(l.top as usize + l.lines()).min(192) {
            covered[y] = true;
        }
    }
    let mut y = 0;
    let mut biggest: Option<Rect> = None;
    while y < 192 {
        if covered[y] {
            y += 1;
            continue;
        }
        let y0 = y;
        while y < 192 && !covered[y] {
            y += 1;
        }
        let band = Rect::from_min_max(at(0.0, y0 as f32), at(256.0, y as f32));
        canvas::hatch(p, band, theme::LINE, 10.0);
        if biggest.is_none_or(|b| band.height() > b.height()) {
            biggest = Some(band);
        }
    }
    if let Some(b) = biggest.filter(|b| b.height() >= 16.0) {
        let g = p.layout_no_wrap("not a layer: the game's own (sky, sprites, HUD)".to_string(), FontId::proportional(12.0), theme::TEXT_WEAK);
        let r = Rect::from_center_size(b.center(), g.size() + vec2(8.0, 4.0));
        p.rect_filled(r, 2.0, Color32::from_black_alpha(190));
        p.galley(r.min + vec2(4.0, 2.0), g, theme::TEXT_WEAK);
    }
    for (i, (l, pos)) in m.scroll.layers.iter().zip(poss).enumerate() {
        let c = theme::CHART[i % theme::CHART.len()];
        let band = Rect::from_min_max(at(l.col as f32 * 8.0, l.top as f32), at((l.col as f32 + l.cols as f32) * 8.0, (l.top as usize + l.lines()).min(192) as f32));
        p.rect_stroke(band, 0.0, Stroke::new(1.0, c.gamma_multiply(0.8)), StrokeKind::Inside);
        let text = format!("{} · x {pos} · {}{}", l.name, speed_words(l.shift), if m.layer_is_map(l) { " · map" } else { " · pattern" });
        let g = p.layout_no_wrap(text, FontId::proportional(12.0), Color32::WHITE);
        let lr = Rect::from_min_size(pos2(pic.right() + 8.0, band.center().y - g.size().y / 2.0), g.size() + vec2(6.0, 2.0));
        p.rect_filled(lr, 2.0, Color32::from_black_alpha(190));
        p.line_segment([pos2(pic.right() + 1.0, band.center().y), pos2(lr.left(), band.center().y)], Stroke::new(1.0, c));
        p.galley(lr.min + vec2(3.0, 1.0), g, c);
    }
}

#[cfg(test)]
mod tests {
    use zx_assets::Export;
    use zx_assets::map::MapKind;
    use zx_assets::model::{Item, Kind, StubItem, Tile, TilesItem};

    use super::super::costbar::CostBar;
    use super::super::rooms::{self, Rooms, View};
    use super::super::{Env, Plugin};
    use super::*;
    use crate::script::TextItem;

    /// A wide world for a game like Low Orbit: eight rooms of 4 × 3
    /// meta-tiles in a row (512 px), wrapping; hills (shift 2, a pattern
    /// 16 wide), a city (shift 1, narrow rings, 32 wide) and the ground
    /// (shift 0, 8-px steps, a map 64 wide).
    fn orbit_doc(wrap: bool) -> Document {
        let mut lines: Vec<String> = ["tiles tiles glyph 128", "size 4 3", "meta . 0 0 0 0 attr 7 7 7 7", "meta # 1 2 3 1 attr 68 68 68 68", "meta = 2 2 2 2 attr 5 5 5 5", "type start spawn 0", "type pod actor 4", "start a 8 100"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        if wrap {
            lines.push("wrap".into());
        }
        lines.extend(["layer hills rows 0 2 top 144 shift 2", "layer city rows 2 2 top 160 shift 1 narrow", "layer ground rows 4 2 top 176 shift 0 char"].map(String::from));
        for (i, name) in ["a", "b", "c", "d", "e", "f", "g", "h"].iter().enumerate() {
            lines.push(format!("room {name} at {i} 0"));
            lines.push(if i % 2 == 0 { "|.#..|" } else { "|#...|" }.into());
            lines.push(if i % 3 == 0 { "|.=#=|" } else { "|..#=|" }.into());
            lines.push("|====|".into());
        }
        let m = MapItem::from_stub(&StubItem { kind: Kind::Map, name: "orbit".into(), args: "scroll".into(), lines }).unwrap();
        let mut tiles = Vec::new();
        for i in 0..4usize {
            let mut sp = zx_gfx::Sprite::new(8, 8);
            for y in 0..8 {
                for x in 0..8 {
                    if (x * (i + 1) + y * 3) % 5 < i {
                        sp.set_pixel(x, y, true);
                    }
                }
            }
            tiles.push(Tile { sprite: sp, flags: Vec::new() });
        }
        let mut doc = Document::default();
        doc.format = 2;
        doc.export = Some(Export { path: "gen/orbit.asm".into(), prefix: "map_".into() });
        doc.items.push(Item::Tiles(TilesItem { name: "tiles".into(), w: 8, h: 8, tiles }));
        doc.items.push(m.to_item());
        doc
    }

    fn session(wrap: bool) -> Session {
        let mut s = Session::default();
        s.set_doc(orbit_doc(wrap));
        s.select("orbit");
        s
    }

    fn map(s: &Session) -> MapItem {
        MapItem::find(&s.doc, "orbit").unwrap()
    }

    /// One headless frame at `t` seconds with these events; the texts.
    fn frame(ctx: &egui::Context, t: f64, events: Vec<egui::Event>, f: &mut dyn FnMut(&mut egui::Ui)) -> Vec<TextItem> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 2400.0))),
            time: Some(t),
            predicted_dt: 0.02,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| f(ui));
        });
        out.textures_delta.clear();
        crate::script::texts(&out.shapes)
    }

    fn joined(t: &[TextItem]) -> String {
        t.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    /// The nth (from 1) text that is `want` exactly.
    fn find(t: &[TextItem], want: &str, nth: usize) -> Pos2 {
        t.iter().filter(|x| x.text == want).nth(nth - 1).unwrap_or_else(|| panic!("no {want} #{nth} in:\n{}", joined(t))).rect.center()
    }

    /// A click at `at` (pointer there, down, up), then a frame to settle.
    fn click(ctx: &egui::Context, t: &mut f64, at: Pos2, f: &mut dyn FnMut(&mut egui::Ui)) -> Vec<TextItem> {
        let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for ev in [vec![egui::Event::PointerMoved(at)], vec![b(true)], vec![b(false)]] {
            *t += 0.02;
            frame(ctx, *t, ev, f);
        }
        *t += 0.02;
        frame(ctx, *t, Vec::new(), f)
    }

    /// The layer panel draws each layer and what it comes to; its
    /// checkboxes and buttons are named undo steps that undo exactly.
    #[test]
    fn the_layer_panel_edits_and_undoes() {
        let mut s = session(true);
        assert!(map(&s).check(Some(&s.doc)).is_empty(), "{:?}", map(&s).check(Some(&s.doc)));
        let before = s.doc.clone();
        let mut r = Rooms::default();
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let mut t = 0.0;
        let mut texts = Vec::new();
        for _ in 0..2 {
            t += 0.02;
            texts = frame(&ctx, t, Vec::new(), &mut |ui: &mut egui::Ui| r.properties(ui, &mut s));
        }
        let all = joined(&texts);
        for want in [
            "Scroll layers",
            "hills",
            "city",
            "ground",
            "the world wraps",
            "scroll map: a world 512 px wide (8 rooms), wraps; 3 layers, rings 7,168 B; no platform physics",
            "16 lines · pattern 16 tile columns · ring 4,096 B",
            "16 lines · pattern 32 tile columns · ring 2,048 B",
            "16 lines · map 64 tile columns · ring 1,024 B · cyan on black",
            "1/4 of its speed",
            "the layers fit",
        ] {
            assert!(all.contains(want), "{want} not drawn:\n{all}");
        }

        // The first layer's "narrow": a step named after it.
        click(&ctx, &mut t, find(&texts, "narrow", 1), &mut |ui: &mut egui::Ui| r.properties(ui, &mut s));
        assert!(map(&s).scroll.layers[0].narrow, "hills' rings narrow");
        assert_eq!(s.undo.undo_label(), Some("Layer hills: narrow rings on"));
        assert_eq!(map(&s).scroll.ring_bytes(), 7168 - 2048);
        s.undo();
        assert_eq!(s.doc, before);

        // Down: hills drawn after the city (the layout is as at first).
        click(&ctx, &mut t, find(&texts, "⏷", 1), &mut |ui: &mut egui::Ui| r.properties(ui, &mut s));
        let names: Vec<String> = map(&s).scroll.layers.iter().map(|l| l.name.clone()).collect();
        assert_eq!(names, ["city", "hills", "ground"]);
        assert_eq!(s.undo.undo_label(), Some("Move layer hills down"));
        s.undo();
        assert_eq!(s.doc, before);

        // + Layer, then the wrap off.
        let texts = click(&ctx, &mut t, find(&texts, "+ Layer", 1), &mut |ui: &mut egui::Ui| r.properties(ui, &mut s));
        let m = map(&s);
        assert_eq!(m.scroll.layers.len(), 4);
        assert_eq!(m.scroll.layers[3], Layer::new("layer3", 0, 1, 0, 0), "no rows after the ground's: row 0, at the top");
        assert_eq!(s.undo.undo_label(), Some("Add layer layer3"));
        assert!(joined(&texts).contains("layer3"));
        click(&ctx, &mut t, find(&texts, "the world wraps", 1), &mut |ui: &mut egui::Ui| r.properties(ui, &mut s));
        assert!(!map(&s).scroll.wrap);
        assert_eq!(s.undo.undo_label(), Some("World wraps: off"));
        while s.undo.can_undo() {
            s.undo();
        }
        assert_eq!(s.doc, before);

        // The pure parts: labels, names, a first layer.
        let l = &map(&s).scroll.layers[0];
        assert_eq!(change_label(l, &Layer { top: 150, ..l.clone() }), "Layer hills: top line");
        assert_eq!(change_label(l, &Layer { width: Some(8), ..l.clone() }), "Layer hills: width");
        assert!(check_name(&map(&s), 0, "city").is_err() && check_name(&map(&s), 0, "two words").is_err() && check_name(&map(&s), 0, "far_hills").is_ok());
        let mut bare = map(&s);
        bare.scroll.layers.clear();
        assert_eq!(new_layer(&bare), Layer::new("layer0", 0, 6, 144, 0), "every row at the screen's bottom");
    }

    /// The parallax picture is the Kit's: each layer's bytes at a camera x
    /// are layer_picture's, drawn in its attribute's colours from its top
    /// line; Play moves the camera and wraps (or stops at the end).
    #[test]
    fn the_parallax_picture_and_play() {
        let s = session(true);
        let m = map(&s);
        let strips = layer_strips(&s.doc, &m).unwrap();
        for cam in [0u32, 1, 2, 3, 7, 8, 130, 255, 300, 511, 512, 777, 4095] {
            for (l, st) in m.scroll.layers.iter().zip(&strips) {
                let want = scroll::layer_picture(&s.doc, &m, l, cam).unwrap();
                assert_eq!(layer_bytes(st, l, cam), want, "layer {} at {cam}", l.name);
            }
            let img = parallax_image(&s.doc, &m, cam).unwrap();
            assert_eq!((img.width, img.height), (256, 192));
            let mut layer_lines = [false; 192];
            for l in &m.scroll.layers {
                let bytes = scroll::layer_picture(&s.doc, &m, l, cam).unwrap();
                let (ink, paper) = attr_colours(m.layer_attr(l));
                let (ink, paper) = (zx_rgba(ink), zx_rgba(paper));
                for (k, row) in bytes.iter().enumerate() {
                    let y = l.top as usize + k;
                    layer_lines[y] = true;
                    for (j, b) in row.iter().enumerate() {
                        for bit in 0..8 {
                            let want = if b & (0x80 >> bit) != 0 { ink } else { paper };
                            assert_eq!(img.get((l.col as usize + j) * 8 + bit, y), want, "{} line {k} byte {j} bit {bit} at {cam}", l.name);
                        }
                    }
                }
            }
            for (y, on) in layer_lines.iter().enumerate() {
                if !on {
                    assert_eq!(img.get(100, y), NOT_LAYER, "line {y}: no layer");
                }
            }
        }
        // The ground moves with the camera in 8-px steps; the hills at a
        // quarter of its speed.
        assert_ne!(parallax_image(&s.doc, &m, 0).unwrap(), parallax_image(&s.doc, &m, 8).unwrap());
        assert_eq!(layer_pos(&m.scroll.layers[0], 16, 13), 2);
        assert_eq!(layer_pos(&m.scroll.layers[2], 64, 13), 8);

        // Play: 2 px a frame, round the 512-px world.
        let mut sc = ScrollUi::default();
        sc.fix(&m);
        assert_eq!(sc.max_cam(&m), 511);
        sc.cam = 508;
        sc.playing = true;
        sc.advance(&m, 1);
        assert_eq!(sc.cam, 510);
        sc.advance(&m, 1);
        assert_eq!(sc.cam, 0, "wraps");
        sc.advance(&m, 3);
        assert_eq!((sc.cam, sc.playing), (6, true));
        // Not wrapping: it stops a screen short of the end.
        let mut open = m.clone();
        open.scroll.wrap = false;
        assert_eq!(sc.max_cam(&open), 256);
        sc.cam = 250;
        sc.advance(&open, 10);
        assert_eq!((sc.cam, sc.playing), (256, false));

        // Through the editor's Parallax view: Play moves the camera.
        let mut s = s;
        let mut r = Rooms::default();
        r.view = View::Parallax;
        let mut cv = CanvasState::default();
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let mut t = 0.0;
        let mut central = |ui: &mut egui::Ui| {
            assert!(r.central(ui, &mut s, &mut cv));
        };
        frame(&ctx, t, Vec::new(), &mut central);
        t += 0.02;
        let texts = frame(&ctx, t, Vec::new(), &mut central);
        let all = joined(&texts);
        for want in ["Parallax", "camera x 0 of 512 px (wraps)", "hills at 0", "ground at 0 (8-px steps)", "hills · x 0 · 1/4 of its speed · pattern", "ground · x 0 · with the camera · map", "not a layer"] {
            assert!(all.contains(want), "{want} not drawn:\n{all}");
        }
        assert!(!all.contains("Play from here") && !all.contains("Reach"), "no physics for a scroll map:\n{all}");
        let at = find(&texts, "▶ Play", 1);
        click(&ctx, &mut t, at, &mut central);
        for _ in 0..10 {
            t += 0.02;
            frame(&ctx, t, Vec::new(), &mut central);
        }
        t += 0.02;
        let all = joined(&frame(&ctx, t, Vec::new(), &mut central));
        drop(central);
        assert!(r.scroll.playing && r.scroll.cam >= 16 && r.scroll.cam <= 30, "about 2 px each 1/50 s: {}", r.scroll.cam);
        assert!(all.contains("Pause") && all.contains(&format!("camera x {}", r.scroll.cam)), "{all}");
    }

    /// The cost bar shows scl_draw's contract for the layers, its share of
    /// both frames and the fps; the generic bar has the same figure; and a
    /// scroll map has no jump arcs, reachability or Play from here.
    #[test]
    fn the_cost_bar_and_no_physics() {
        let mut s = session(true);
        let m = map(&s);
        let d = scroll::draw_cost(&m, KitCosts::builtin()).expect("scl_draw has a cost line");
        let (lo, hi) = (fmt_thousands(d.lo as u64), fmt_thousands(d.hi as u64));
        assert!(d.hi < FRAME_48K, "{d:?}");
        let mut r = Rooms::default();
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let all = joined(&frame(&ctx, 0.0, Vec::new(), &mut |ui: &mut egui::Ui| assert!(r.cost_bar(ui, &s))));
        for want in [
            "orbit:".to_string(),
            "main RAM".into(),
            "rings 7.0 KB".into(),
            format!("scl_draw {lo}–{hi} T an update"),
            format!("{} of a 48K frame (69,888 T)", fmt_pct(100.0 * d.hi as f32 / 69_888.0)),
            "of a 128K frame (70,908 T)".into(),
            "✔ fits one frame: 50 fps on both machines".into(),
        ] {
            assert!(all.contains(&want), "{want} not in:\n{all}");
        }
        assert!(!all.contains("room change") && !all.contains("not exportable"), "{all}");
        // The verdicts: words and marks.
        assert_eq!(fps_verdict(37_000), (Status::Ok, "fits one frame: 50 fps on both machines".to_string()));
        assert_eq!(fps_verdict(70_000), (Status::Warn, "128K fits one frame: 50 fps; 48K two frames: 25 fps".to_string()));
        assert_eq!(fps_verdict(120_000), (Status::Warn, "two frames: 25 fps on both machines".to_string()));
        assert_eq!(fps_verdict(150_000).0, Status::Error);
        assert!(fps_verdict(150_000).1.contains("16.7 fps"));
        // The generic bar (the map not read by the editor) has the figure.
        let c = zx_assets::cost::item_cost(&s.doc, s.selected_item().unwrap(), s.target, &s.style, KitCosts::builtin());
        assert_eq!(c.draw.as_ref().map(|x| (x.routine.as_str(), x.lo, x.hi)), Some(("scl_draw", d.lo, d.hi)));
        let mut bar = CostBar::default();
        let env = Env { project: None, snapshot: None, live_reads: &|_| false };
        let all = joined(&frame(&ctx, 0.02, Vec::new(), &mut |ui: &mut egui::Ui| bar.ui(ui, &s, &env)));
        assert!(all.contains(&format!("draw {lo}–{hi} T")), "{all}");

        // No physics: no reachability, arcs or Play from here.
        let e = rooms::check_reach(&s.doc, &m).unwrap_err();
        assert!(e.contains("no platform physics"), "{e}");
        r.ask_reach(&s, &m);
        r.settle();
        assert!(r.reached(&s, &m).is_none(), "not asked for a scroll map");
        assert!(!r.arcs_at(&mut s, &m, 40, 100) && r.arcs_from.is_none());
        assert!(!r.play(&mut s, &m));
        assert!(s.status.as_ref().is_some_and(|(_, t)| t.contains("no platform physics")), "{:?}", s.status);
        assert!(!m.kind.physics() && MapKind::Flick.physics());

        // The room and world views: the note, the rooms in a row.
        let mut cv = CanvasState::default();
        let mut central = |ui: &mut egui::Ui| {
            assert!(r.central(ui, &mut s, &mut cv));
        };
        frame(&ctx, 0.04, Vec::new(), &mut central);
        let all = joined(&frame(&ctx, 0.06, Vec::new(), &mut central));
        drop(central);
        assert!(all.contains("scroll map: a world 512 px wide") && all.contains("Parallax"), "{all}");
        assert!(!all.contains("Play from here") && !all.contains("Arcs"), "{all}");
        r.view = View::World;
        let mut central = |ui: &mut egui::Ui| {
            assert!(r.central(ui, &mut s, &mut cv));
        };
        frame(&ctx, 0.08, Vec::new(), &mut central);
        let all = joined(&frame(&ctx, 0.10, Vec::new(), &mut central));
        drop(central);
        assert!(all.contains("One world, left to right: 8 rooms of 4×3 meta-tiles, 512 px; it wraps: the last room joins the first (a)"), "{all}");
        assert!(!all.contains("Links:"), "{all}");
        let missing: String = ctx.fonts_mut(|f| "⏶⏷✖▶⏴×·–✔⚠".chars().filter(|&c| !f.has_glyph(&egui::FontId::proportional(13.5), c)).collect());
        assert!(missing.is_empty(), "not in the fonts: {missing}");
    }
}
