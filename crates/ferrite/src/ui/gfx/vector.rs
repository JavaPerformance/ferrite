//! U5.6: the vector studio, a plug-in of the graphics studio for `vector`
//! items. Two kinds:
//!
//! * **3D wireframe models** (the Kit's `models/*.toml`, opened as one
//!   item, written back as the same text: vector_model). The central view
//!   is the model as `w3_` draws it (zx_gfx::wire's frame under the
//!   overlay, in the same projection), turned by dragging, zoomed by the
//!   wheel, with its vertices, edges and faces to pick and edit: drag a
//!   vertex to move it in the view's plane; Shift adds to the selection;
//!   Delete removes; C connects two vertices; F makes a face of three or
//!   more (explicit faces); A adds a vertex. Faces carry their normals,
//!   culled faces and hidden edges are shown dashed. "Test in the engine"
//!   builds the model into a w3_ program, runs it on the emulated 48K and
//!   shows the Spectrum's frame beside the editor's, with the T-states
//!   per update and the bytes (vector_engine). The optimiser
//!   (vector_opt) runs the chosen steps and reports before and after,
//!   measured on the Spectrum too.
//! * **2D vector pictures** (vector_pic): drawing commands, a picture as
//!   the Kit draws it, tools for polylines, closed shapes, fills and
//!   text, a drawing-speed preview at the Spectrum's pace, the export to
//!   asm data for `vp_draw`, and the tracing hook (a prompt for any
//!   model, its reply checked before it is added; Ferrite calls none).

use egui::{Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use zx_assets::Op;
use zx_assets::model::{Item, Kind, StubItem};
use zx_gfx::wire::{self, Inst, Wire};

use super::canvas::{self, CanvasState};
use super::vector_engine::{self as engine, EngineRun};
use super::vector_model::{self as vm, Model, Orbit};
use super::vector_opt::{self as opt, Report, Steps};
use super::vector_pic::{self as pic, Cmd, Picture};
use super::{Plugin, Session};
use crate::ui::studio::{CachedTexture, hash_of};
use crate::ui::theme::{self, Status};

/// One Spectrum frame (48K).
const FRAME: u32 = 69_888;
/// The views a measurement turns through (and the editor's view).
const TURNS: usize = 16;
/// Ink of the Spectrum frames.
const INK: [u8; 4] = [0, 215, 215, 255];

/// What is selected in a model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sel {
    pub verts: Vec<usize>,
    /// An edge of the built object (index).
    pub edge: Option<usize>,
    pub face: Option<usize>,
}

impl Sel {
    fn clear(&mut self) {
        *self = Sel::default();
    }
}

