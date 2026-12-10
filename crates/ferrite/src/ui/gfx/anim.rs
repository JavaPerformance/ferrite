//! U5.3: the animation studio, a page of the graphics studio (the
//! "🎬 Motion" toggle in its toolbar; `--open-window motion` or
//! `motion:PATH`). It works on the open asset file through the same
//! session, undo history and save as every editor. Views:
//!
//! * **⏱ Keyframes** (U5.3a): named sequences (K3 step lists) with
//!   keyframe tracks (x, y, path progress, speed, colour, visible) on the
//!   shared timeline: pick, drag, double-click to add keys; each key's
//!   ease (hold, linear, in, out, in-out, cubic Bezier with handles) and a
//!   picture of its curve; templates for idle, walk, jump, attack, die;
//!   the playfield shows the sprite where the tracks put it, its hotspot
//!   and hit box, and its trail.
//! * **〰 Paths** (U5.3c): motion paths drawn on the playfield (drag the
//!   nodes and handles), the speed along them, the K3 path table the
//!   curve compiles to (checked on the engine's arithmetic: its steps,
//!   bytes and error drawn beside the curve), the formation's wave, the
//!   C and assembler.
//! * **🎞 Frames** (U5.3b): one frame large with the onion skin (the
//!   frames before tinted red, after tinted green), a light table frame
//!   under it, drawing on it, and a playback scrubber.
//! * **👤 Rig** (U5.3d): cut-out rigs ([`super::rig`]).
//!
//! Below every view: the sequence's cost (bytes as exported, T-states an
//! update from the Kit's figures, at the game's rate), from
//! `zx_assets::anim::sequence_export` and `sequence_cost`.

use std::time::Instant;

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use zx_assets::anim::{self as za, State};
use zx_assets::model::{AnimItem, Ease, ImageItem, Item, Kind};
use zx_assets::path::{self, End, Node, PathItem};
use zx_assets::{Op, Px};

use super::timeline::{self, KeyEvent, KeyRow, Span};
use super::{Env, Session};
use crate::ui::theme::{self, Status};

/// The views of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Keys,
    Paths,
    Frames,
    Rig,
}

impl View {
    pub const ALL: [View; 4] = [View::Keys, View::Paths, View::Frames, View::Rig];

    pub fn title(self) -> &'static str {
        match self {
            View::Keys => "⏱ Keyframes",
            View::Paths => "〰 Paths",
            View::Frames => "🎞 Frames",
            View::Rig => "👤 Rig",
        }
    }
}

/// Real updates a second for an animation's `fps` (17 means 16.7: a
/// game updating every third frame).
pub fn rate(fps: u8) -> f64 {
    match fps {
        17 => 50.0 / 3.0,
        f => f.max(1) as f64,
    }
}

/// The preview's ticks after `secs` seconds at the game's rate.
pub fn ticks_after(fps: u8, secs: f64) -> u32 {
    (secs * rate(fps) + 1e-9).floor() as u32
}

/// What a press on the playfield grabbed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    Node(usize),
    In(usize),
    Out(usize),
}

pub struct Studio {
    pub open: bool,
    pub view: View,
    pub seq: Option<String>,
    pub path: Option<String>,
    pub playing: bool,
    t0: Instant,
    t_frames: u32,
    /// A fixed clock for tests and screenshots (seconds since play).
    pub clock: Option<f64>,
    /// The selected key: (track name, tick).
    pub key: Option<(String, u32)>,
    tl_zoom: f32,
    grip: Option<Grip>,
    new_kind: String,
    new_name: String,
    /// Onion skin: frames before and after, tinted; the light table frame.
    pub onion: (u8, u8),
    pub light: Option<String>,
    export_cache: Option<(u64, String, path::Export)>,
    pub rig: super::rig::RigView,
    /// The engine check of the project's own build (a worker), and its
    /// last answer.
    engine: Option<std::sync::mpsc::Receiver<Result<EngineCheck, String>>>,
    pub engine_result: Option<Result<EngineCheck, String>>,
    project: Option<std::path::PathBuf>,
}

impl Default for Studio {
    fn default() -> Studio {
        Studio {
            open: false,
            view: View::Keys,
            seq: None,
            path: None,
            playing: false,
            t0: Instant::now(),
            t_frames: 0,
            clock: None,
            key: None,
            tl_zoom: 0.0,
            grip: None,
            new_kind: "y".into(),
            new_name: "bob".into(),
            onion: (1, 1),
            light: None,
            export_cache: None,
            rig: Default::default(),
            engine: None,
            engine_result: None,
            project: None,
        }
    }
}

/// The path items of a document.
pub fn paths(s: &Session) -> Vec<PathItem> {
    s.doc.items.iter().filter_map(|it| if let Item::Stub(st) = it { (st.kind == Kind::Path).then(|| PathItem::from_stub(st).ok()).flatten() } else { None }).collect()
}

fn put_path(s: &mut Session, label: &str, p: &PathItem, stroke: bool) {
    let op = Op::Put { item: Item::Stub(p.to_stub()), at: None };
    if stroke {
        s.stroke(label, op);
    } else {
        s.apply(label, op);
    }
}

fn put_anim(s: &mut Session, label: &str, a: AnimItem) -> bool {
    s.apply(label, Op::Put { item: Item::Anim(a), at: None })
}

/// The Spectrum's colour (0-15, 8-15 bright).
fn zx(c: u8) -> Color32 {
    let p = zx_gfx::palette::PALETTE[(c & 15) as usize];
    Color32::from_rgb(p[0], p[1], p[2])
}

/// The playfield: a region of the Spectrum's 256 x 192 screen (all of
/// it for paths) fitted in `rect`.
#[derive(Clone, Copy)]
struct Field {
    rect: Rect,
    scale: f32,
    x0: f64,
    y0: f64,
    w: f64,
    h: f64,
}

impl Field {
    fn fit(avail: Rect) -> Field {
        Field::region(avail, 0.0, 0.0, 256.0, 192.0)
    }
    /// A `w` x `h` region from (x0, y0), whole pixels a screen pixel.
    fn region(avail: Rect, x0: f64, y0: f64, w: f64, h: f64) -> Field {
        let scale = ((avail.width() - 16.0) / w as f32).min((avail.height() - 16.0) / h as f32).max(0.5);
        let scale = if scale >= 2.0 { scale.floor() } else { scale };
        let size = vec2(w as f32 * scale, h as f32 * scale);
        Field { rect: Rect::from_center_size(avail.center(), size), scale, x0, y0, w, h }
    }
    fn to(&self, x: f64, y: f64) -> Pos2 {
        pos2(self.rect.left() + (x - self.x0) as f32 * self.scale, self.rect.top() + (y - self.y0) as f32 * self.scale)
    }
    fn from(&self, p: Pos2) -> (f64, f64) {
        (((p.x - self.rect.left()) / self.scale) as f64 + self.x0, ((p.y - self.rect.top()) / self.scale) as f64 + self.y0)
    }
    fn draw_bg(&self, p: &egui::Painter) {
        p.rect_filled(self.rect.expand(16.0), 0.0, Color32::from_rgb(22, 22, 30));
        p.rect_filled(self.rect, 0.0, Color32::from_rgb(8, 8, 16));
        let grid = Color32::from_rgba_unmultiplied(80, 90, 120, 40);
        let mut x = (self.x0 / 8.0).ceil() * 8.0;
        while x < self.x0 + self.w {
            let a = self.to(x, self.y0).x;
            p.line_segment([pos2(a, self.rect.top()), pos2(a, self.rect.bottom())], Stroke::new(1.0, grid));
            x += 8.0;
        }
        let mut y = (self.y0 / 8.0).ceil() * 8.0;
        while y < self.y0 + self.h {
            let b = self.to(self.x0, y).y;
            p.line_segment([pos2(self.rect.left(), b), pos2(self.rect.right(), b)], Stroke::new(1.0, grid));
            y += 8.0;
        }
        p.rect_stroke(self.rect, 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
    }
}

/// Draw an image with its hotspot at (x, y) in screen pixels: ink in
/// `ink`, paper in black (transparent pixels left out).
fn draw_image(p: &egui::Painter, f: &Field, img: &ImageItem, x: f64, y: f64, ink: Color32, alpha: u8) {
    let s = img.flattened();
    let (hx, hy) = (img.geom.hot_x as f64, img.geom.hot_y as f64);
    let fade = |c: Color32| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha);
    for py in 0..s.height {
        for px in 0..s.width {
            if !s.opaque(px, py) {
                continue;
            }
            let c = if s.pixel(px, py) { ink } else { Color32::BLACK };
            let a = f.to(x - hx + px as f64, y - hy + py as f64);
            p.rect_filled(Rect::from_min_size(a, vec2(f.scale, f.scale)), 0.0, fade(c));
        }
    }
}