enum Drag {
    Orbit,
    Vertex { v: usize, at: [f32; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PicTool {
    #[default]
    Line,
    Poly,
    Fill,
    Text,
    Select,
}

/// A measurement: the engine run for a version and view.
type Measured = (u64, Result<EngineRun, String>);
/// The optimiser's report for a version, with the engine runs before and
/// after.
type Optimised = (u64, Result<Report, String>, Option<(EngineRun, EngineRun)>);
/// vp_draw on the Spectrum for a version: (T-states, equal to the replay).
type Played = (u64, Result<(u32, bool), String>);

#[derive(Default)]
pub struct Vector {
    pub orbit: Orbit,
    /// The item the view was fitted to.
    fitted: Option<String>,
    pub sel: Sel,
    pub show_culled: bool,
    pub hide_labels: bool,
    pub hide_normals: bool,
    drag: Option<Drag>,
    tex: CachedTexture,
    tex_engine: CachedTexture,
    tex_pic: CachedTexture,
    pub engine: Option<Measured>,
    pub steps: Steps,
    /// The optimiser's last report (for a version), and the engine runs
    /// before and after.
    pub report: Option<Optimised>,
    pub import_path: String,
    // Pictures.
    pub tool: PicTool,
    pub pending: Vec<(u8, u8)>,
    pub text: String,
    pub selected_cmd: Option<usize>,
    /// The drawing-speed preview: the T-state shown (None: the whole
    /// picture), playing, speed.
    pub play_t: Option<u32>,
    pub playing: bool,
    pub speed: u32,
    pub trace_image: String,
    pub trace_reply: String,
    pub export_label: String,
    /// The picture drawn by the Kit's vp_draw on the emulated 48K: for a
    /// version, (T-states, equal to the replay) or why not.
    pub player: Option<Played>,
}

fn weak(t: impl Into<String>) -> RichText {
    RichText::new(t.into()).small().color(theme::TEXT_WEAK)
}

fn stub(s: &Session) -> Option<StubItem> {
    match s.doc.get(s.selected.as_deref()?)? {
        Item::Stub(st) if st.kind == Kind::Vector => Some(st.clone()),
        _ => None,
    }
}

fn is_picture(st: &StubItem) -> bool {
    st.args.split_whitespace().next() == Some(vm::PICTURE)
}

/// The selected model item (name, model).
pub fn current_model(s: &Session) -> Option<(String, Result<Model, String>)> {
    let st = stub(s)?;
    (!is_picture(&st)).then(|| (st.name.clone(), Model::from_lines(&st.lines)))
}

/// The selected picture item.
pub fn current_picture(s: &Session) -> Option<(String, Result<Picture, String>)> {
    let st = stub(s)?;
    is_picture(&st).then(|| (st.name.clone(), Picture::parse(&st.lines)))
}

fn put_model(s: &mut Session, name: &str, m: &Model, label: &str, stroke: bool) {
    let op = Op::Put { item: Item::Stub(m.to_stub(name)), at: None };
    if stroke {
        s.stroke(label, op);
    } else {
        s.apply(label, op);
    }
}

fn put_picture(s: &mut Session, name: &str, p: &Picture, label: &str) {
    let item = Item::Stub(StubItem { kind: Kind::Vector, name: name.into(), args: vm::PICTURE.into(), lines: p.to_lines() });
    s.apply(label, Op::Put { item, at: None });
}

/// "+ Vector picture" for a `.zxa` (the items list shows it).
pub fn new_picture_button(ui: &mut egui::Ui, s: &mut Session) {
    let zxa = s.path.as_ref().is_some_and(|p| p.extension().is_some_and(|e| e == "zxa"));
    if zxa && ui.button("+ Vector picture").on_hover_text("A 2D vector picture (drawing commands) in this file, for adventure pictures and title screens").clicked() {
        let n = (1..).map(|k| format!("picture{k}")).find(|n| s.doc.get(n).is_none()).unwrap();
        put_picture(s, &n, &pic::sample(), &format!("New vector picture {n}"));
        s.select(&n);
    }
}

/// A Spectrum screen's bitmap as a picture (ink on paper).
fn screen_image(buf: &[u8], ink: [u8; 4], paper: [u8; 4]) -> zx_gfx::Image {
    let mut img = zx_gfx::Image::new(256, 192);
    for y in 0..192u8 {
        for x in 0..=255u8 {
            img.set(x as usize, y as usize, if zx_gfx::raster::get(buf, x, y) { ink } else { paper });
        }
    }
    img
}

/// The Spectrum's colours (bright or not).
fn zx_rgb(c: u8, bright: bool) -> [u8; 4] {
    let v = if bright { 255 } else { 215 };
    [if c & 2 != 0 { v } else { 0 }, if c & 4 != 0 { v } else { 0 }, if c & 1 != 0 { v } else { 0 }, 255]
}

impl Vector {
    fn fit_once(&mut self, name: &str, m: &Model) {
        if self.fitted.as_deref() != Some(name) {
            if let Ok(b) = &m.built {
                self.orbit.dist = Orbit::fit(&b.obj);
            }
            self.fitted = Some(name.to_string());
            self.sel.clear();
            self.engine = None;
            self.report = None;
        }
    }

    fn key(&self, s: &Session) -> u64 {
        hash_of(&(s.version, self.orbit.yaw, self.orbit.pitch, self.orbit.roll, self.orbit.dist))
    }

    /// Test in the engine: run now (about a tenth of a second).
    pub fn test_in_engine(&mut self, s: &Session) {
        let Some((_, Ok(m))) = current_model(s) else { return };
        let r = match &m.built {
            Ok(b) => engine::run(&b.obj, &engine::views(&self.orbit, TURNS), &engine::kit_dir(s.project())),
            Err(e) => Err(e.clone()),
        };
        self.engine = Some((self.key(s), r));
    }

    /// Run the optimiser and measure before and after on the Spectrum.
    pub fn run_optimiser(&mut self, s: &Session) {
        let Some((_, Ok(m))) = current_model(s) else { return };
        let rep = opt::optimise(&m.src, &self.steps);
        let runs = match (&rep, &m.built) {
            (Ok(r), Ok(b)) => {
                let kit = engine::kit_dir(s.project());
                // A ground object is measured from above only (the views
                // the optimisation assumes).
                let v = if self.steps.from_above && self.steps.dedupe { engine::views_from_above(&self.orbit, TURNS) } else { engine::views(&self.orbit, TURNS) };
                engine::run(&b.obj, &v, &kit).ok().zip(engine::run(&r.obj, &v, &kit).ok())
            }
            _ => None,
        };
        self.report = Some((s.version, rep, runs));
    }

    // -----------------------------------------------------------------
    // Models: the view.

    fn model_view(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, name: &str, m: &Model) {
        let b = match &m.built {
            Ok(b) => b.clone(),
            Err(e) => {
                ui.label(theme::status_text(Status::Error, format!("{name}: {e}")));
                ui.label(weak("Fix the model in Properties or in its file; Undo takes the last change back."));
                return;
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("Vector editor: {name}")).strong());
            ui.label(weak(format!("{} vertices, {} faces{}, {} edges, {} bytes", b.obj.verts.len(), b.obj.faces.len(), if m.src.hull { " (hull)" } else { "" }, b.obj.edges.len(), b.obj.to_bytes().len())));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Yaw");
            ui.add(egui::DragValue::new(&mut self.orbit.yaw)).on_hover_text("256ths of a turn about the model's up axis (drag the view)");
            ui.label("pitch");
            ui.add(egui::DragValue::new(&mut self.orbit.pitch));
            ui.label("roll");
            ui.add(egui::DragValue::new(&mut self.orbit.roll));
            ui.label("distance");
            ui.add(egui::DragValue::new(&mut self.orbit.dist).range(200..=16000).speed(10)).on_hover_text("World units in front of the camera (the wheel zooms)");
            if ui.button("Fit").on_hover_text("The distance at which the model fills about a third of the view").clicked() {
                self.orbit.dist = Orbit::fit(&b.obj);
            }
            ui.checkbox(&mut self.show_culled, "Culled").on_hover_text("Show the culled faces' normals and the edges w3_ does not draw, dashed");
            if ui.button("▶ Test in the engine").on_hover_text("Build the model into a w3_ program, run it on the emulated 48K, show its frame and the T-states").clicked() {
                self.test_in_engine(s);
            }
        });
        let avail = ui.available_size() - vec2(0.0, 22.0);
        let has_engine = self.engine.is_some();
        let beside = has_engine && avail.x >= 2.0 * 256.0 + 24.0;
        let cols = if beside { 2.0 } else { 1.0 };
        let rows = if has_engine && !beside { 2.0 } else { 1.0 };
        let z = (((avail.x - 16.0 * cols) / cols) / 256.0).min(((avail.y - 30.0 * rows) / rows) / 192.0).clamp(0.75, 4.0);
        let size = vec2(256.0 * z, 192.0 * z);
        let mut status = String::new();
        let layout = if beside { egui::Layout::left_to_right(egui::Align::Min) } else { egui::Layout::top_down(egui::Align::Min) };
        ui.with_layout(layout, |ui| {
            ui.vertical(|ui| {
                ui.label(weak("The editor (w3_'s projection; the frame under it is zx_gfx::wire's)"));
                status = self.editor_view(ui, s, cv, name, m, &b, z, size);
            });
            if has_engine {
                ui.vertical(|ui| self.engine_view(ui, s, z, size));
            }
        });
        ui.label(weak(if status.is_empty() { "drag: turn · wheel: zoom · click: pick (Shift adds) · drag a picked vertex: move it · Delete · C connect · F face · A add vertex".to_string() } else { status }));
    }

    #[allow(clippy::too_many_arguments)]
    fn editor_view(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, name: &str, m: &Model, b: &vm::Built, z: f32, size: egui::Vec2) -> String {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let resp = ui.interact(rect, canvas::canvas_id(), Sense::click_and_drag());
        cv.rect = rect;
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
        }
        cv.focused = resp.has_focus() || (resp.hovered() && ui.memory(|mm| mm.focused().is_none()));
        let obj = &b.obj;
        let o = self.orbit;
        // The reference frame, dimmed under the overlay.
        let key = self.key(s);
        let tex = self.tex.get(ui.ctx(), "vector-model", key, || {
            let mut w = Wire::new(vm::VIEW);
            w.camera(&Inst::at([0, 0, 0]));
            let (buf, _) = wire::render(&mut w, &[(obj, o.inst())]);
            screen_image(&buf, [0, 120, 120, 255], [0, 0, 0, 255])
        });
        let p = ui.painter_at(rect);
        p.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        p.rect_stroke(rect.expand(1.0), 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
        let to = |q: (f32, f32)| pos2(rect.min.x + q.0 * z, rect.min.y + q.1 * z);
        let scr: Vec<Option<Pos2>> = obj.verts.iter().map(|v| o.screen(obj, v.map(|c| c as f32)).map(to)).collect();
        let vis = o.visible(obj);
        // Faces: the seen ones shaded, the selected one stronger.
        for (f, lp) in b.loops.iter().enumerate() {
            let pts: Option<Vec<Pos2>> = lp.iter().map(|&v| scr.get(v).copied().flatten()).collect();
            let Some(pts) = pts else { continue };
            let sel = self.sel.face == Some(f);
            if vis.get(f).copied().unwrap_or(false) || sel {
                let fill = if sel { Color32::from_rgba_unmultiplied(46, 98, 160, 110) } else { Color32::from_rgba_unmultiplied(46, 98, 160, 28) };
                p.add(egui::Shape::convex_polygon(pts, fill, Stroke::NONE));
            }
        }
        // Normals from each face's middle.
        if !self.hide_normals {
            let len = obj.radius as f32 * 0.3;
            for (f, lp) in b.loops.iter().enumerate() {
                let seen = vis.get(f).copied().unwrap_or(false);
                if !seen && !self.show_culled {
                    continue;
                }
                let c = lp.iter().fold([0.0f32; 3], |a, &v| [a[0] + obj.verts[v][0] as f32, a[1] + obj.verts[v][1] as f32, a[2] + obj.verts[v][2] as f32]).map(|x| x / lp.len() as f32);
                let n = obj.faces[f].n.map(|x| x as f32 / 127.0);
                let tip = [c[0] + n[0] * len, c[1] + n[1] * len, c[2] + n[2] * len];
                if let (Some(a), Some(t)) = (o.screen(obj, c), o.screen(obj, tip)) {
                    let col = if seen { theme::OK } else { theme::GREY };
                    if seen {
                        p.line_segment([to(a), to(t)], Stroke::new(1.0, col));
                    } else {
                        p.extend(egui::Shape::dashed_line(&[to(a), to(t)], Stroke::new(1.0, col), 3.0, 3.0));
                    }
                    p.circle_filled(to(t), 2.0, col);
                }
            }
        }
        // Edges: drawn ones solid, the hidden ones dashed (Culled).
        for (i, e) in obj.edges.iter().enumerate() {
            let (Some(a), Some(c)) = (scr[e[0] as usize], scr[e[1] as usize]) else { continue };
            let f = |x: u8| x != 0xFF && vis[x as usize];
            let drawn = obj.flags & zx_gfx::model::ALL_EDGES != 0 || e[2] == 0xFF || f(e[2]) || f(e[3]);
            let sel = self.sel.edge == Some(i);
            if sel {
                p.line_segment([a, c], Stroke::new(3.0, theme::ACCENT_TEXT));
            } else if drawn {
                let col = match vm::edge_kind(&m.src, *e) {
                    vm::EdgeKind::Face => Color32::from_rgb(0, 230, 230),
                    vm::EdgeKind::Line(_) => theme::ORANGE,
                    vm::EdgeKind::Mark(_) => theme::YELLOW,
                };
                p.line_segment([a, c], Stroke::new(1.25, col));
            } else if self.show_culled {
                p.extend(egui::Shape::dashed_line(&[a, c], Stroke::new(1.0, theme::GREY), 4.0, 4.0));
            }
        }
        // Vertices.
        for (v, q) in scr.iter().enumerate() {
            let Some(q) = q else { continue };
            let sel = self.sel.verts.contains(&v);
            let r = if sel { 4.0 } else { 2.5 };
            p.rect_filled(Rect::from_center_size(*q, vec2(r * 2.0, r * 2.0)), 1.0, if sel { theme::ACCENT_TEXT } else { theme::TEXT_STRONG });
            if !self.hide_labels && z >= 1.5 && (obj.verts.len() <= 16 || sel) {
                p.text(*q + vec2(5.0, -5.0), egui::Align2::LEFT_BOTTOM, format!("v{v}"), FontId::monospace(10.0), if sel { theme::ACCENT_TEXT } else { theme::TEXT_WEAK });
            }
        }
        // Picking.
        let pick = |at: Pos2| -> (Option<usize>, Option<usize>, Option<usize>) {
            let vtx = scr.iter().enumerate().filter_map(|(v, q)| q.map(|q| (v, q.distance(at)))).filter(|(_, d)| *d <= 7.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0);
            if vtx.is_some() {
                return (vtx, None, None);
            }
            let edge = obj
                .edges
                .iter()
                .enumerate()
                .filter_map(|(i, e)| {
                    let (a, c) = (scr[e[0] as usize]?, scr[e[1] as usize]?);
                    Some((i, vm::seg_dist((at.x, at.y), (a.x, a.y), (c.x, c.y))))
                })
                .filter(|(_, d)| *d <= 4.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|x| x.0);
            if edge.is_some() {
                return (None, edge, None);
            }
            // The nearest seen face under the point.
            let face = b
                .loops
                .iter()
                .enumerate()
                .filter(|(f, _)| vis.get(*f).copied().unwrap_or(false))
                .filter_map(|(f, lp)| {
                    let pts: Option<Vec<(f32, f32)>> = lp.iter().map(|&v| scr[v].map(|q| (q.x, q.y))).collect();
                    let pts = pts?;
                    let depth = lp.iter().map(|&v| o.camera(obj, obj.verts[v].map(|c| c as f32))[2]).sum::<f32>() / lp.len() as f32;
                    vm::inside((at.x, at.y), &pts).then_some((f, depth))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|x| x.0);
            (None, None, face)
        };
        let shift = ui.input(|i| i.modifiers.shift);
        if resp.drag_started()
            && let Some(at) = resp.interact_pointer_pos()
        {
            match pick(at).0 {
                Some(v) if self.sel.verts.contains(&v) || !shift => {
                    if !self.sel.verts.contains(&v) {
                        self.sel = Sel { verts: vec![v], ..Default::default() };
                    }
                    self.drag = Some(Drag::Vertex { v, at: obj.verts[v].map(|c| c as f32) });
                }
                _ => self.drag = Some(Drag::Orbit),
            }
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            match &mut self.drag {
                Some(Drag::Orbit) => {
                    self.orbit.yaw = self.orbit.yaw.wrapping_add((-d.x * 0.6).round() as i32 as u8);
                    self.orbit.pitch = self.orbit.pitch.wrapping_add((d.y * 0.6).round() as i32 as u8);
                }
                Some(Drag::Vertex { v, at }) => {
                    let dm = o.unproject_delta(obj, *at, d.x / z, d.y / z);
                    for k in 0..3 {
                        at[k] += dm[k];
                    }
                    let v = *v;
                    let sc = vm::source_scale(&m.src);
                    let whole = m.src.vertices.iter().flatten().all(|c| c.fract() == 0.0);
                    let to: [f64; 3] = at.map(|c| {
                        let c = c as f64 / sc;
                        if whole { c.round() } else { (c * 100.0).round() / 100.0 }
                    });
                    if to != m.src.vertices[v] {
                        let m2 = m.with_src(vm::move_vertex(&m.src, v, to));
                        if m2.built.is_ok() {
                            put_model(s, name, &m2, &format!("Move v{v}"), true);
                        }
                    }
                }
                None => {}
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
            s.end_stroke();
        }
        if resp.hovered() {
            let wheel = ui.input(|i| i.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum::<f32>());
            if wheel != 0.0 {
                let f = if wheel > 0.0 { 0.9 } else { 1.0 / 0.9 };
                self.orbit.dist = ((self.orbit.dist as f32) * f).clamp(200.0, 16000.0) as i16;
            }
        }
        if resp.clicked()
            && let Some(at) = resp.interact_pointer_pos()
        {
            let (v, e, f) = pick(at);
            match (v, e, f) {
                (Some(v), _, _) if shift => {
                    if let Some(i) = self.sel.verts.iter().position(|x| *x == v) {
                        self.sel.verts.remove(i);
                    } else {
                        self.sel.verts.push(v);
                    }
                    self.sel.edge = None;
                    self.sel.face = None;
                }
                (Some(v), _, _) => self.sel = Sel { verts: vec![v], ..Default::default() },
                (_, Some(e), _) => self.sel = Sel { edge: Some(e), ..Default::default() },
                (_, _, Some(f)) => self.sel = Sel { face: Some(f), ..Default::default() },
                _ => self.sel.clear(),
            }
        }
        // What is under the pointer.
        let Some(at) = resp.hover_pos() else { return String::new() };
        match pick(at) {
            (Some(v), _, _) => {
                let sv = m.src.vertices[v];
                format!("v{v}: ({}, {}, {}) in the file, ({}, {}, {}) model units", vm::num(sv[0]), vm::num(sv[1]), vm::num(sv[2]), obj.verts[v][0], obj.verts[v][1], obj.verts[v][2])
            }
            (_, Some(e), _) => {
                let ed = obj.edges[e];
                let face = |f: u8| if f == 0xFF { "-".to_string() } else { format!("f{f}{}", if vis[f as usize] { " (seen)" } else { " (culled)" }) };
                let kind = match vm::edge_kind(&m.src, ed) {
                    vm::EdgeKind::Face => "between faces",
                    vm::EdgeKind::Line(_) => "a line, always drawn",
                    vm::EdgeKind::Mark(_) => "a mark, drawn with its face",
                };
                format!("e{e}: v{}-v{}, {kind}: {} {}", ed[0], ed[1], face(ed[2]), face(ed[3]))
            }
            (_, _, Some(f)) => {
                let fc = obj.faces[f];
                format!("face {f}: normal ({}, {}, {}) / 127, d {}, {} vertices, seen", fc.n[0], fc.n[1], fc.n[2], fc.d, b.loops[f].len())
            }
            _ => String::new(),
        }
    }

    fn engine_view(&mut self, ui: &mut egui::Ui, s: &Session, z: f32, size: egui::Vec2) {
        let Some((key, r)) = &self.engine else { return };
        let stale = *key != self.key(s);
        match r {
            Ok(run) => {
                ui.label(weak(format!("The Spectrum 48K (emulated), w3_draw's frame{}", if stale { " (the model or view changed: Test again)" } else { "" })));
                let k = hash_of(&run.screen);
                let tex = self.tex_engine.get(ui.ctx(), "vector-engine", k, || screen_image(&run.screen, INK, [0, 0, 0, 255]));
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let p = ui.painter_at(rect.expand(2.0));
                p.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                p.rect_stroke(rect.expand(1.0), 0.0, Stroke::new(1.0, if stale { theme::WARN } else { theme::LINE }), StrokeKind::Outside);
                let _ = z;
                ui.label(if run.equal() {
                    theme::status_text(Status::Ok, "equals the reference renderer pixel for pixel")
                } else {
                    theme::status_text(Status::Error, "differs from the reference renderer (a w3_ bug: report it)")
                });
            }
            Err(e) => {
                ui.label(theme::status_text(Status::Error, format!("Test in the engine failed: {e}")));
            }
        }
    }

    // -----------------------------------------------------------------
    // Models: Properties.

    fn model_properties(&mut self, ui: &mut egui::Ui, s: &mut Session, name: &str, m: &Model) {
        ui.label(RichText::new(format!("3D model: {name}")).strong());
        let b = match &m.built {
            Ok(b) => b.clone(),
            Err(e) => {
                ui.label(theme::status_text(Status::Error, e));
                return;
            }
        };
        ui.label(weak(format!(
            "{} vertices, {} faces ({}), {} edges, {} bytes; shift {} (radius {} = {} world units)",
            b.obj.verts.len(),
            b.obj.faces.len(),
            if m.src.hull { "the vertices' hull" } else { "explicit" },
            b.obj.edges.len(),
            b.obj.to_bytes().len(),
            b.obj.shift,
            b.obj.radius,
            b.obj.world_radius()
        )));
        if b.report.convex {
            ui.label(theme::status_text(Status::Ok, "convex: w3_'s hidden lines are exact"));
        }
        for w in &b.report.warnings {
            ui.label(theme::status_text(Status::Warn, w));
        }
        // The selection.
        ui.separator();
        let src = m.src.clone();
        let edit = |s: &mut Session, label: &str, r: Result<zx_gfx::model::ModelSource, String>| -> bool {
            match r.and_then(|n| {
                let m2 = m.with_src(n);
                m2.built.as_ref().map(|_| ()).map_err(|e| e.clone())?;
                Ok(m2)
            }) {
                Ok(m2) => {
                    put_model(s, name, &m2, label, false);
                    true
                }
                Err(e) => {
                    s.note(Status::Error, format!("{label}: {e}"));
                    false
                }
            }
        };
        match (self.sel.verts.as_slice(), self.sel.edge, self.sel.face) {
            ([v], _, _) if *v < src.vertices.len() => {
                let v = *v;
                ui.label(RichText::new(format!("Vertex v{v}")).strong());
                let mut p = src.vertices[v];
                let mut changed = false;
                ui.horizontal(|ui| {
                    for (k, l) in ["x", "y", "z"].iter().enumerate() {
                        ui.label(*l);
                        changed |= ui.add(egui::DragValue::new(&mut p[k]).speed(0.5)).changed();
                    }
                });
                if changed {
                    let m2 = m.with_src(vm::move_vertex(&src, v, p));
                    if m2.built.is_ok() {
                        put_model(s, name, &m2, &format!("Move v{v}"), true);
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Delete vertex").on_hover_text("Delete: its faces lose it, its lines go").clicked() && edit(s, &format!("Delete v{v}"), Ok(vm::delete_vertex(&src, v))) {
                        self.sel.clear();
                    }
                    if ui.button("+ Vertex beside").on_hover_text("A: a new vertex 8 units along x").clicked() {
                        let (n, i) = vm::add_vertex(&src, [p[0] + 8.0, p[1], p[2]]);
                        if edit(s, &format!("Add v{i}"), Ok(n)) {
                            self.sel = Sel { verts: vec![i], ..Default::default() };
                        }
                    }
                });
            }
            (vs, _, _) if vs.len() >= 2 => {
                ui.label(RichText::new(format!("{} vertices: {}", vs.len(), vs.iter().map(|v| format!("v{v}")).collect::<Vec<_>>().join(", "))).strong());
                ui.horizontal(|ui| {
                    if vs.len() == 2 && ui.button("Connect").on_hover_text("C: a mark if both lie on one face (drawn with it), else a line (always drawn)").clicked() {
                        edit(s, &format!("Connect v{}-v{}", vs[0], vs[1]), vm::connect(&src, vs[0], vs[1]));
                    }
                    if vs.len() >= 3 && ui.add_enabled(!src.hull, egui::Button::new("Make face")).on_hover_text("F: a face of the vertices in the order picked").on_disabled_hover_text("The faces are the hull's: write them out first (below)").clicked() {
                        let vs = vs.to_vec();
                        edit(s, &format!("Face {}", vs.iter().map(|v| format!("v{v}")).collect::<Vec<_>>().join("-")), vm::add_face(&src, &vs));
                    }
                });
            }
            (_, Some(e), _) if e < b.obj.edges.len() => {
                let ed = b.obj.edges[e];
                ui.label(RichText::new(format!("Edge e{e}: v{}-v{}", ed[0], ed[1])).strong());
                if ui.button("Delete edge").on_hover_text("Delete: a line or mark goes; a face edge takes its faces (explicit faces only)").clicked() && edit(s, &format!("Delete e{e}"), vm::delete_edge(&src, ed[0] as usize, ed[1] as usize)) {
                    self.sel.clear();
                }
            }
            (_, _, Some(f)) if f < b.obj.faces.len() => {
                let fc = b.obj.faces[f];
                ui.label(RichText::new(format!("Face {f}: {}", b.loops[f].iter().map(|v| format!("v{v}")).collect::<Vec<_>>().join("-"))).strong());
                ui.label(weak(format!("normal ({}, {}, {}) / 127, d = {}", fc.n[0], fc.n[1], fc.n[2], fc.d)));
                if ui.add_enabled(!src.hull, egui::Button::new("Delete face")).on_disabled_hover_text("The faces are the hull's: write them out first").clicked() && edit(s, &format!("Delete face {f}"), vm::delete_face(&src, f)) {
                    self.sel.clear();
                }
            }
            _ => {
                ui.label(weak("Click a vertex, edge or face in the view; Shift adds vertices for Connect and Make face."));
                if ui.button("+ Vertex").on_hover_text("A new vertex at the middle").clicked() {
                    let (n, i) = vm::add_vertex(&src, [0.0, 0.0, 0.0]);
                    if edit(s, &format!("Add v{i}"), Ok(n)) {
                        self.sel = Sel { verts: vec![i], ..Default::default() };
                    }
                }
            }
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let mut shift = src.shift.unwrap_or(2);
            ui.label("Shift");
            if ui.add(egui::DragValue::new(&mut shift).range(0..=7)).on_hover_text("World units per model unit = 2^shift").changed() {
                let mut n = src.clone();
                n.shift = Some(shift);
                edit(s, "Shift", Ok(n));
            }
            let mut all = src.all_edges;
            if ui.checkbox(&mut all, "All edges").on_hover_text("No back-face culling: every edge is drawn").changed() {
                let mut n = src.clone();
                n.all_edges = all;
                edit(s, "All edges", Ok(n));
            }
            if src.hull && ui.button("Write out the faces").on_hover_text("hull = true becomes the hull's faces as loops, to edit faces one by one (the same object)").clicked() {
                edit(s, "Faces written out", vm::to_explicit(&src));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.hide_normals, "Hide normals");
            ui.checkbox(&mut self.hide_labels, "Hide vertex numbers").on_hover_text("Numbers show for models of up to 16 vertices, and for the picked ones");
        });
        // The engine.
        ui.separator();
        ui.label(RichText::new("Test in the engine").strong());
        if ui.button("▶ Run on the Spectrum").on_hover_text("w3_begin, w3_camera and w3_draw on the emulated 48K, the model turned through 16 views and the editor's").clicked() {
            self.test_in_engine(s);
        }
        if let Some((_, r)) = &self.engine {
            match r {
                Ok(run) => {
                    ui.label(format!("w3_draw: {} T on average, {} T at worst ({} views)", opt::fmt_n(run.avg_draw()), opt::fmt_n(run.worst_draw()), run.draw_t.len()));
                    ui.label(format!("an update (clear, camera, draw): {} T = {:.1} % of a 48K frame", opt::fmt_n(run.avg_update()), 100.0 * run.avg_update() as f32 / FRAME as f32));
                    ui.label(weak(format!("the object: {} bytes; this view: {} faces seen, {} edges, {} vertices, {} near cuts", run.bytes, run.stat[0], run.stat[1], run.stat[2], run.stat[3])));
                }
                Err(e) => {
                    ui.label(theme::status_text(Status::Error, e));
                }
            }
        }
        // The optimiser.
        ui.separator();
        ui.label(RichText::new("Optimiser (w3_)").strong());
        let st = &mut self.steps;
        ui.horizontal(|ui| {
            ui.checkbox(&mut st.merge, "Merge near vertices").on_hover_text("Vertices this close (model units, after rounding) become one");
            ui.add_enabled(st.merge, egui::DragValue::new(&mut st.tolerance).range(0.0..=8.0).speed(0.1));
        });
        ui.checkbox(&mut st.dedupe, "Drop duplicate and always-hidden edges");
        ui.add_enabled(st.dedupe, egui::Checkbox::new(&mut st.from_above, "Seen from above only")).on_hover_text("A ground object (turns about y only, the camera never below its base): the faces under it are never seen");
        ui.checkbox(&mut st.order, "Order edges for fewer pen moves");
        ui.checkbox(&mut st.precision, "Check fixed-point precision");
        ui.checkbox(&mut st.lod, "Make a lower level of detail");
        if ui.button("Optimise and measure").on_hover_text("Run the steps; before and after measured on the emulated Spectrum").clicked() {
            self.run_optimiser(s);
        }
        let mut apply: Option<zx_gfx::model::ModelSource> = None;
        let mut save_lod: Option<zx_gfx::model::ModelSource> = None;
        if let Some((ver, r, runs)) = &self.report {
            match r {
                Ok(rep) => {
                    if *ver != s.version {
                        ui.label(theme::status_text(Status::Warn, "The model changed since: optimise again"));
                    }
                    egui::Grid::new("vector-opt").striped(true).show(ui, |ui| {
                        ui.label("");
                        ui.label(RichText::new("before").strong());
                        ui.label(RichText::new("after").strong());
                        ui.end_row();
                        let (a, c) = (rep.before, rep.after);
                        for (l, x, y) in [("vertices", a.verts, c.verts), ("faces", a.faces, c.faces), ("edges", a.edges, c.edges), ("bytes", a.bytes, c.bytes), ("pen moves", a.pen_moves, c.pen_moves)] {
                            ui.label(l);
                            ui.label(x.to_string());
                            ui.label(if y < x { RichText::new(y.to_string()).color(theme::OK) } else { RichText::new(y.to_string()) });
                            ui.end_row();
                        }
                        if let Some((r0, r1)) = runs {
                            ui.label("w3_draw T").on_hover_text("Measured on the emulated 48K, average over 16 views round the model and this one (from above only with Seen from above only)");
                            ui.label(opt::fmt_n(r0.avg_draw()));
                            ui.label(opt::fmt_n(r1.avg_draw()));
                            ui.end_row();
                            ui.label("update T");
                            ui.label(opt::fmt_n(r0.avg_update()));
                            ui.label(opt::fmt_n(r1.avg_update()));
                            ui.end_row();
                        }
                    });
                    if let Some((r0, r1)) = runs {
                        let saved = r0.avg_draw() as i64 - r1.avg_draw() as i64;
                        ui.label(theme::status_text(if saved > 0 { Status::Ok } else { Status::Info }, format!("{} T an update saved ({:.1} %)", saved, 100.0 * saved as f32 / r0.avg_draw().max(1) as f32)));
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(rep.src != m.src, egui::Button::new("Apply")).on_hover_text("The optimised model, as one undo step (the edge order is the build's)").clicked() {
                            apply = Some(rep.src.clone());
                        }
                        if let Some((l, o, _)) = &rep.lod
                            && ui.button(format!("Save the LOD ({} edges)…", o.edges.len())).on_hover_text("Writes models/<name>_lod.toml beside this file (not over an existing one)").clicked()
                        {
                            save_lod = Some(l.clone());
                        }
                    });
                    for n in &rep.notes {
                        ui.label(weak(format!("• {n}")));
                    }
                    for w in &rep.warnings {
                        ui.label(theme::status_text(Status::Warn, w));
                    }
                }
                Err(e) => {
                    ui.label(theme::status_text(Status::Error, e));
                }
            }
        }
        if let Some(n) = apply {
            edit(s, "Optimise", Ok(n));
        }
        if let Some(l) = save_lod {
            self.save_lod(s, name, &l);
        }
        // Import.
        ui.separator();
        ui.label(RichText::new("Import a Wavefront OBJ").strong());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.import_path).desired_width(160.0).hint_text("path/to/ship.obj"));
            if ui.add_enabled(!self.import_path.trim().is_empty(), egui::Button::new("Import")).on_hover_text("A new models/<name>.toml fitted to +-100 model units, opened here").clicked() {
                self.import(s);
            }
        });
    }

    fn save_lod(&mut self, s: &mut Session, name: &str, l: &zx_gfx::model::ModelSource) {
        let Some(dir) = s.path.as_ref().and_then(|p| p.parent()).map(|d| d.to_path_buf()) else { return };
        let out = dir.join(format!("{name}_lod.toml"));
        if out.exists() {
            s.note(Status::Warn, format!("{} exists: not written over", out.display()));
            return;
        }
        let mut lines = vec![format!("# {name}_lod: a lower level of detail of {name} (the vector studio's optimiser).")];
        let base = Model { lines: vec![String::new()], src: Default::default(), built: Err(String::new()) };
        let m = base.with_src(l.clone());
        lines.extend(m.lines.into_iter().filter(|x| !x.is_empty()));
        lines.push(String::new());
        match std::fs::write(&out, lines.join("\n")) {
            Ok(()) => s.note(Status::Ok, format!("Wrote {}", out.file_name().unwrap_or_default().to_string_lossy())),
            Err(e) => s.note(Status::Error, format!("{}: {e}", out.display())),
        }
    }

    fn import(&mut self, s: &mut Session) {
        let src = std::path::PathBuf::from(self.import_path.trim());
        let stem = src.file_stem().and_then(|x| x.to_str()).unwrap_or("model").to_string();
        let dir = s.project().map(|d| d.join("models")).or_else(|| s.path.as_ref().and_then(|p| p.parent()).map(|d| d.to_path_buf()));
        let Some(dir) = dir else {
            s.note(Status::Warn, "Open a project (or a model) first: the import goes into its models/");
            return;
        };
        let out = dir.join(format!("{stem}.toml"));
        let r = std::fs::read_to_string(&src).map_err(|e| format!("{}: {e}", src.display())).and_then(|t| vm::obj_to_text(&t, &stem, 100.0));
        match r {
            Ok(_) if out.exists() => s.note(Status::Warn, format!("{} exists: not written over", out.display())),
            Ok(text) => {
                let _ = std::fs::create_dir_all(&dir);
                if let Err(e) = std::fs::write(&out, text) {
                    s.note(Status::Error, format!("{}: {e}", out.display()));
                } else if s.dirty() {
                    s.note(Status::Ok, format!("Wrote {}: save or revert this file, then open it", out.display()));
                } else if let Err(e) = s.open(&out) {
                    s.note(Status::Error, e);
                } else {
                    s.note(Status::Ok, format!("Imported {} as {}", src.display(), out.display()));
                }
            }
            Err(e) => s.note(Status::Error, format!("Not imported: {e}")),
        }
    }

    // -----------------------------------------------------------------
    // Pictures.

    fn picture_view(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, name: &str, p: &Picture) {
        let rep = match pic::replay(p) {
            Ok(r) => r,
            Err(e) => {
                ui.label(theme::status_text(Status::Error, e));
                return;
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("Vector picture: {name}")).strong());
            for (t, l, tip) in [
                (PicTool::Line, "Line", "Click points; double-click, Enter or a right click ends the polyline"),
                (PicTool::Poly, "Shape", "A closed polyline: click points, end as for Line"),
                (PicTool::Fill, "Fill", "Flood-fill the clear region round the click (gx_flood)"),
                (PicTool::Text, "Text", "The ROM font at the click (x to a multiple of 8)"),
                (PicTool::Select, "Select", "Click a command's line to pick it; Delete removes it"),
            ] {
                if ui.selectable_label(self.tool == t, l).on_hover_text(tip).clicked() {
                    self.tool = t;
                    self.pending.clear();
                }
            }
            if self.tool == PicTool::Text {
                ui.add(egui::TextEdit::singleline(&mut self.text).desired_width(120.0).hint_text("WORDS"));
            }
            ui.separator();
            let total = rep.total();
            if ui.button(if self.playing { "⏹ Stop" } else { "▶ Draw at Spectrum speed" }).on_hover_text("Replay the commands as vp_draw would, one Spectrum frame (69,888 T) per frame").clicked() {
                self.playing = !self.playing;
                if self.playing {
                    self.play_t = Some(0);
                }
            }
            if self.speed == 0 {
                self.speed = 1;
            }
            egui::ComboBox::from_id_salt("vector-speed").selected_text(format!("×{}", self.speed)).width(46.0).show_ui(ui, |ui| {
                for k in [1u32, 2, 4, 8] {
                    ui.selectable_value(&mut self.speed, k, format!("×{k}"));
                }
            });
            let mut t = self.play_t.unwrap_or(total).min(total);
            if ui.add(egui::Slider::new(&mut t, 0..=total.max(1)).show_value(false)).changed() {
                self.play_t = Some(t);
                self.playing = false;
            }
            ui.label(weak(format!("frame {} of {}", t.div_ceil(FRAME), total.div_ceil(FRAME))));
        });
        let avail = ui.available_size() - vec2(0.0, 22.0);
        let z = ((avail.x - 16.0) / 256.0).min((avail.y - 8.0) / 192.0).clamp(0.75, 5.0);
        let (rect, _) = ui.allocate_exact_size(vec2(256.0 * z, 192.0 * z), Sense::hover());
        let resp = ui.interact(rect, canvas::canvas_id(), Sense::click());
        cv.rect = rect;
        if resp.clicked() {
            resp.request_focus();
        }
        cv.focused = resp.has_focus() || (resp.hovered() && ui.memory(|mm| mm.focused().is_none()));
        let t = self.play_t.unwrap_or(u32::MAX);
        let screen = rep.screen_at(t);
        let attr = rep.attr;
        let (ink, paper) = (zx_rgb(attr & 7, attr & 64 != 0), zx_rgb((attr >> 3) & 7, attr & 64 != 0));
        let key = hash_of(&(s.version, t.min(rep.total() + 1), name));
        let tex = self.tex_pic.get(ui.ctx(), "vector-pic", key, || screen_image(&screen, ink, paper));
        let pa = ui.painter_at(rect.expand(2.0));
        pa.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        pa.rect_stroke(rect.expand(1.0), 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
        let to = |q: (u8, u8)| pos2(rect.min.x + (q.0 as f32 + 0.5) * z, rect.min.y + (q.1 as f32 + 0.5) * z);
        if !self.playing {
            if let Some(Cmd::Line(ps) | Cmd::Poly(ps)) = self.selected_cmd.and_then(|i| p.cmds.get(i)) {
                let mut v: Vec<Pos2> = ps.iter().map(|q| to(*q)).collect();
                if matches!(p.cmds[self.selected_cmd.unwrap()], Cmd::Poly(_)) {
                    v.push(v[0]);
                }
                pa.add(egui::Shape::line(v, Stroke::new(2.5, theme::ACCENT_TEXT)));
            }
            if !self.pending.is_empty() {
                let mut v: Vec<Pos2> = self.pending.iter().map(|q| to(*q)).collect();
                if let Some(h) = resp.hover_pos() {
                    v.push(h);
                }
                pa.add(egui::Shape::line(v.clone(), Stroke::new(1.5, theme::ORANGE)));
                for q in &v {
                    pa.circle_filled(*q, 3.0, theme::ORANGE);
                }
            }
        }
        let at = resp.hover_pos().map(|h| (((h.x - rect.min.x) / z).clamp(0.0, 255.0) as u8, ((h.y - rect.min.y) / z).clamp(0.0, 191.0) as u8));
        let enter = cv.focused && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let finish = resp.double_clicked() || resp.secondary_clicked() || enter;
        if resp.clicked() && !resp.double_clicked() && !self.playing
            && let Some(q) = at
        {
            match self.tool {
                PicTool::Line | PicTool::Poly => {
                    if self.pending.last() != Some(&q) {
                        self.pending.push(q);
                    }
                }
                PicTool::Fill => {
                    let mut p2 = p.clone();
                    p2.cmds.push(Cmd::Fill(q.0, q.1));
                    put_picture(s, name, &p2, &format!("Fill at {},{}", q.0, q.1));
                }
                PicTool::Text => {
                    let w = self.text.trim().to_ascii_uppercase();
                    if !w.is_empty() {
                        let mut p2 = p.clone();
                        p2.cmds.push(Cmd::Text(q.0 & !7, q.1.min(184), w.chars().filter(|c| (' '..='~').contains(c) && *c != '"').take(32).collect()));
                        put_picture(s, name, &p2, &format!("Text \"{w}\""));
                    }
                }
                PicTool::Select => {
                    let hit = p.cmds.iter().enumerate().rev().find(|(_, c)| match c {
                        Cmd::Line(ps) | Cmd::Poly(ps) => {
                            let mut v = ps.clone();
                            if matches!(c, Cmd::Poly(_)) {
                                v.push(ps[0]);
                            }
                            v.windows(2).any(|w| vm::seg_dist((q.0 as f32, q.1 as f32), (w[0].0 as f32, w[0].1 as f32), (w[1].0 as f32, w[1].1 as f32)) <= 3.0)
                        }
                        Cmd::Fill(x, y) => x.abs_diff(q.0) <= 3 && y.abs_diff(q.1) <= 3,
                        Cmd::Text(x, y, t) => q.0 >= *x && (q.0 as usize) < *x as usize + 8 * t.len() && q.1 >= *y && q.1 < y.saturating_add(8),
                        _ => false,
                    });
                    self.selected_cmd = hit.map(|h| h.0);
                }
            }
        }
        if finish && !self.pending.is_empty() {
            if resp.double_clicked()
                && let Some(q) = at
                && self.pending.last() != Some(&q)
            {
                self.pending.push(q);
            }
            let pts = std::mem::take(&mut self.pending);
            let (ok, cmd) = match self.tool {
                PicTool::Poly => (pts.len() >= 3, Cmd::Poly(pts.clone())),
                _ => (pts.len() >= 2, Cmd::Line(pts.clone())),
            };
            if ok {
                let mut p2 = p.clone();
                p2.cmds.push(cmd);
                put_picture(s, name, &p2, &format!("{} of {} points", if self.tool == PicTool::Poly { "Shape" } else { "Line" }, pts.len()));
            } else {
                s.note(Status::Warn, "Too few points: a line takes two, a shape three");
            }
        }
        if cv.focused && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.pending.clear();
        }
        let status = match at {
            Some(q) => format!("{},{} · {} commands, {} bytes · drawn in {} T ({} frames)", q.0, q.1, p.cmds.len(), pic::encode(p).len(), opt::fmt_n(rep.total()), rep.total().div_ceil(FRAME)),
            None => format!("{} commands, {} bytes · drawn in {} T ({} frames)", p.cmds.len(), pic::encode(p).len(), opt::fmt_n(rep.total()), rep.total().div_ceil(FRAME)),
        };
        ui.label(weak(status));
    }

    fn picture_properties(&mut self, ui: &mut egui::Ui, s: &mut Session, name: &str, p: &Picture) {
        ui.label(RichText::new(format!("Vector picture: {name}")).strong());
        let bytes = pic::encode(p).len();
        ui.label(weak(format!("{} commands, {bytes} bytes (a bitmap screen is 6,912: {:.1} %)", p.cmds.len(), 100.0 * bytes as f32 / 6912.0)));
        let a = p.attr();
        let (mut ink, mut paper, mut bright) = (a & 7, (a >> 3) & 7, a & 64 != 0);
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Ink");
            changed |= ui.add(egui::DragValue::new(&mut ink).range(0..=7)).changed();
            ui.label("paper");
            changed |= ui.add(egui::DragValue::new(&mut paper).range(0..=7)).changed();
            changed |= ui.checkbox(&mut bright, "bright").changed();
        });
        if changed {
            let mut p2 = p.clone();
            p2.cmds.retain(|c| !matches!(c, Cmd::Colour { .. }));
            p2.cmds.insert(0, Cmd::Colour { ink, paper, bright });
            put_picture(s, name, &p2, "Colours");
        }
        ui.separator();
        ui.label(RichText::new("Commands").strong());
        let mut remove = None;
        for (i, l) in p.to_lines().iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("✖").on_hover_text("Remove this command").clicked() {
                    remove = Some(i);
                }
                let short: String = l.chars().take(38).collect();
                if ui.selectable_label(self.selected_cmd == Some(i), RichText::new(if short.len() < l.len() { format!("{short}…") } else { short }).monospace().small()).clicked() {
                    self.selected_cmd = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            let mut p2 = p.clone();
            p2.cmds.remove(i);
            put_picture(s, name, &p2, &format!("Remove command {}", i + 1));
            self.selected_cmd = None;
        }
        ui.separator();
        ui.label(RichText::new("Export").strong());
        if self.export_label.is_empty() {
            self.export_label = format!("pic_{name}");
        }
        ui.horizontal(|ui| {
            ui.label("Label");
            ui.add(egui::TextEdit::singleline(&mut self.export_label).desired_width(100.0));
            if ui.button(format!("Export gen/{name}.asm")).on_hover_text("The bytes as db lines; draw them with the Kit's vp_draw (HL = the label)").clicked() {
                let text = pic::to_asm(&self.export_label, p);
                match s.project().map(|d| d.join("gen").join(format!("{name}.asm"))) {
                    Some(out) => {
                        let _ = std::fs::create_dir_all(out.parent().unwrap());
                        match std::fs::write(&out, &text) {
                            Ok(()) => s.note(Status::Ok, format!("Exported gen/{name}.asm ({bytes} bytes of data)")),
                            Err(e) => s.note(Status::Error, format!("{}: {e}", out.display())),
                        }
                    }
                    None => s.note(Status::Warn, "no project: open the game's folder to export into its gen/"),
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("▶ Draw on the Spectrum").on_hover_text("vp_draw (games/kit/vecpic.asm) draws the bytes on the emulated 48K: its T-states, and whether it equals this preview").clicked() {
                let r = engine::run_player(&pic::encode(p), &engine::kit_dir(s.project())).and_then(|(screen, _, t)| pic::replay(p).map(|r| (t, r.screen_at(u32::MAX) == screen)));
                self.player = Some((s.version, r));
            }
            if let Some((ver, r)) = &self.player {
                let stale = if *ver != s.version { " (before the last change)" } else { "" };
                match r {
                    Ok((t, true)) => ui.label(theme::status_text(Status::Ok, format!("vp_draw: {} T = {} frames, equal to the preview{stale}", opt::fmt_n(*t), t.div_ceil(FRAME)))),
                    Ok((t, false)) => ui.label(theme::status_text(Status::Error, format!("vp_draw: {} T, but its picture differs from the preview{stale}", opt::fmt_n(*t)))),
                    Err(e) => ui.label(theme::status_text(Status::Error, e)),
                };
            }
        });
        ui.separator();
        ui.label(RichText::new("Trace from an image (AI)").strong());
        ui.label(weak("Copy the prompt to a model with the image; paste its commands; they are checked before they are added (one undo step). Ferrite calls no model."));
        ui.add(egui::TextEdit::singleline(&mut self.trace_image).hint_text("gfx/castle.png"));
        ui.add(egui::TextEdit::multiline(&mut self.trace_reply).desired_rows(3).hint_text("the model's commands (line ..., poly ..., fill ...)").font(egui::TextStyle::Monospace));
        ui.horizontal(|ui| {
            if ui.button("Copy the prompt").clicked() {
                ui.ctx().copy_text(pic::trace_prompt(&self.trace_image, ""));
            }
            if ui.add_enabled(!self.trace_reply.trim().is_empty(), egui::Button::new("Add the trace")).clicked() {
                match pic::picture_from_reply(&self.trace_reply) {
                    Ok(t) => {
                        let mut p2 = p.clone();
                        p2.cmds.extend(t.cmds);
                        put_picture(s, name, &p2, "AI: trace");
                        self.trace_reply.clear();
                    }
                    Err(e) => s.note(Status::Error, format!("The trace was not added: {e}")),
                }
            }
        });
        ui.separator();
        egui::CollapsingHeader::new(RichText::new("Items of the file").strong()).id_salt("vector-items").show(ui, |ui| super::items_list(ui, s));
    }
}