/// The hotspot cross and the hit box (K3 collision) of a frame at (x, y).
fn draw_geometry(p: &egui::Painter, f: &Field, img: &ImageItem, x: f64, y: f64) {
    let g = img.geom;
    let a = f.to(x + g.box_x as f64, y + g.box_y as f64);
    let r = Rect::from_min_size(a, vec2(g.box_w as f32 * f.scale, g.box_h as f32 * f.scale));
    p.rect_stroke(r, 0.0, Stroke::new(1.5, theme::BLUISH_GREEN), StrokeKind::Inside);
    let c = f.to(x + 0.5, y + 0.5);
    let k = 4.0 * f.scale.max(1.0);
    p.line_segment([c - vec2(k, 0.0), c + vec2(k, 0.0)], Stroke::new(1.5, theme::YELLOW));
    p.line_segment([c - vec2(0.0, k), c + vec2(0.0, k)], Stroke::new(1.5, theme::YELLOW));
}

/// Where a sequence without a path stands on the playfield.
pub const ORIGIN: (f64, f64) = (128.0, 128.0);

impl Studio {
    /// The playhead (ticks), at the game's rate while playing.
    pub fn now(&self, fps: u8) -> u32 {
        if !self.playing {
            return self.t_frames;
        }
        let secs = self.clock.unwrap_or_else(|| self.t0.elapsed().as_secs_f64());
        self.t_frames + ticks_after(fps, secs)
    }

    pub fn go_to(&mut self, t: u32) {
        self.t_frames = t;
        self.t0 = Instant::now();
    }

    fn toggle_play(&mut self, fps: u8) {
        self.t_frames = self.now(fps);
        self.t0 = Instant::now();
        self.playing = !self.playing;
    }

    /// Pick a sensible sequence and path when none is (or the chosen one
    /// went away).
    pub fn fix(&mut self, s: &Session) {
        if self.seq.as_deref().is_none_or(|n| s.doc.anim(n).is_none()) {
            self.seq = s.doc.anims().next().map(|a| a.name.clone());
        }
        let ps = paths(s);
        if self.path.as_deref().is_none_or(|n| !ps.iter().any(|p| p.name == n)) {
            self.path = ps.first().map(|p| p.name.clone());
        }
    }

    fn sequence(&self, s: &Session) -> Option<AnimItem> {
        self.seq.as_deref().and_then(|n| s.doc.anim(n)).cloned()
    }

    fn the_path(&self, s: &Session) -> Option<PathItem> {
        self.path.as_deref().and_then(|n| paths(s).into_iter().find(|p| p.name == n))
    }

    /// The selected path's export (cached on the document's version).
    pub fn export(&mut self, s: &Session) -> Option<path::Export> {
        let p = self.the_path(s)?;
        if let Some((v, n, e)) = &self.export_cache
            && *v == s.version
            && *n == p.name
        {
            return Some(e.clone());
        }
        let e = path::export(&p);
        self.export_cache = Some((s.version, p.name.clone(), e.clone()));
        Some(e)
    }

    /// Engine measurements belong to the game against which they ran.
    pub fn set_project(&mut self, dir: Option<&std::path::Path>) {
        if self.project.as_deref() != dir {
            self.project = dir.map(std::path::Path::to_path_buf);
            self.engine = None;
            self.engine_result = None;
        }
    }