impl Plugin for Vector {
    fn name(&self) -> &'static str {
        "Vector"
    }

    fn edits(&self, kind: Kind) -> bool {
        kind == Kind::Vector
    }

    fn own_view(&self, s: &Session) -> bool {
        stub(s).is_some()
    }

    fn properties(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        if let Some((name, m)) = current_model(s) {
            match m {
                Ok(m) => {
                    self.fit_once(&name, &m);
                    self.model_properties(ui, s, &name, &m)
                }
                Err(e) => {
                    ui.label(theme::status_text(Status::Error, e));
                }
            }
        } else if let Some((name, p)) = current_picture(s) {
            match p {
                Ok(p) => self.picture_properties(ui, s, &name, &p),
                Err(e) => {
                    ui.label(theme::status_text(Status::Error, e));
                }
            }
        }
    }

    fn central(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState) -> bool {
        if let Some((name, m)) = current_model(s) {
            match m {
                Ok(m) => {
                    self.fit_once(&name, &m);
                    self.model_view(ui, s, cv, &name, &m)
                }
                Err(e) => {
                    ui.label(theme::status_text(Status::Error, format!("{name}: {e}")));
                }
            }
            return true;
        }
        if let Some((name, p)) = current_picture(s) {
            match p {
                Ok(p) => self.picture_view(ui, s, cv, &name, &p),
                Err(e) => {
                    ui.label(theme::status_text(Status::Error, format!("{name}: {e}")));
                }
            }
            return true;
        }
        false
    }

    fn tick(&mut self, ctx: &egui::Context, s: &mut Session) {
        if !self.playing {
            return;
        }
        let Some((_, Ok(p))) = current_picture(s) else {
            self.playing = false;
            return;
        };
        let total = pic::replay(&p).map(|r| r.total()).unwrap_or(0);
        let t = self.play_t.unwrap_or(0).saturating_add(FRAME * self.speed.max(1));
        if t >= total {
            self.play_t = None;
            self.playing = false;
        } else {
            self.play_t = Some(t);
            ctx.request_repaint();
        }
    }

    fn keys(&mut self, ctx: &egui::Context, s: &mut Session) {
        let Some((name, Ok(m))) = current_model(s) else {
            if let Some((name, Ok(p))) = current_picture(s)
                && let Some(i) = self.selected_cmd
                && ctx.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
                && i < p.cmds.len()
            {
                let mut p2 = p.clone();
                p2.cmds.remove(i);
                put_picture(s, &name, &p2, &format!("Remove command {}", i + 1));
                self.selected_cmd = None;
            }
            return;
        };
        let (del, c, f, a) = ctx.input(|i| {
            let plain = !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.command;
            (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace), plain && i.key_pressed(egui::Key::C), plain && i.key_pressed(egui::Key::F), plain && i.key_pressed(egui::Key::A))
        });
        let src = m.src.clone();
        let r: Option<(String, Result<zx_gfx::model::ModelSource, String>)> = if del {
            match (self.sel.verts.as_slice(), self.sel.edge, self.sel.face) {
                ([v], _, _) => Some((format!("Delete v{v}"), Ok(vm::delete_vertex(&src, *v)))),
                (_, Some(e), _) => m.built.as_ref().ok().and_then(|b| b.obj.edges.get(e)).map(|ed| (format!("Delete e{e}"), vm::delete_edge(&src, ed[0] as usize, ed[1] as usize))),
                (_, _, Some(fi)) => Some((format!("Delete face {fi}"), vm::delete_face(&src, fi))),
                _ => None,
            }
        } else if c && self.sel.verts.len() == 2 {
            let v = &self.sel.verts;
            Some((format!("Connect v{}-v{}", v[0], v[1]), vm::connect(&src, v[0], v[1])))
        } else if f && self.sel.verts.len() >= 3 {
            Some(("Make face".into(), vm::add_face(&src, &self.sel.verts)))
        } else if a {
            let at = self.sel.verts.first().map(|&v| src.vertices[v]).map(|p| [p[0] + 8.0, p[1], p[2]]).unwrap_or([0.0; 3]);
            let (n, i) = vm::add_vertex(&src, at);
            self.sel = Sel { verts: vec![i], ..Default::default() };
            Some((format!("Add v{i}"), Ok(n)))
        } else {
            None
        };
        if let Some((label, r)) = r {
            match r.and_then(|n| {
                let m2 = m.with_src(n);
                m2.built.as_ref().map_err(|e| e.clone())?;
                Ok(m2)
            }) {
                Ok(m2) => {
                    put_model(s, &name, &m2, &label, false);
                    if del {
                        self.sel.clear();
                    }
                }
                Err(e) => s.note(Status::Error, format!("{label}: {e}")),
            }
        }
    }

    fn cost_bar(&mut self, ui: &mut egui::Ui, s: &Session) -> bool {
        if let Some((name, Ok(m))) = current_model(s) {
            let Ok(b) = &m.built else { return false };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{name}:")).strong());
                ui.label(format!("{} bytes", b.obj.to_bytes().len())).on_hover_text("The object w3_draw reads: header, vertices, faces, edges");
                ui.label("·");
                ui.label(format!("w3_draw about {} T (make_model's estimate)", opt::fmt_n(b.report.cost_estimate))).on_hover_text("zx_gfx::model: setup, per face, per vertex used, per edge drawn; pixels not included");
                if let Some((key, Ok(run))) = &self.engine {
                    ui.label("·");
                    let stale = *key != self.key(s);
                    let pct = 100.0 * run.avg_update() as f32 / FRAME as f32;
                    let (bar, _) = ui.allocate_exact_size(vec2(80.0, 10.0), Sense::hover());
                    ui.painter().rect_filled(bar, 2.0, theme::BG_FIELD);
                    let fill = Rect::from_min_size(bar.min, vec2(bar.width() * (pct / 100.0).min(1.0), bar.height()));
                    ui.painter().rect_filled(fill, 2.0, if pct > 100.0 { theme::ERROR } else { theme::ACCENT });
                    ui.label(format!(
                        "measured on the 48K: w3_draw {} T (worst {}), an update {} T = {pct:.1} % of a frame{}",
                        opt::fmt_n(run.avg_draw()),
                        opt::fmt_n(run.worst_draw()),
                        opt::fmt_n(run.avg_update()),
                        if stale { " (before the last change)" } else { "" }
                    ))
                    .on_hover_text("vector_engine: w3_begin (CLEAR), w3_camera and w3_draw timed by breakpoints on the emulated Spectrum 48K, contention included");
                }
            });
            return true;
        }
        if let Some((name, Ok(p))) = current_picture(s) {
            let Ok(r) = pic::replay(&p) else { return false };
            let bytes = pic::encode(&p).len();
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{name}:")).strong());
                ui.label(format!("{bytes} bytes ({:.1} % of a 6,912-byte screen)", 100.0 * bytes as f32 / 6912.0));
                ui.label("·");
                ui.label(format!("drawn in {} T = {} frames ({:.2} s)", opt::fmt_n(r.total()), r.total().div_ceil(FRAME), r.total() as f32 / 3_500_000.0)).on_hover_text("vp_draw's steps at the costs measured on the emulated 48K: a line 500 + 95 a pixel, a fill 2,000 + 615 a pixel set, a glyph 1,800, the colours 24,000");
                ui.label("·");
                ui.label(format!("{} commands", p.cmds.len()));
            });
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_with(path: &std::path::Path) -> Session {
        let mut s = Session::default();
        s.open(path).unwrap();
        s
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ferrite-u56-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("models")).unwrap();
        d
    }

    #[test]
    fn a_model_opens_edits_undoes_and_saves_as_its_text() {
        let d = scratch("model");
        let src = ferrite_games::games_dir().join("vector/models/quill.toml");
        let text = std::fs::read_to_string(&src).unwrap();
        let p = d.join("models/quill.toml");
        std::fs::write(&p, &text).unwrap();
        let mut s = session_with(&p);
        assert_eq!(s.selected.as_deref(), Some("quill"));
        let (name, m) = current_model(&s).unwrap();
        let m = m.unwrap();
        // Saved unchanged: byte for byte.
        s.save().unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
        // An edit, one undo step; undo; redo; save: one line changed.
        let m2 = m.with_src(vm::move_vertex(&m.src, 2, [30.0, 0.0, -20.0]));
        put_model(&mut s, &name, &m2, "Move v2", false);
        assert_eq!(s.undo.done().last().map(|st| st.label.as_str()), Some("Move v2"));
        s.undo();
        assert_eq!(current_model(&s).unwrap().1.unwrap().lines, m.lines);
        s.redo();
        s.save().unwrap();
        let after = std::fs::read_to_string(&p).unwrap();
        let changed: Vec<(&str, &str)> = text.lines().zip(after.lines()).filter(|(a, b)| a != b).collect();
        assert_eq!(changed.len(), 1, "{changed:?}");
        assert!(changed[0].1.contains("[30, 0, -20]"));
        // A change on disk reads back as the same model.
        let mut s2 = session_with(&p);
        assert_eq!(current_model(&s2).unwrap().1.unwrap().src, m2.src);
        s2.revert();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_plugin_measures_and_optimises() {
        let d = scratch("opt");
        let src = ferrite_games::games_dir().join("saltglass/models/crawler.toml");
        let p = d.join("models/crawler.toml");
        std::fs::copy(&src, &p).unwrap();
        let mut s = session_with(&p);
        let mut v = Vector::default();
        let (name, m) = current_model(&s).unwrap();
        v.fit_once(&name, &m.unwrap());
        v.test_in_engine(&s);
        let run = v.engine.as_ref().unwrap().1.as_ref().unwrap().clone();
        assert!(run.equal() && run.avg_draw() > 0);
        v.steps.from_above = true;
        v.run_optimiser(&s);
        let (_, rep, runs) = v.report.as_ref().unwrap();
        let rep = rep.as_ref().unwrap();
        let (r0, r1) = runs.as_ref().unwrap();
        assert!(rep.after.faces < rep.before.faces);
        assert!(r1.avg_draw() < r0.avg_draw(), "{} -> {}", r0.avg_draw(), r1.avg_draw());
        // Applying is one undo step that saves as text.
        let (name, m) = current_model(&s).unwrap();
        let m2 = m.unwrap().with_src(rep.src.clone());
        put_model(&mut s, &name, &m2, "Optimise", false);
        s.save().unwrap();
        let back = zx_gfx::model::parse_model(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(back, rep.src);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pictures_are_items_of_a_zxa() {
        let d = scratch("pic");
        let p = d.join("title.zxa");
        let mut doc = zx_assets::model::Document { format: 2, ..Default::default() };
        doc.items.push(Item::Stub(StubItem { kind: Kind::Vector, name: "title".into(), args: vm::PICTURE.into(), lines: pic::sample().to_lines() }));
        std::fs::write(&p, doc.to_text()).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        let mut s = session_with(&p);
        let (name, pc) = current_picture(&s).unwrap();
        let pc = pc.unwrap();
        assert_eq!(pc, pic::sample());
        s.save().unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
        let mut p2 = pc.clone();
        p2.cmds.push(Cmd::Fill(10, 10));
        put_picture(&mut s, &name, &p2, "Fill");
        s.save().unwrap();
        let back = zx_assets::text::parse(&std::fs::read_to_string(&p).unwrap()).unwrap();
        match back.get("title") {
            Some(Item::Stub(st)) => assert_eq!(Picture::parse(&st.lines).unwrap(), p2),
            _ => panic!("no picture"),
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