    /// The page (under the graphics studio's toolbar).
    pub fn ui(&mut self, ui: &mut egui::Ui, s: &mut Session, env: &Env<'_>) {
        self.set_project(env.project);
        if let Some(rx) = &self.engine
            && let Ok(r) = rx.try_recv()
        {
            self.engine_result = Some(r);
            self.engine = None;
        }
        if self.engine.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        self.fix(s);
        ui.horizontal(|ui| {
            for v in View::ALL {
                ui.selectable_value(&mut self.view, v, v.title());
            }
            ui.separator();
            ui.label(RichText::new("Animation studio").strong());
            ui.label(RichText::new(s.rel()).color(theme::TEXT_WEAK));
        });
        ui.separator();
        if s.doc.items.is_empty() {
            ui.label(theme::status_text(Status::Warn, "No asset file open: open a .zxa or .anim from the file menu, then come back here."));
            return;
        }
        let seq = self.sequence(s);
        if self.playing {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(20));
        }
        egui::Panel::bottom("u53-cost").show(ui, |ui| self.cost_line(ui, s, seq.as_ref()));
        egui::Panel::bottom("u53-timeline").resizable(true).default_size(170.0).size_range(110.0..=420.0).show(ui, |ui| match self.view {
            View::Paths => self.path_timeline(ui, s),
            View::Rig => self.rig.timeline(ui, s),
            _ => self.seq_timeline(ui, s),
        });
        egui::Panel::right("u53-props").resizable(true).default_size(330.0).size_range(260.0..=460.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("u53-props-scroll").auto_shrink([false, false]).show(ui, |ui| match self.view {
                View::Keys => self.keys_props(ui, s),
                View::Paths => self.path_props(ui, s),
                View::Frames => self.frames_props(ui, s),
                View::Rig => self.rig.properties(ui, s),
            });
        });
        egui::CentralPanel::no_frame().show(ui, |ui| match self.view {
            View::Keys => self.keys_field(ui, s),
            View::Paths => self.path_field(ui, s),
            View::Frames => self.frames_canvas(ui, s),
            View::Rig => self.rig.central(ui, s),
        });
    }

    // ------------------------------------------------------------ costs

    fn cost_line(&mut self, ui: &mut egui::Ui, s: &Session, seq: Option<&AnimItem>) {
        let Some(a) = seq else {
            ui.label(RichText::new("No sequence").color(theme::TEXT_WEAK));
            return;
        };
        let e = za::sequence_export(&s.doc, a, "gfx_");
        let flight = za::followed_path(&s.doc, a).map_or(1, |p| (p.formation.n as u32).min(3));
        let c = za::sequence_cost(&s.doc, a, &s.style, s.target, flight);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&a.name).strong());
            ui.label(format!("{} as exported", zx_assets::cost::fmt_bytes(e.total()))).on_hover_text(format!(
                "frames {} · steps {} · path {} · wave {} · tracks {} (what the assembler lays out)",
                e.frame_bytes, e.step_bytes, e.path_bytes, e.wave_bytes, e.track_bytes
            ));
            ui.separator();
            let pct = c.pct();
            let st = if pct > 50.0 { Status::Warn } else { Status::Ok };
            let who = if c.actors > 1 { format!(" for {} in flight", c.actors) } else { String::new() };
            ui.label(theme::status_text(st, format!("{} T an update{who} = {} of the {} frame", zx_assets::cost::fmt_thousands(c.total as u64), zx_assets::cost::fmt_pct(pct), s.target.name())))
                .on_hover_text(c.sources.join("\n"));
            ui.separator();
            ui.label(format!("{} updates/s · {}", fmt_rate(a.fps), timeline::duration_text(za::length(&s.doc, a), a.fps)));
            if let Some(f) = &e.fit {
                ui.separator();
                ui.label(format!("motion: {} steps, drawn within {:.2} px", f.steps.len(), f.max_err));
            }
        });
    }

    // ---------------------------------------------------- the timeline

    fn transport(&mut self, ui: &mut egui::Ui, fps: u8, len: u32) {
        if ui.button(if self.playing { "⏸" } else { "▶" }).on_hover_text("Play at the game's rate / pause").clicked() {
            self.toggle_play(fps);
        }
        if ui.button("⏮").on_hover_text("To the start").clicked() {
            self.go_to(0);
        }
        if ui.button("+1").on_hover_text("One update on").clicked() {
            let t = (self.now(fps) + 1) % len.max(1);
            self.playing = false;
            self.go_to(t);
        }
        let mut t = self.now(fps) % len.max(1);
        if ui.add(egui::Slider::new(&mut t, 0..=len.saturating_sub(1).max(1)).show_value(true).text("tick")).on_hover_text("The playback scrubber").changed() {
            self.playing = false;
            self.go_to(t);
        }
    }

    fn seq_timeline(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(a) = self.sequence(s) else {
            ui.label(RichText::new("No sequence: + Sequence in Properties makes one").color(theme::TEXT_WEAK));
            return;
        };
        let len = za::length(&s.doc, &a);
        ui.horizontal(|ui| {
            self.transport(ui, a.fps, len);
            ui.separator();
            let mut fps = a.fps;
            egui::ComboBox::from_id_salt("u53-fps").selected_text(format!("{} fps", fmt_rate(fps))).width(80.0).show_ui(ui, |ui| {
                for f in [50u8, 25, 17] {
                    ui.selectable_value(&mut fps, f, format!("{} fps", fmt_rate(f)));
                }
            })
            .response
            .on_hover_text("The game's update rate for this sequence (a tick an update)");
            if fps != a.fps {
                put_anim(s, &format!("{} fps for {}", fmt_rate(fps), a.name), AnimItem { fps, ..a.clone() });
            }
            if ui.button("◆ Key").on_hover_text("A key on the selected track at the playhead, with the value there").clicked() {
                self.key_here(s, &a);
            }
            let has_key = self.key.is_some();
            if ui.add_enabled(has_key, egui::Button::new("✖ Key")).on_hover_text("Remove the selected key").on_disabled_hover_text("Pick a key first").clicked()
                && let Some((tr, t)) = self.key.clone()
            {
                let mut b = a.clone();
                if za::remove_key(&mut b, &tr, t) {
                    put_anim(s, &format!("Remove key {t} of {tr}"), b);
                }
                self.key = None;
            }
        });
        let Some(a) = self.sequence(s) else { return };
        let t = self.now(a.fps) % len.max(1);
        let spans: Vec<Span> = a.spans().into_iter().map(|(_, n, start, l)| Span { selected: s.selected.as_deref() == Some(n.as_str()), label: n, start, len: l }).collect();
        let rows: Vec<KeyRow> = a
            .tracks
            .iter()
            .map(|tr| KeyRow { name: format!("{} {}", tr.kind, tr.name), keys: tr.keys.iter().map(|k| (k.t, self.key.as_ref().is_some_and(|(n, kt)| *n == tr.name && *kt == k.t))).collect() })
            .collect();
        let tl = timeline::Timeline { id: "u53-tl", spans: &spans, rows: &rows, playhead: t, duration: len, loop_range: a.loop_range(), fps: a.fps };
        let mut kev = Vec::new();
        for e in timeline::timeline_keys(ui, &tl, &mut self.tl_zoom, Some(&mut kev)) {
            match e {
                timeline::Event::Select(i) => {
                    s.select(&spans[i].label);
                    self.playing = false;
                    self.go_to(spans[i].start);
                }
                timeline::Event::Scrub(t) => {
                    self.playing = false;
                    self.go_to(t);
                }
            }
        }
        for e in kev {
            match e {
                KeyEvent::Pick(r, k) => {
                    let tr = &a.tracks[r];
                    self.key = Some((tr.name.clone(), tr.keys[k].t));
                    self.playing = false;
                    self.go_to(tr.keys[k].t);
                }
                KeyEvent::Move(r, k, to) => {
                    let tr = &a.tracks[r];
                    let mut b = a.clone();
                    if za::move_key(&mut b, &tr.name, tr.keys[k].t, to) {
                        put_anim(s, &format!("Move key of {} to {to}", tr.name), b);
                        self.key = Some((tr.name.clone(), to));
                    }
                }
                KeyEvent::Add(r, at) => {
                    let tr = &a.tracks[r];
                    let mut b = a.clone();
                    let v = za::value_at(tr, at as f64).map_or("0".to_string(), path::fmt_num);
                    za::set_key(&mut b, &tr.name, &tr.kind, at, &v, Ease::Linear);
                    put_anim(s, &format!("Key {at} on {}", tr.name), b);
                    self.key = Some((tr.name.clone(), at));
                }
            }
        }
    }

    /// A key at the playhead on the selected key's track (else the first).
    fn key_here(&mut self, s: &mut Session, a: &AnimItem) {
        let Some(tr) = self.key.as_ref().and_then(|(n, _)| a.tracks.iter().find(|t| t.name == *n)).or(a.tracks.first()).cloned() else {
            s.note(Status::Warn, "Add a track first (Properties, + Track)");
            return;
        };
        let t = self.now(a.fps) % za::length(&s.doc, a).max(1);
        let v = za::value_at(&tr, t as f64).map_or("0".to_string(), path::fmt_num);
        let mut b = a.clone();
        za::set_key(&mut b, &tr.name, &tr.kind, t, &v, Ease::Linear);
        put_anim(s, &format!("Key {t} on {}", tr.name), b);
        self.key = Some((tr.name, t));
    }

    fn path_timeline(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(e) = self.export(s) else {
            ui.label(RichText::new("No path: + Path in Properties draws one").color(theme::TEXT_WEAK));
            return;
        };
        let p = self.the_path(s).unwrap();
        let f = p.formation;
        let len = (e.fit.frames as u32 + f.spacing as u32 * f.n.saturating_sub(1) as u32).max(1);
        ui.horizontal(|ui| self.transport(ui, 50, len));
        let t = self.now(50) % len;
        let spans: Vec<Span> = (0..f.n as u32)
            .map(|i| Span { label: format!("{}{}", if f.mirror && i % 2 == 1 { "m" } else { "#" }, i + 1), start: i * f.spacing as u32, len: e.fit.frames as u32, selected: false })
            .take(1)
            .collect();
        let rows = vec![
            KeyRow { name: "steps".into(), keys: step_ticks(&e.fit).into_iter().map(|t| (t, false)).collect() },
            KeyRow { name: "spawns".into(), keys: (0..f.n as u32).map(|i| (i * f.spacing as u32, false)).collect() },
        ];
        let tl = timeline::Timeline { id: "u53-path-tl", spans: &spans, rows: &rows, playhead: t, duration: len, loop_range: None, fps: 50 };
        for ev in timeline::timeline(ui, &tl, &mut self.tl_zoom) {
            if let timeline::Event::Scrub(t) = ev {
                self.playing = false;
                self.go_to(t);
            }
        }
    }

    // -------------------------------------------------- keyframes view

    fn keys_props(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        ui.label(RichText::new("Sequences").strong());
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for a in s.doc.anims() {
                if ui.selectable_label(self.seq.as_deref() == Some(a.name.as_str()), &a.name).clicked() {
                    pick = Some(a.name.clone());
                }
            }
            ui.menu_button("+ Sequence", |ui| {
                for k in za::SEQUENCES {
                    if ui.button(k).on_hover_text(format!("A new {k} sequence on the selected sequence's frames")).clicked() {
                        let frames: Vec<String> = match self.sequence(s) {
                            Some(a) if !za::frames_of(&a).is_empty() => {
                                let mut f = za::frames_of(&a);
                                for i in s.doc.images() {
                                    if !f.contains(&i.name) && f.first().is_some_and(|x| x.split('_').next() == i.name.split('_').next()) {
                                        f.push(i.name.clone());
                                    }
                                }
                                f
                            }
                            _ => s.doc.images().filter(|i| i.mirror_of.is_none()).map(|i| i.name.clone()).collect(),
                        };
                        let base = frames.first().and_then(|f| f.split('_').next()).unwrap_or("seq").to_string();
                        let name = s.doc.unique_name(&format!("{base}_{k}"));
                        let mut a = za::template(k, &name, &frames);
                        a.fps = self.sequence(s).map_or(25, |x| x.fps);
                        if put_anim(s, &format!("New sequence {name}"), a) {
                            pick = Some(name);
                        }
                        ui.close();
                    }
                }
            });
        });
        if let Some(n) = pick {
            self.seq = Some(n);
            self.key = None;
            self.go_to(0);
        }
        let Some(a) = self.sequence(s) else {
            ui.label("No sequence yet: + Sequence makes one.");
            return;
        };
        ui.label(format!("{} · {} updates a second · {}", a.name, fmt_rate(a.fps), timeline::duration_text(za::length(&s.doc, &a), a.fps)));
        ui.separator();
        ui.label(RichText::new("Tracks").strong());
        egui::Grid::new("u53-tracks").num_columns(3).striped(true).show(ui, |ui| {
            for tr in &a.tracks {
                ui.label(&tr.kind);
                ui.label(&tr.name);
                ui.label(format!("{} keys", tr.keys.len()));
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("u53-new-kind").selected_text(&self.new_kind).width(70.0).show_ui(ui, |ui| {
                for k in za::TRACK_KINDS {
                    ui.selectable_value(&mut self.new_kind, k.to_string(), k);
                }
            });
            let named_path = self.new_kind == "path" || self.new_kind == "speed";
            if named_path {
                let ps: Vec<String> = paths(s).into_iter().map(|p| p.name).collect();
                if !ps.contains(&self.new_name) {
                    self.new_name = ps.first().cloned().unwrap_or_default();
                }
                egui::ComboBox::from_id_salt("u53-new-path").selected_text(&self.new_name).width(90.0).show_ui(ui, |ui| {
                    for n in &ps {
                        ui.selectable_value(&mut self.new_name, n.clone(), n);
                    }
                });
            } else {
                ui.add(egui::TextEdit::singleline(&mut self.new_name).desired_width(80.0)).on_hover_text("The track's name");
            }
            let ok = !self.new_name.is_empty() && !a.tracks.iter().any(|t| t.name == self.new_name && t.kind == self.new_kind);
            if ui.add_enabled(ok, egui::Button::new("+ Track")).on_hover_text("A track with a key at the playhead").on_disabled_hover_text("Give it a new name (path and speed tracks name a path)").clicked() {
                let mut b = a.clone();
                let t = self.now(a.fps) % za::length(&s.doc, &a).max(1);
                let v = if self.new_kind == "visible" { "1" } else if self.new_kind == "colour" { "7" } else { "0" };
                za::set_key(&mut b, &self.new_name, &self.new_kind, t, v, Ease::Linear);
                put_anim(s, &format!("Track {} {}", self.new_kind, self.new_name), b);
                self.key = Some((self.new_name.clone(), t));
            }
        });
        ui.separator();
        self.key_editor(ui, s, &a);
        ui.separator();
        let st = za::evaluate(&s.doc, &a, self.now(a.fps) % za::length(&s.doc, &a).max(1));
        ui.label(RichText::new("At the playhead").strong());
        ui.label(state_text(&st));
    }

    fn key_editor(&mut self, ui: &mut egui::Ui, s: &mut Session, a: &AnimItem) {
        let Some((name, t)) = self.key.clone() else {
            ui.label(RichText::new("Pick a key (a diamond on the timeline); double-click a track's row to add one.").color(theme::TEXT_WEAK));
            return;
        };
        let Some(tr) = a.tracks.iter().find(|tr| tr.name == name) else {
            self.key = None;
            return;
        };
        let Some(k) = tr.keys.iter().find(|k| k.t == t).cloned() else {
            self.key = None;
            return;
        };
        ui.label(RichText::new(format!("Key at {t} on {} {}", tr.kind, tr.name)).strong());
        let mut b = a.clone();
        let mut label = None;
        let mut v: f64 = k.value.parse().unwrap_or(0.0);
        ui.horizontal(|ui| {
            ui.label("value");
            let (lo, hi, speed) = match tr.kind.as_str() {
                "path" => (0.0, 100.0, 0.5),
                "colour" => (0.0, 15.0, 0.1),
                "visible" => (0.0, 1.0, 0.05),
                "speed" => (0.0, 8.0, 0.05),
                _ => (-256.0, 256.0, 0.25),
            };
            let r = ui.add(egui::DragValue::new(&mut v).range(lo..=hi).speed(speed)).on_hover_text("Its value (path: percent along; speed: pixels an update; colour: 0-15)");
            if r.changed() {
                let vt = if tr.kind == "colour" || tr.kind == "visible" { v.round() } else { (v * 100.0).round() / 100.0 };
                za::set_key(&mut b, &name, &tr.kind, t, &path::fmt_num(vt), k.ease);
                label = Some(format!("Value of key {t} on {name}"));
            }
        });
        let mut e = k.ease;
        egui::ComboBox::from_id_salt("u53-ease").selected_text(e.title()).width(220.0).show_ui(ui, |ui| {
            for x in Ease::ALL {
                ui.selectable_value(&mut e, x, x.title());
            }
            ui.selectable_value(&mut e, Ease::Cubic(42, 0, 58, 100), Ease::Cubic(0, 0, 0, 0).title());
        })
        .response
        .on_hover_text("How the value goes to the next key");
        if matches!(e, Ease::Cubic(..)) && matches!(k.ease, Ease::Cubic(..)) {
            if let Ease::Cubic(x1, y1, x2, y2) = k.ease {
                let mut h = [x1, y1, x2, y2];
                ui.horizontal(|ui| {
                    for (i, l) in ["x1", "y1", "x2", "y2"].iter().enumerate() {
                        let (lo, hi) = if i % 2 == 0 { (0i16, 100i16) } else { (-100, 200) };
                        ui.label(*l);
                        ui.add(egui::DragValue::new(&mut h[i]).range(lo..=hi));
                    }
                });
                e = Ease::Cubic(h[0], h[1], h[2], h[3]);
            }
        }
        if e != k.ease {
            za::set_key(&mut b, &name, &tr.kind, t, &k.value, e);
            label = Some(format!("Ease of key {t} on {name}"));
        }
        ease_picture(ui, e);
        if let Some(l) = label {
            s.stroke(&l, Op::Put { item: Item::Anim(b), at: None });
        }
    }

    fn keys_field(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let avail = ui.available_rect_before_wrap();
        let (rect, _resp) = ui.allocate_exact_size(avail.size(), Sense::hover());
        let Some(a) = self.sequence(s) else { return };
        let follows = za::followed_path(&s.doc, &a);
        // A path: the whole screen; else 128 x 96 round the origin.
        let f = if follows.is_some() { Field::fit(rect) } else { Field::region(rect, ORIGIN.0 - 64.0, ORIGIN.1 - 64.0, 128.0, 96.0) };
        let p = ui.painter_at(rect);
        f.draw_bg(&p);
        let off = if follows.is_some() { (0.0, 0.0) } else { ORIGIN };
        if let Some(pth) = &follows {
            draw_curve(&p, &f, pth, theme::TEXT_WEAK);
        } else {
            let o = f.to(ORIGIN.0, ORIGIN.1);
            p.line_segment([o - vec2(12.0, 0.0), o + vec2(12.0, 0.0)], Stroke::new(1.0, theme::GREY));
            p.line_segment([o - vec2(0.0, 12.0), o + vec2(0.0, 12.0)], Stroke::new(1.0, theme::GREY));
        }
        let baked = za::bake(&s.doc, &a);
        for st in &baked {
            p.circle_filled(f.to(st.x + off.0 + 0.5, st.y + off.1 + 0.5), (f.scale * 0.6).max(1.5), Color32::from_rgba_unmultiplied(110, 175, 255, 120));
        }
        let t = self.now(a.fps) % baked.len().max(1) as u32;
        if let Some(st) = baked.get(t as usize) {
            let ink = zx(st.colour.unwrap_or(s.style.ink_or_default()));
            if let Some(img) = st.image.as_deref().and_then(|n| s.doc.image(n)) {
                draw_image(&p, &f, img, st.x + off.0, st.y + off.1, ink, 255);
                draw_geometry(&p, &f, img, st.x + off.0, st.y + off.1);
            }
            p.text(rect.left_top() + vec2(8.0, 8.0), Align2::LEFT_TOP, format!("tick {t}: {}", state_text(st)), FontId::proportional(13.0), theme::TEXT_BODY);
        }
        let label = format!("Playfield: {} at tick {t}", a.name);
        _resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
    }

    // ------------------------------------------------------- paths view

    fn path_props(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        ui.label(RichText::new("Motion paths").strong());
        let mut pick = None;
        let ps = paths(s);
        ui.horizontal_wrapped(|ui| {
            for p in &ps {
                if ui.selectable_label(self.path.as_deref() == Some(p.name.as_str()), &p.name).clicked() {
                    pick = Some(p.name.clone());
                }
            }
            if ui.button("+ Path").on_hover_text("A new path: an S across the playfield (drag its nodes and handles)").clicked() {
                let name = s.doc.unique_name("path");
                let p = PathItem::new(
                    &name,
                    vec![
                        Node { x: 16.0, y: 40.0, hin: (0.0, 0.0), hout: (60.0, 0.0) },
                        Node { x: 128.0, y: 96.0, hin: (-40.0, -30.0), hout: (40.0, 30.0) },
                        Node { x: 240.0, y: 150.0, hin: (-60.0, 0.0), hout: (0.0, 0.0) },
                    ],
                );
                put_path(s, &format!("New path {name}"), &p, false);
                pick = Some(name);
            }
        });
        if let Some(n) = pick {
            self.path = Some(n);
            self.go_to(0);
        }
        let Some(mut p) = self.the_path(s) else {
            ui.label("No path yet: + Path draws one.");
            return;
        };
        let before = p.clone();
        let mut label: Option<String> = None;
        ui.separator();
        ui.label(RichText::new("Nodes").strong()).on_hover_text("Drag them (and their handles, the circles) on the playfield");
        let mut remove = None;
        egui::Grid::new("u53-nodes").num_columns(4).striped(true).show(ui, |ui| {
            ui.label("");
            ui.label("x, y");
            ui.label("out handle");
            ui.label("");
            ui.end_row();
            let n = p.nodes.len();
            for (i, nd) in p.nodes.iter_mut().enumerate() {
                ui.label(i.to_string());
                ui.horizontal(|ui| {
                    if ui.add(egui::DragValue::new(&mut nd.x).speed(0.5)).changed() | ui.add(egui::DragValue::new(&mut nd.y).speed(0.5)).changed() {
                        label = Some(format!("Move node {i}"));
                    }
                });
                ui.horizontal(|ui| {
                    if ui.add(egui::DragValue::new(&mut nd.hout.0).speed(0.5)).changed() | ui.add(egui::DragValue::new(&mut nd.hout.1).speed(0.5)).changed() {
                        label = Some(format!("Handle of node {i}"));
                    }
                });
                if ui.add_enabled(n > 2, egui::Button::new("✖").small()).on_hover_text("Remove the node").on_disabled_hover_text("A path needs two nodes").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            p.nodes.remove(i);
            label = Some(format!("Remove node {i}"));
        }
        ui.horizontal(|ui| {
            if ui.button("+ Node").on_hover_text("A node after the last, the way the path was going").clicked() {
                let l = *p.nodes.last().unwrap();
                let d = if p.nodes.len() > 1 { (l.x - p.nodes[p.nodes.len() - 2].x, l.y - p.nodes[p.nodes.len() - 2].y) } else { (32.0, 0.0) };
                p.nodes.push(Node { x: (l.x + d.0 * 0.5).round(), y: (l.y + d.1 * 0.5).round(), hin: (-d.0 * 0.2, -d.1 * 0.2), hout: (0.0, 0.0) });
                label = Some("Add a node".into());
            }
            if ui.button("✨ Smooth").on_hover_text("Even out the handles (Catmull-Rom tangents): what the AI's smooth_path does").clicked() {
                p = path::smooth(&p, 1.0);
                label = Some("Smooth the path".into());
            }
        });
        ui.separator();
        ui.label(RichText::new("Speed (pixels an update)").strong());
        let mut rm = None;
        for (i, (pc, sp)) in p.speed.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label("at");
                if ui.add(egui::DragValue::new(pc).range(0.0..=100.0).suffix(" %").speed(0.5)).changed() | ui.add(egui::DragValue::new(sp).range(0.1..=7.9).speed(0.02)).changed() {
                    label = Some("Speed along the path".into());
                }
                if ui.small_button("✖").clicked() {
                    rm = Some(i);
                }
            });
        }
        if let Some(i) = rm.filter(|_| p.speed.len() > 1) {
            p.speed.remove(i);
            label = Some("Remove a speed".into());
        }
        if ui.button("+ Speed").on_hover_text("A speed at the end of the path (it changes linearly between)").clicked() {
            let last = p.speed.last().copied().unwrap_or((0.0, 2.0));
            p.speed.push(((last.0 + 50.0).min(100.0), last.1));
            label = Some("Add a speed".into());
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("tolerance");
            if ui.add(egui::Slider::new(&mut p.tolerance, 0.05..=0.45).step_by(0.05)).on_hover_text("How far (each axis, before rounding to a pixel) the engine may stray from the curve: smaller means more steps").changed() {
                label = Some("Tolerance".into());
            }
        });
        ui.horizontal(|ui| {
            ui.label("then");
            let mut home = matches!(p.end, End::Home(_));
            if ui.radio_value(&mut home, false, "stop").changed() | ui.radio_value(&mut home, true, "fly home").on_hover_text("PATH_HOME: on to the actor's home (its game sets it when the actor spawns)").changed() {
                p.end = if home { End::Home(56) } else { End::Stop };
                label = Some("The path's end".into());
            }
            if let End::Home(mut sp) = p.end
                && ui.add(egui::DragValue::new(&mut sp).range(16..=127)).on_hover_text("Home speed (1/16 pixel an update on each axis)").changed()
            {
                p.end = End::Home(sp);
                label = Some("Home speed".into());
            }
        });
        ui.separator();
        ui.label(RichText::new("Formation (the wave)").strong());
        let f = &mut p.formation;
        egui::Grid::new("u53-formation").num_columns(2).show(ui, |ui| {
            let mut n = f.n;
            ui.label("actors");
            if ui.add(egui::DragValue::new(&mut n).range(1..=32)).changed() {
                f.n = n;
                label = Some("Formation size".into());
            }
            ui.end_row();
            ui.label("spacing");
            if ui.add(egui::DragValue::new(&mut f.spacing).range(1..=254).suffix(" updates")).on_hover_text("Each actor's offset along the path: it starts this many updates after the one before").changed() {
                label = Some("Formation spacing".into());
            }
            ui.end_row();
            ui.label("start offset");
            ui.horizontal(|ui| {
                if ui.add(egui::DragValue::new(&mut f.dx).range(-64..=64)).changed() | ui.add(egui::DragValue::new(&mut f.dy).range(-64..=64)).changed() {
                    label = Some("Formation offset".into());
                }
            });
            ui.end_row();
            ui.label("");
            if ui.checkbox(&mut f.mirror, "every other one mirrored").on_hover_text("Its own table, fitted to the mirrored curve (about x = 128)").changed() {
                label = Some("Formation mirror".into());
            }
            ui.end_row();
            ui.label("actor type");
            if ui.add(egui::DragValue::new(&mut f.ty).range(1..=255)).on_hover_text("The wave step's type: the game's handler sees it").changed() {
                label = Some("Actor type".into());
            }
            ui.end_row();
        });
        if let Some(l) = label
            && p != before
        {
            put_path(s, &l, &p, true);
        }
        ui.separator();
        let Some(e) = self.export(s) else { return };
        ui.label(RichText::new("Actor path tables").strong());
        let st = if e.fit.max_err <= 1.0 && e.fit.too_fast == 0 { Status::Ok } else { Status::Warn };
        ui.label(theme::status_text(st, format!("{} steps ({} bytes) for {} updates; the drawn pixel within {:.2} px of the curve (mean {:.2})", e.fit.steps.len(), e.fit.bytes(), e.fit.frames, e.fit.max_err, e.fit.mean_err)));
        if let Some(m) = &e.mirror {
            ui.label(format!("mirror: {} steps ({} bytes), within {:.2} px", m.steps.len(), m.bytes(), m.max_err));
        }
        if e.fit.too_fast > 0 {
            ui.label(theme::status_text(Status::Warn, format!("{} updates faster than the engine's 7.9 pixels an update: slow the path there", e.fit.too_fast)));
        }
        ui.label(format!("wave: {} actors, {} bytes · in all {}", e.wave.len(), e.wave_bytes, zx_assets::cost::fmt_bytes(e.path_bytes + e.wave_bytes)));
        ui.horizontal(|ui| {
            if ui.button("📋 Copy C").on_hover_text("kit_path_step and kit_wave_step arrays, for the game's C").clicked() {
                ui.ctx().copy_text(e.c.clone());
                s.note(Status::Ok, "C tables copied");
            }
            if ui.button("📋 Copy asm").on_hover_text("db / dw tables, for an assembly game").clicked() {
                ui.ctx().copy_text(e.asm.clone());
                s.note(Status::Ok, "Assembler tables copied");
            }
        });
        ui.horizontal(|ui| {
            let busy = self.engine.is_some();
            let can = self.project.is_some() && !busy;
            if ui
                .add_enabled(can, egui::Button::new(if busy { "Checking…" } else { "🔨 Check in the engine" }))
                .on_hover_text("Build the project's game, run it 120 s headless from its tape, and measure every actor flying these tables against the curve (the game must use them: its wave or act_path)")
                .on_disabled_hover_text(if busy { "Running" } else { "Open a game project first" })
                .clicked()
                && let Some(dir) = self.project.clone()
            {
                let (tx, rx) = std::sync::mpsc::channel();
                let (pth, ex) = (p.clone(), e.clone());
                std::thread::spawn(move || {
                    let r = super::clash::build_game(&dir).and_then(|g| {
                        let max = g.symbols.iter().find(|(n, _)| n == "ACT_MAX").map_or(6, |(_, v)| *v as usize);
                        engine_check(&g.tap_name, &g.tap, g.model, &g.symbols, &pth, &ex, 6000, max)
                    });
                    let _ = tx.send(r);
                });
                self.engine = Some(rx);
            }
        });
        match &self.engine_result {
            Some(Ok(c)) => {
                let st = if c.max_err <= 1.0 { Status::Ok } else { Status::Warn };
                ui.label(theme::status_text(st, format!("In the engine: {} flights, {} actor-updates; the drawn pixel within {:.2} px of the curve (mean {:.2}); {:.2} path updates a frame", c.flights, c.measured, c.max_err, c.mean_err, c.updates_per_frame)));
            }
            Some(Err(err)) => {
                ui.label(theme::status_text(Status::Warn, format!("Engine check: {err}")));
            }
            None => {}
        }
        egui::CollapsingHeader::new("C (what the game compiles)").id_salt("u53-c").show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("u53-c-scroll").max_height(220.0).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&e.c).monospace().size(11.0)).selectable(true));
            });
        });
        egui::CollapsingHeader::new("Assembler").id_salt("u53-asm").show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("u53-asm-scroll").max_height(220.0).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&e.asm).monospace().size(11.0)).selectable(true));
            });
        });
    }

    fn path_field(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let avail = ui.available_rect_before_wrap();
        let (rect, resp) = ui.allocate_exact_size(avail.size(), Sense::click_and_drag());
        let f = Field::fit(rect);
        let p = ui.painter_at(rect);
        f.draw_bg(&p);
        let Some(pth) = self.the_path(s) else { return };
        let Some(e) = self.export(s) else { return };
        draw_curve(&p, &f, &pth, theme::SKY);
        // The engine's replay of the table: a dot an update.
        for (fit, curve) in [(Some(&e.fit), pth.clone()), (e.mirror.as_ref(), pth.mirrored())] {
            let Some(fit) = fit else { continue };
            if !std::ptr::eq(fit, &e.fit) {
                draw_curve(&p, &f, &curve, Color32::from_rgba_unmultiplied(86, 180, 233, 90));
            }
            for st in path::replay(fit.start.0, fit.start.1, &fit.steps, fit.frames) {
                let (x, y) = st.pixel();
                p.rect_filled(Rect::from_min_size(f.to(x as f64, y as f64), vec2(f.scale, f.scale)), 0.0, Color32::from_rgba_unmultiplied(240, 228, 66, 150));
            }
        }
        // The nodes and handles.
        for (i, n) in pth.nodes.iter().enumerate() {
            let c = f.to(n.x, n.y);
            for (h, show) in [(n.hin, i > 0), (n.hout, i + 1 < pth.nodes.len())] {
                if show && h != (0.0, 0.0) {
                    let hp = f.to(n.x + h.0, n.y + h.1);
                    p.line_segment([c, hp], Stroke::new(1.0, theme::PURPLE));
                    p.circle_stroke(hp, 4.5, Stroke::new(1.5, theme::PURPLE));
                }
            }
            let sel = matches!(self.grip, Some(Grip::Node(k)) if k == i);
            p.rect_filled(Rect::from_center_size(c, vec2(9.0, 9.0)), 1.0, if sel { theme::ORANGE } else { theme::TEXT_STRONG });
            p.text(c + vec2(7.0, -7.0), Align2::LEFT_BOTTOM, i.to_string(), FontId::proportional(12.0), theme::TEXT_BODY);
        }
        // The formation at the playhead: each actor on the engine's table.
        let fm = pth.formation;
        let len = (e.fit.frames as u32 + fm.spacing as u32 * fm.n.saturating_sub(1) as u32).max(1);
        let t = self.now(50) % len;
        let frame = self.formation_frame(s, &pth);
        for (i, w) in e.wave.iter().enumerate() {
            let start = i as u32 * fm.spacing as u32;
            if t < start {
                continue;
            }
            let fit = if w.path.ends_with("_m") { e.mirror.as_ref().unwrap_or(&e.fit) } else { &e.fit };
            let k = ((t - start) as usize).min(fit.frames);
            let r = path::replay(w.x, w.y, &fit.steps, k);
            let Some(st) = r.last() else { continue };
            let (x, y) = st.pixel();
            match frame.as_ref().and_then(|n| s.doc.image(n)) {
                Some(img) => {
                    let img = if w.path.ends_with("_m") { img.flipped_h() } else { img.clone() };
                    draw_image(&p, &f, &img, x as f64, y as f64, zx(13 + (i % 3) as u8), 255);
                }
                None => {
                    p.circle_filled(f.to(x as f64, y as f64), 4.0, theme::ORANGE);
                }
            }
        }
        // Legend.
        let legend = format!(
            "{}: curve (blue), the engine's replay of its {} steps (yellow, a pixel an update, within {:.2} px), {} actors {} updates apart · tick {t}",
            pth.name,
            e.fit.steps.len(),
            e.fit.max_err.max(e.mirror.as_ref().map_or(0.0, |m| m.max_err)),
            fm.n,
            fm.spacing
        );
        p.text(rect.left_top() + vec2(8.0, 8.0), Align2::LEFT_TOP, legend, FontId::proportional(13.0), theme::TEXT_BODY);
        // Dragging nodes and handles: one undo step a drag.
        if resp.drag_started()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            self.grip = grip_at(&f, &pth, pos);
        }
        if resp.dragged()
            && let (Some(g), Some(pos)) = (self.grip, resp.interact_pointer_pos())
        {
            let (x, y) = f.from(pos);
            let (x, y) = (x.round(), y.round());
            let mut q = pth.clone();
            let label = match g {
                Grip::Node(i) => {
                    q.nodes[i].x = x;
                    q.nodes[i].y = y;
                    format!("Move node {i}")
                }
                Grip::In(i) => {
                    q.nodes[i].hin = (x - q.nodes[i].x, y - q.nodes[i].y);
                    format!("Handle of node {i}")
                }
                Grip::Out(i) => {
                    q.nodes[i].hout = (x - q.nodes[i].x, y - q.nodes[i].y);
                    format!("Handle of node {i}")
                }
            };
            if q != pth {
                put_path(s, &label, &q, true);
            }
        }
        if resp.drag_stopped() {
            s.end_stroke();
        }
        let label = format!("Path {}: {} nodes", pth.name, pth.nodes.len());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
    }

    /// The frame the formation's actors show: the first frame of a
    /// sequence following this path, else of the first sequence.
    fn formation_frame(&self, s: &Session, p: &PathItem) -> Option<String> {
        let a = s.doc.anims().find(|a| a.tracks.iter().any(|t| (t.kind == "path" || t.kind == "speed") && t.name == p.name)).or_else(|| s.doc.anims().next())?;
        let t = self.now(a.fps);
        a.image_at(t % a.duration().max(1))
    }

    // ------------------------------------------------------ frames view

    fn frames_props(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        ui.label(RichText::new("Frame by frame").strong());
        let Some(a) = self.sequence(s) else {
            ui.label("No sequence.");
            return;
        };
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for b in s.doc.anims() {
                if ui.selectable_label(b.name == a.name, &b.name).clicked() {
                    pick = Some(b.name.clone());
                }
            }
        });
        if let Some(n) = pick {
            self.seq = Some(n);
            self.go_to(0);
        }
        ui.label("Draw on the frame at the playhead: left button ink, right button paper. The frames around it show through, lined up by their hotspots.");
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("onion skin: before");
            ui.add(egui::DragValue::new(&mut self.onion.0).range(0..=3)).on_hover_text("Frames before, tinted red, fainter further away");
            ui.label("after");
            ui.add(egui::DragValue::new(&mut self.onion.1).range(0..=3)).on_hover_text("Frames after, tinted green");
        });
        let frames: Vec<String> = s.doc.images().map(|i| i.name.clone()).collect();
        egui::ComboBox::from_id_salt("u53-light").selected_text(self.light.clone().unwrap_or_else(|| "(no light table)".into())).width(200.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut self.light, None, "(no light table)");
            for n in &frames {
                ui.selectable_value(&mut self.light, Some(n.clone()), n);
            }
        })
        .response
        .on_hover_text("The light table: any frame under the one you draw, faint blue (to trace a pose)");
        ui.separator();
        let crit = critique(&s.doc, &a);
        ui.label(RichText::new("Consistency").strong());
        if crit.is_empty() {
            ui.label(theme::status_text(Status::Ok, "No size jumps; hit boxes fit the pixels"));
        }
        for c in crit {
            ui.label(theme::status_text(Status::Warn, c));
        }
    }

    fn frames_canvas(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let avail = ui.available_rect_before_wrap();
        let (rect, resp) = ui.allocate_exact_size(avail.size(), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let Some(a) = self.sequence(s) else { return };
        let len = za::length(&s.doc, &a).max(1);
        let t = self.now(a.fps) % len;
        let spans = a.spans();
        let Some(k) = spans.iter().position(|(_, _, st, l)| t >= *st && t < st + l).or(if spans.is_empty() { None } else { Some(spans.len() - 1) }) else {
            p.text(rect.center(), Align2::CENTER_CENTER, "This sequence shows no frames", FontId::proportional(14.0), theme::TEXT_WEAK);
            return;
        };
        let name = spans[k].1.clone();
        let Some(img) = s.doc.image(&name).cloned() else { return };
        let (w, h) = (img.width().max(1), img.height().max(1));
        let scale = ((rect.width() - 40.0) / (w as f32 + 4.0)).min((rect.height() - 40.0) / (h as f32 + 4.0)).clamp(2.0, 32.0).floor();
        let origin = rect.center() - vec2(w as f32 * scale / 2.0, h as f32 * scale / 2.0);
        let (hx, hy) = (img.geom.hot_x as i32, img.geom.hot_y as i32);
        let px_rect = |x: i32, y: i32| Rect::from_min_size(origin + vec2(x as f32 * scale, y as f32 * scale), vec2(scale, scale));
        // The light table, then the onion skin, then the frame.
        let ghost = |name: &str, col: Color32| {
            let Some(g) = s.doc.image(name) else { return };
            let gs = g.flattened();
            let (gx, gy) = (hx - g.geom.hot_x as i32, hy - g.geom.hot_y as i32);
            for y in 0..gs.height {
                for x in 0..gs.width {
                    if gs.opaque(x, y) && gs.pixel(x, y) {
                        p.rect_filled(px_rect(gx + x as i32, gy + y as i32), 0.0, col);
                    }
                }
            }
        };
        let fl = img.flattened();
        // The frame's paper, faint (the frames round it show through it).
        for y in 0..h {
            for x in 0..w {
                let r = px_rect(x as i32, y as i32);
                if fl.opaque(x, y) && !fl.pixel(x, y) {
                    p.rect_filled(r.shrink(0.5), 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 110));
                } else if !fl.opaque(x, y) {
                    p.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(80, 80, 90, 50)), StrokeKind::Inside);
                }
            }
        }
        if let Some(l) = &self.light {
            ghost(l, Color32::from_rgba_unmultiplied(86, 140, 233, 90));
        }
        let n = spans.len();
        let wraps = a.loop_range().is_some();
        for d in (1..=self.onion.0 as i32).rev() {
            let j = k as i32 - d;
            if j >= 0 || wraps {
                let alpha = (170 / d) as u8;
                ghost(&spans[j.rem_euclid(n as i32) as usize].1, Color32::from_rgba_unmultiplied(230, 80, 60, alpha));
            }
        }
        for d in (1..=self.onion.1 as i32).rev() {
            let j = k as i32 + d;
            if j < n as i32 || wraps {
                let alpha = (170 / d) as u8;
                ghost(&spans[j.rem_euclid(n as i32) as usize].1, Color32::from_rgba_unmultiplied(60, 200, 120, alpha));
            }
        }
        for y in 0..h {
            for x in 0..w {
                if fl.opaque(x, y) && fl.pixel(x, y) {
                    p.rect_filled(px_rect(x as i32, y as i32).shrink(0.5), 0.0, Color32::from_rgba_unmultiplied(235, 235, 235, 230));
                }
            }
        }
        p.rect_stroke(Rect::from_min_size(origin, vec2(w as f32 * scale, h as f32 * scale)), 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
        // Hotspot and hit box.
        let g = img.geom;
        let hb = Rect::from_min_size(origin + vec2((hx + g.box_x as i32) as f32 * scale, (hy + g.box_y as i32) as f32 * scale), vec2(g.box_w as f32 * scale, g.box_h as f32 * scale));
        p.rect_stroke(hb, 0.0, Stroke::new(2.0, theme::BLUISH_GREEN), StrokeKind::Inside);
        let c = px_rect(hx, hy).center();
        p.line_segment([c - vec2(scale, 0.0), c + vec2(scale, 0.0)], Stroke::new(2.0, theme::YELLOW));
        p.line_segment([c - vec2(0.0, scale), c + vec2(0.0, scale)], Stroke::new(2.0, theme::YELLOW));
        p.text(rect.left_top() + vec2(8.0, 8.0), Align2::LEFT_TOP, format!("{} · frame {} of {} · tick {t} · onion {} before (red), {} after (green){}", name, k + 1, n, self.onion.0, self.onion.1, self.light.as_ref().map_or(String::new(), |l| format!(" · light table {l}"))), FontId::proportional(13.0), theme::TEXT_BODY);
        // Drawing: one undo step a stroke.
        if (resp.dragged() || resp.clicked() || resp.secondary_clicked())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let x = ((pos.x - origin.x) / scale).floor();
            let y = ((pos.y - origin.y) / scale).floor();
            if x >= 0.0 && y >= 0.0 && (x as usize) < w && (y as usize) < h {
                let ink = !ui.input(|i| i.pointer.secondary_down()) && !resp.secondary_clicked();
                let (x, y) = (x as usize, y as usize);
                if fl.pixel(x, y) != ink || !fl.opaque(x, y) {
                    s.stroke(&format!("Draw on {name}"), Op::Paint { item: name.clone(), plane: 0, pixels: vec![Px { x: x as u16, y: y as u16, ink, opaque: true }] });
                }
            }
        }
        if resp.drag_stopped() || resp.clicked() || resp.secondary_clicked() {
            s.end_stroke();
        }
        let label = format!("Frame {name}, onion skin");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
    }
}

/// Ticks where the table's steps start.
fn step_ticks(f: &path::Fit) -> Vec<u32> {
    let mut t = 0;
    let mut out = Vec::new();
    for s in &f.curve {
        out.push(t);
        t += s.n as u32;
    }
    out
}

fn grip_at(f: &Field, p: &PathItem, pos: Pos2) -> Option<Grip> {
    let near = |x: f64, y: f64| f.to(x, y).distance(pos) <= 8.0;
    for (i, n) in p.nodes.iter().enumerate() {
        if near(n.x, n.y) {
            return Some(Grip::Node(i));
        }
    }
    for (i, n) in p.nodes.iter().enumerate() {
        if i + 1 < p.nodes.len() && near(n.x + n.hout.0, n.y + n.hout.1) {
            return Some(Grip::Out(i));
        }
        if i > 0 && near(n.x + n.hin.0, n.y + n.hin.1) {
            return Some(Grip::In(i));
        }
    }
    None
}

fn draw_curve(p: &egui::Painter, f: &Field, pth: &PathItem, col: Color32) {
    let c = pth.flatten();
    let pts: Vec<Pos2> = c.pts.iter().map(|&(x, y)| f.to(x + 0.5, y + 0.5)).collect();
    p.add(egui::Shape::line(pts, Stroke::new(2.0, col)));
}

fn fmt_rate(fps: u8) -> String {
    if fps == 17 { "16.7".into() } else { fps.to_string() }
}

/// "x 12.5 y -3 · frame kid_1 · colour 6 · shown".
pub fn state_text(st: &State) -> String {
    let mut t = format!("x {} y {}", path::fmt_num((st.x * 100.0).round() / 100.0), path::fmt_num((st.y * 100.0).round() / 100.0));
    if let Some(pc) = st.progress {
        t += &format!(" · {}% along", path::fmt_num((pc * 10.0).round() / 10.0));
    }
    t += &format!(" · {}", st.image.as_deref().unwrap_or("(hidden)"));
    if let Some(c) = st.colour {
        t += &format!(" · ink {c}");
    }
    t
}

/// The curve of an ease, drawn (0 to 1 across, value up).
fn ease_picture(ui: &mut egui::Ui, e: Ease) {
    let (rect, resp) = ui.allocate_exact_size(vec2(160.0, 80.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, theme::BG_FIELD);
    let inner = rect.shrink2(vec2(8.0, 14.0));
    let pt = |u: f64, v: f64| pos2(inner.left() + u as f32 * inner.width(), inner.bottom() - v as f32 * inner.height());
    p.line_segment([pt(0.0, 0.0), pt(1.0, 1.0)], Stroke::new(1.0, theme::LINE));
    let pts: Vec<Pos2> = (0..=48).map(|i| i as f64 / 48.0).map(|u| pt(u, za::ease(e, u))).collect();
    p.add(egui::Shape::line(pts, Stroke::new(2.0, theme::ORANGE)));
    if let Ease::Cubic(x1, y1, x2, y2) = e {
        for (a, b) in [((0.0, 0.0), (x1, y1)), ((1.0, 1.0), (x2, y2))] {
            let h = pt(b.0 as f64 / 100.0, b.1 as f64 / 100.0);
            p.line_segment([pt(a.0, a.1), h], Stroke::new(1.0, theme::PURPLE));
            p.circle_stroke(h, 3.5, Stroke::new(1.5, theme::PURPLE));
        }
    }
    let label = format!("Ease curve: {}", e.title());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
}

/// The consistency critique of a sequence (silhouette and size jumps
/// between frames, hit boxes that do not match the pixels): what the
/// AI's `critique_animation` reports.
pub fn critique(doc: &zx_assets::Document, a: &AnimItem) -> Vec<String> {
    za::critique(doc, a).into_iter().map(|f| f.text).collect()
}

// ------------------------------------------------- the engine's replay

/// A built game run headless with a path's tables in it: every actor
/// flying the tables measured against the curve, frame by frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EngineCheck {
    pub frames: u64,
    /// Actor-updates measured (an actor on the curve, one frame).
    pub measured: usize,
    /// Different flights seen (spawns on the tables).
    pub flights: usize,
    /// The drawn pixel (`A_X`, `A_Y`) against the curve, Euclidean.
    pub max_err: f64,
    pub mean_err: f64,
    /// Path updates an actor made per frame while measured (1.0: the
    /// game's full rate).
    pub updates_per_frame: f64,
    /// Where the tables were found in memory.
    pub table_at: Vec<u16>,
}

/// Find `needle` in the machine's memory.
fn find(m: &zx::Machine, needle: &[u8]) -> Option<u16> {
    let mem: Vec<u8> = (0..=0xFFFFu32).map(|a| m.peek(a as u16)).collect();
    mem.windows(needle.len()).position(|w| w == needle).map(|a| a as u16)
}

/// Run `tap` (a game using the Kit's actors with `e`'s tables) for
/// `frames` frames from its tape, no keys (the attract mode), and measure
/// every actor flying the tables against the path's curve (and its
/// mirror's). The actor table comes from the build's `ACT_TAB` symbol;
/// the tables are found by their bytes.
pub fn engine_check(tap_name: &str, tap: &[u8], model: zx::Model, symbols: &[(String, u16)], p: &PathItem, e: &path::Export, frames: u64, act_max: usize) -> Result<EngineCheck, String> {
    let act_tab = symbols.iter().find(|(n, _)| n == "ACT_TAB").map(|(_, a)| *a).ok_or("the program has no Kit actors (no ACT_TAB symbol)")?;
    let mut m = zx::Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file(tap_name, tap)?;
    let mut tables: Vec<(u16, &path::Fit, Vec<(f64, f64)>)> = Vec::new();
    let curves = [(&e.fit, p.samples()), (e.mirror.as_ref().unwrap_or(&e.fit), p.mirrored().samples())];
    let mut out = EngineCheck { frames, ..Default::default() };
    let (mut sum, mut last_moves) = (0.0, vec![None::<usize>; act_max]);
    let (mut rate_moves, mut rate_frames) = (0usize, 0usize);
    for _ in 0..frames {
        while m.run_frame().breakpoint {}
        if tables.is_empty() {
            // Once an actor flies, the game's data is in memory: find the
            // tables there (by their bytes).
            let flying = (0..act_max).any(|i| m.peek(act_tab + 32 * i as u16) != 0 && m.peek(act_tab + 32 * i as u16 + 13) != 0);
            if !flying {
                continue;
            }
            let mut found = Vec::new();
            for (fit, samples) in curves.iter().take(if e.mirror.is_some() { 2 } else { 1 }) {
                let bytes: Vec<u8> = fit.steps.iter().flat_map(|s| s.bytes()).collect();
                if let Some(at) = find(&m, &bytes) {
                    found.push((at, *fit, samples.clone()));
                }
            }
            if found.len() < if e.mirror.is_some() { 2 } else { 1 } {
                continue;
            }
            tables = found;
            out.table_at = tables.iter().map(|t| t.0).collect();
        }
        for (i, last) in last_moves.iter_mut().enumerate() {
            let a = act_tab + 32 * i as u16;
            let word = |o: u16| m.peek(a + o) as u16 | (m.peek(a + o + 1) as u16) << 8;
            if m.peek(a) == 0 {
                *last = None;
                continue;
            }
            let (ptr, time) = (word(12), m.peek(a + 14));
            let Some((base, fit, samples)) = tables.iter().find(|(b, f, _)| ptr > *b && ptr <= b + 4 * f.steps.len() as u16) else {
                *last = None;
                continue;
            };
            let cur = ((ptr - base) / 4) as usize - 1;
            if cur >= fit.curve.len() {
                *last = None;
                continue;
            }
            let moves: usize = fit.curve[..cur].iter().map(|s| s.n as usize).sum::<usize>() + (fit.curve[cur].n - time) as usize;
            let (x, y) = (word(3) as i16 as f64, word(6) as i16 as f64);
            let Some(&(sx, sy)) = samples.get(moves) else { continue };
            let d = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
            out.max_err = out.max_err.max(d);
            sum += d;
            out.measured += 1;
            match *last {
                Some(l) if moves > l => {
                    rate_moves += moves - l;
                    rate_frames += 1;
                }
                // A new flight in the same slot (one shot down and the
                // next spawned in the same frame).
                Some(l) if moves < l => out.flights += 1,
                Some(_) => {}
                None => out.flights += 1,
            }
            *last = Some(moves);
        }
    }
    if tables.is_empty() {
        return Err("the path tables never appeared in the program's memory".into());
    }
    if out.measured == 0 {
        return Err("no actor flew the tables".into());
    }
    out.mean_err = sum / out.measured as f64;
    out.updates_per_frame = rate_moves as f64 / rate_frames.max(1) as f64;
    Ok(out)
}
