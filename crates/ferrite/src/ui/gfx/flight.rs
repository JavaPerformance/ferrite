//! K7: the flight editors (docs/kit2/FLIGHT.md §7), a plugin of the
//! graphics studio for `flight` items. The model is
//! `ferrite_games::flight` (the records the Kit's flight module reads,
//! byte for byte); this is its egui face. One item, one editor:
//!
//! * `flight NAME world`, the **world editor**: a top-down map of the
//!   `wd_poly` islands, strips and threshold bars, the `wd_rwy` runways
//!   and the `wd_mark` landmarks. Click selects a record (and a polygon's
//!   vertex), a drag moves it; Properties: its fields, the circle fitted,
//!   the checks (convex, inside the circle), the bytes, Export (the asm
//!   data, as gen/world.asm).
//! * `flight NAME craft`, the **aircraft tuner**: the 18-byte `fl_craft`
//!   record's fields, and the four checks of spike S3 (cruise, the turn,
//!   the stall, the take-off) as curves: the Kit's own `fl_step` on a flat
//!   Z80 beside the f64 model of the same equations.
//! * `flight NAME rec`, the **flight recorder view**: a `rec_` recording
//!   replayed through the Kit's flight model (with the document's craft),
//!   as a path from above (over the world's islands) and from the side,
//!   the touchdowns marked; the timeline picks a step, Properties show its
//!   `fl_state`.
//! * `flight NAME panel`, the **panel layout tool**: the `pn_inst`
//!   records on the Spectrum's 32 x 24 cells, a preview of each with a
//!   sample value; click selects, a drag moves by cells; the cost an
//!   update from panel.asm's `;@ cost` lines.

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use ferrite_games::flight::{self, Craft, Curve, FlState, Panel, Recording, Recs, What, World};
use zx_assets::Op;
use zx_assets::model::{Item, Kind, StubItem};

use super::canvas::CanvasState;
use super::{Plugin, Session};
use crate::ui::studio::hash_of;
use crate::ui::theme::{self, Status};

/// The Spectrum's colours (bright 0, 1).
const ZX: [[Color32; 8]; 2] = [
    [
        Color32::from_rgb(0, 0, 0),
        Color32::from_rgb(0, 0, 205),
        Color32::from_rgb(205, 0, 0),
        Color32::from_rgb(205, 0, 205),
        Color32::from_rgb(0, 205, 0),
        Color32::from_rgb(0, 205, 205),
        Color32::from_rgb(205, 205, 0),
        Color32::from_rgb(205, 205, 205),
    ],
    [
        Color32::from_rgb(0, 0, 0),
        Color32::from_rgb(0, 0, 255),
        Color32::from_rgb(255, 0, 0),
        Color32::from_rgb(255, 0, 255),
        Color32::from_rgb(0, 255, 0),
        Color32::from_rgb(0, 255, 255),
        Color32::from_rgb(255, 255, 0),
        Color32::from_rgb(255, 255, 255),
    ],
];

fn paper(attr: u8) -> Color32 {
    ZX[(attr >> 6 & 1) as usize][(attr >> 3 & 7) as usize]
}

fn ink(attr: u8) -> Color32 {
    ZX[(attr >> 6 & 1) as usize][(attr & 7) as usize]
}

fn weak(t: impl Into<String>) -> RichText {
    RichText::new(t.into()).small().color(theme::TEXT_WEAK)
}

/// The selected flight item: its stub and what it holds.
fn selected(s: &Session) -> Option<(StubItem, What)> {
    let n = s.selected.clone()?;
    match s.doc.get(&n)? {
        Item::Stub(st) if st.kind == Kind::Flight => {
            let w = What::from_word(st.args.split_whitespace().next().unwrap_or(""))?;
            Some((st.clone(), w))
        }
        _ => None,
    }
}

fn put(s: &mut Session, label: &str, st: &StubItem, lines: Vec<String>) -> bool {
    if lines == st.lines {
        return false;
    }
    s.apply(label, Op::Put { item: Item::Stub(StubItem { lines, ..st.clone() }), at: None })
}

/// The first item of a kind in the document, parsed.
fn first_of<T>(s: &Session, what: What, parse: impl Fn(&[String]) -> Result<T, String>) -> Option<(String, T)> {
    flight::items(&s.doc).into_iter().find(|(_, w)| *w == what).and_then(|(n, _)| flight::stub(&s.doc, &n).and_then(|st| parse(&st.lines).ok().map(|t| (n, t))))
}

/// A world point to the map and back.
#[derive(Clone, Copy)]
struct MapXf {
    origin: Pos2,
    x0: f64,
    y1: f64,
    scale: f32,
}

impl MapXf {
    fn fit(rect: Rect, b: (f64, f64, f64, f64)) -> MapXf {
        let pad = 300.0;
        let (x0, y0, x1, y1) = (b.0 - pad, b.1 - pad, b.2 + pad, b.3 + pad);
        let scale = (rect.width() / (x1 - x0) as f32).min(rect.height() / (y1 - y0) as f32);
        let w = (x1 - x0) as f32 * scale;
        let h = (y1 - y0) as f32 * scale;
        MapXf { origin: pos2(rect.center().x - w / 2.0, rect.center().y - h / 2.0), x0, y1, scale }
    }
    fn to(&self, x: f64, y: f64) -> Pos2 {
        pos2(self.origin.x + (x - self.x0) as f32 * self.scale, self.origin.y + (self.y1 - y) as f32 * self.scale)
    }
    fn from(&self, p: Pos2) -> (f64, f64) {
        (self.x0 + ((p.x - self.origin.x) / self.scale) as f64, self.y1 - ((p.y - self.origin.y) / self.scale) as f64)
    }
}

/// What a world click picked: group, record, vertex.
type Pick = (usize, usize, Option<usize>);

fn inside(p: &flight::Poly, x: f64, y: f64) -> bool {
    let n = p.xy.len();
    let mut sign = 0.0f64;
    for i in 0..n {
        let (a, b) = (p.xy[i], p.xy[(i + 1) % n]);
        let c = (b.0 as f64 - a.0 as f64) * (y - a.1 as f64) - (b.1 as f64 - a.1 as f64) * (x - a.0 as f64);
        if c != 0.0 {
            if sign != 0.0 && c.signum() != sign {
                return false;
            }
            sign = c.signum();
        }
    }
    true
}

/// The record under a world point (m): a vertex of the selected polygon
/// first, then landmarks and runway thresholds within `near` m, then the
/// smallest polygon containing it.
fn pick(w: &World, sel: Option<(usize, usize)>, x: f64, y: f64, near: f64) -> Option<Pick> {
    let d = |a: f64, b: f64| ((a - x).powi(2) + (b - y).powi(2)).sqrt();
    if let Some((g, r)) = sel
        && let Some(Recs::Poly(v)) = w.groups.get(g).map(|g| &g.recs)
        && let Some(p) = v.get(r)
        && let Some(k) = p.xy.iter().position(|&(vx, vy)| d(vx as f64, vy as f64) < near)
    {
        return Some((g, r, Some(k)));
    }
    for (gi, g) in w.groups.iter().enumerate() {
        match &g.recs {
            Recs::Mark(v) => {
                if let Some(i) = v.iter().position(|m| d(m.x as f64, m.y as f64) < near) {
                    return Some((gi, i, None));
                }
            }
            Recs::Rwy(v) => {
                if let Some(i) = v.iter().position(|r| d(r.x as f64, r.y as f64) < near) {
                    return Some((gi, i, None));
                }
            }
            _ => {}
        }
    }
    let mut best: Option<(Pick, u16)> = None;
    for (gi, g) in w.groups.iter().enumerate() {
        if let Recs::Poly(v) = &g.recs {
            for (i, p) in v.iter().enumerate() {
                if inside(p, x, y) && best.as_ref().is_none_or(|b| p.r < b.1) {
                    best = Some(((gi, i, None), p.r));
                }
            }
        }
    }
    best.map(|b| b.0)
}

/// A world record moved by (dx, dy) m (a vertex alone when given).
fn move_rec(w: &mut World, (g, r, v): Pick, dx: i32, dy: i32) {
    let mv = |a: &mut u16, d: i32| *a = (*a as i32 + d).clamp(0, 65535) as u16;
    match &mut w.groups[g].recs {
        Recs::Poly(ps) => {
            let p = &mut ps[r];
            match v {
                Some(k) => {
                    mv(&mut p.xy[k].0, dx);
                    mv(&mut p.xy[k].1, dy);
                }
                None => {
                    for q in &mut p.xy {
                        mv(&mut q.0, dx);
                        mv(&mut q.1, dy);
                    }
                    mv(&mut p.cx, dx);
                    mv(&mut p.cy, dy);
                }
            }
        }
        Recs::Rwy(rs) => {
            mv(&mut rs[r].x, dx);
            mv(&mut rs[r].y, dy);
        }
        Recs::Mark(ms) => {
            mv(&mut ms[r].x, dx);
            mv(&mut ms[r].y, dy);
        }
        Recs::Bytes(_) => {}
    }
}

#[derive(Default)]
pub struct Flight {
    /// World: the selected record (group, record) and vertex.
    pub sel: Option<(usize, usize)>,
    pub vertex: Option<usize>,
    /// A drag in progress: the world point it started at.
    drag: Option<(f64, f64)>,
    /// Tuner: the curves of the craft bytes hashed.
    curves: Option<(u64, Vec<Curve>)>,
    /// Recorder: the step shown, and the replay of (recording, craft).
    pub step: usize,
    replay: Option<(u64, Vec<FlState>, Vec<usize>)>,
    /// Panel: the selected instrument.
    pub inst: usize,
    /// Export shown (the item's asm).
    pub export: bool,
    /// Panel: the preview's sample (0-1 across each instrument's range),
    /// swept when `sweep`; the glyph planes read (path, planes); the
    /// preview's texture (the screen's bytes hashed).
    pub sample: f64,
    pub sweep: bool,
    glyphs: Option<(std::path::PathBuf, Result<Vec<u8>, String>)>,
    tex: Option<(u64, egui::TextureHandle)>,
    /// The item the state above is for.
    item: String,
}

/// An item's lines with `new` for its records, its other lines (a
/// panel's `glyphs` and `strip`, a recording's `start`) kept first.
fn keep(st: &StubItem, record: &str, new: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = st.lines.iter().filter(|l| l.split_whitespace().next() != Some(record)).cloned().collect();
    out.extend(new);
    out
}

/// A panel item's `glyphs PATH` (relative to the file) and `strip TEXT`.
fn panel_extras(st: &StubItem) -> (Option<String>, Vec<u8>) {
    let mut glyphs = None;
    let mut strip = Vec::new();
    for l in &st.lines {
        if let Some(r) = l.strip_prefix("glyphs ") {
            glyphs = Some(r.trim().to_string());
        } else if let Some(r) = l.strip_prefix("strip ") {
            strip = r.trim().as_bytes().to_vec();
        }
    }
    (glyphs, strip)
}

/// A screen's 6,912 bytes as a 256 x 192 picture (FLASH not shown).
fn screen_image(scr: &[u8]) -> egui::ColorImage {
    let mut img = egui::ColorImage::new([256, 192], vec![Color32::BLACK; 256 * 192]);
    for y in 0..192usize {
        for cx in 0..32usize {
            let byte = scr[(y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2 | cx];
            let attr = scr[6144 + (y >> 3) * 32 + cx];
            for bit in 0..8 {
                img.pixels[y * 256 + cx * 8 + bit] = if byte & (0x80 >> bit) != 0 { ink(attr) } else { paper(attr) };
            }
        }
    }
    img
}

impl Flight {
    fn fix(&mut self, st: &StubItem) {
        if self.item != st.name {
            *self = Flight { item: st.name.clone(), sample: 0.6, ..Default::default() };
        }
    }

    /// The panel as the Kit's pn_ routines draw it (on a flat Z80) with
    /// the sample values, as a texture; None without glyph planes.
    fn panel_preview(&mut self, ctx: &egui::Context, s: &Session, st: &StubItem, pn: &Panel) -> Option<Result<egui::TextureHandle, String>> {
        let (path, strip) = panel_extras(st);
        let path = s.path.as_ref().and_then(|p| p.parent()).zip(path).map(|(d, f)| d.join(f))?;
        if self.glyphs.as_ref().is_none_or(|(p, _)| *p != path) {
            let g = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display())).and_then(|t| flight::glyph_planes(&t));
            self.glyphs = Some((path, g));
        }
        let glyphs = match &self.glyphs.as_ref().unwrap().1 {
            Ok(g) => g.clone(),
            Err(e) => return Some(Err(e.clone())),
        };
        let scr = flight::panel_screen(pn, &flight::sweep_values(pn, self.sample), &glyphs, &strip);
        let key = hash_of(&scr);
        if self.tex.as_ref().is_none_or(|t| t.0 != key) {
            self.tex = Some((key, ctx.load_texture("flight-panel", screen_image(&scr), egui::TextureOptions::NEAREST)));
        }
        Some(Ok(self.tex.as_ref().unwrap().1.clone()))
    }

    // -----------------------------------------------------------------
    // world

    fn world_view(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, st: &StubItem, w: &World) {
        let avail = ui.available_rect_before_wrap();
        let (rect, resp) = ui.allocate_exact_size(avail.size(), Sense::click_and_drag());
        cv.rect = rect;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let xf = MapXf::fit(rect.shrink(16.0), w.bounds());
        // the sea, and a 1 km grid
        let (a, b) = (xf.to(xf.x0, xf.y1), xf.to(w.bounds().2 + 300.0, w.bounds().1 - 300.0));
        p.rect_filled(Rect::from_two_pos(a, b), 0.0, Color32::from_rgb(0, 0, 150));
        let grid = Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 160, 255, 50));
        let (bx0, by0, bx1, by1) = w.bounds();
        let mut gx = ((bx0 - 300.0) / 1000.0).ceil() * 1000.0;
        while gx <= bx1 + 300.0 {
            p.line_segment([xf.to(gx, by0 - 300.0), xf.to(gx, by1 + 300.0)], grid);
            p.text(xf.to(gx, by0 - 300.0) + vec2(2.0, -2.0), Align2::LEFT_BOTTOM, format!("{:.0}", gx), FontId::monospace(9.0), theme::TEXT_WEAK);
            gx += 1000.0;
        }
        let mut gy = ((by0 - 300.0) / 1000.0).ceil() * 1000.0;
        while gy <= by1 + 300.0 {
            p.line_segment([xf.to(bx0 - 300.0, gy), xf.to(bx1 + 300.0, gy)], grid);
            p.text(xf.to(bx0 - 300.0, gy) + vec2(2.0, -2.0), Align2::LEFT_BOTTOM, format!("{:.0}", gy), FontId::monospace(9.0), theme::TEXT_WEAK);
            gy += 1000.0;
        }
        // the polygons, group by group (as the game draws them: the far
        // shapes are drawn outlined only, over the islands)
        for (gi, g) in w.groups.iter().enumerate() {
            match &g.recs {
                Recs::Poly(v) => {
                    // (a group with the same circles as an earlier one is
                    // its far outline: Skerry's shapes are its isles' LOD)
                    let outline_only = gi > 0 && w.groups[..gi].iter().any(|o| matches!(&o.recs, Recs::Poly(ov) if ov.len() == v.len() && ov.iter().zip(v).all(|(a, b)| a.cx == b.cx && a.cy == b.cy && a.r == b.r)));
                    for (i, poly) in v.iter().enumerate() {
                        let pts: Vec<Pos2> = poly.xy.iter().map(|&(x, y)| xf.to(x as f64, y as f64)).collect();
                        let on = self.sel == Some((gi, i));
                        if outline_only {
                            p.add(egui::Shape::closed_line(pts.clone(), Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 90))));
                        } else {
                            p.add(egui::Shape::convex_polygon(pts.clone(), paper(poly.pattern & 0x7F), Stroke::new(if on { 2.0 } else { 0.0 }, theme::ACCENT_TEXT)));
                        }
                        if on {
                            p.circle_stroke(xf.to(poly.cx as f64, poly.cy as f64), poly.r as f32 * xf.scale, Stroke::new(1.0, theme::WARN));
                            for (k, q) in pts.iter().enumerate() {
                                let hot = self.vertex == Some(k);
                                p.circle_filled(*q, if hot { 5.0 } else { 3.5 }, if hot { theme::WARN } else { theme::ACCENT_TEXT });
                            }
                        }
                    }
                }
                Recs::Rwy(v) => {
                    for (i, r) in v.iter().enumerate() {
                        let (ex, ey) = r.end();
                        let (a, b) = (xf.to(r.x as f64, r.y as f64), xf.to(ex, ey));
                        let on = self.sel == Some((gi, i));
                        p.line_segment([a, b], Stroke::new((r.width as f32 * xf.scale).max(2.0), if on { theme::ACCENT_TEXT } else { Color32::from_rgb(90, 90, 90) }));
                        p.circle_filled(a, 4.0, theme::VERMILION);
                        p.text(b + vec2(4.0, 0.0), Align2::LEFT_CENTER, format!("{}[{i}]", g.name), FontId::proportional(10.0), theme::TEXT_WEAK);
                    }
                }
                Recs::Mark(v) => {
                    for (i, m) in v.iter().enumerate() {
                        let c = xf.to(m.x as f64, m.y as f64);
                        let on = self.sel == Some((gi, i));
                        p.rect_filled(Rect::from_center_size(c, vec2(6.0, 6.0)), 0.0, ink(m.pattern & 0x7F));
                        p.rect_stroke(Rect::from_center_size(c, vec2(7.0, 7.0)), 0.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on { theme::ACCENT_TEXT } else { Color32::BLACK }), StrokeKind::Outside);
                        if on || i == 0 || v[i - 1].x != m.x || v[i - 1].y != m.y {
                            p.text(c + vec2(6.0, -6.0), Align2::LEFT_BOTTOM, format!("{} m", m.h), FontId::proportional(10.0), theme::TEXT_STRONG);
                        }
                    }
                }
                Recs::Bytes(_) => {}
            }
        }
        // the cursor's position; picking and dragging
        let near = 8.0 / xf.scale as f64;
        if let Some(h) = resp.hover_pos() {
            let (x, y) = xf.from(h);
            p.text(rect.left_bottom() + vec2(6.0, -6.0), Align2::LEFT_BOTTOM, format!("{x:.0}, {y:.0} m"), FontId::monospace(11.0), theme::TEXT_WEAK);
        }
        if (resp.clicked() || resp.drag_started())
            && let Some(h) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos())
        {
            let (x, y) = xf.from(h);
            match pick(w, self.sel, x, y, near) {
                Some((g, r, v)) => {
                    self.sel = Some((g, r));
                    self.vertex = v;
                }
                None if resp.clicked() => {
                    self.sel = None;
                    self.vertex = None;
                }
                None => {}
            }
            if resp.drag_started() && self.sel.is_some() {
                self.drag = Some((x, y));
            }
        }
        if let Some((x0, y0)) = self.drag
            && let Some(h) = resp.interact_pointer_pos()
        {
            let (x, y) = xf.from(h);
            let (dx, dy) = ((x - x0).round() as i32, (y - y0).round() as i32);
            if let Some((g, r)) = self.sel {
                // the preview: an outline where it goes
                let mut w2 = w.clone();
                move_rec(&mut w2, (g, r, self.vertex), dx, dy);
                if let Recs::Poly(v) = &w2.groups[g].recs {
                    let pts: Vec<Pos2> = v[r].xy.iter().map(|&(x, y)| xf.to(x as f64, y as f64)).collect();
                    p.add(egui::Shape::closed_line(pts, Stroke::new(1.5, theme::WARN)));
                }
                if resp.drag_stopped() {
                    self.drag = None;
                    if dx != 0 || dy != 0 {
                        let what = if self.vertex.is_some() { "Move a vertex" } else { "Move" };
                        put(s, &format!("{what}: {}[{r}]", w.groups[g].name), st, w2.to_lines());
                    }
                }
            } else {
                self.drag = None;
            }
        }
    }

    fn world_props(&mut self, ui: &mut egui::Ui, s: &mut Session, st: &StubItem, w: &World) {
        ui.label(RichText::new(format!("World: {}", st.name)).strong());
        ui.label(weak(format!("{} groups, {} bytes (wd_poly 32, wd_rwy 8, wd_mark 7 a record)", w.groups.len(), w.to_bytes().len())));
        egui::Grid::new("flight-world-groups").num_columns(3).striped(true).show(ui, |ui| {
            for (gi, g) in w.groups.iter().enumerate() {
                let on = self.sel.is_some_and(|(x, _)| x == gi);
                if ui.selectable_label(on, &g.name).clicked() {
                    self.sel = (!g.recs.is_empty() && !matches!(g.recs, Recs::Bytes(_))).then_some((gi, 0));
                    self.vertex = None;
                }
                ui.label(weak(format!("{}[{}]", g.recs.kit_type(), g.recs.len())));
                ui.label(weak(format!("{} B", g.recs.to_bytes().len())));
                ui.end_row();
            }
        });
        ui.separator();
        if let Some((g, r)) = self.sel
            && let Some(grp) = w.groups.get(g)
            && r < grp.recs.len()
        {
            let mut w2 = w.clone();
            let mut changed = false;
            ui.label(RichText::new(format!("{}[{r}] ({})", grp.name, grp.recs.kit_type())).strong());
            let drag16 = |ui: &mut egui::Ui, lbl: &str, v: &mut u16, tip: &str| -> bool {
                ui.label(lbl);
                let mut x = *v as i32;
                let c = ui.add(egui::DragValue::new(&mut x).range(0..=65535)).on_hover_text(tip).changed();
                *v = x as u16;
                c
            };
            let drag8 = |ui: &mut egui::Ui, lbl: &str, v: &mut u8, hex: bool, tip: &str| -> bool {
                ui.label(lbl);
                let mut x = *v as u32;
                let d = egui::DragValue::new(&mut x).range(0..=255);
                let c = ui.add(if hex { d.hexadecimal(2, false, true) } else { d }).on_hover_text(tip).changed();
                *v = x as u8;
                c
            };
            match &mut w2.groups[g].recs {
                Recs::Poly(v) => {
                    let p = &mut v[r];
                    ui.horizontal_wrapped(|ui| {
                        changed |= drag8(ui, "Pattern", &mut p.pattern, true, "$80 + an attribute: cells with smooth edges (sd_cpoly)");
                        changed |= drag16(ui, "cx", &mut p.cx, "The culling circle's centre (m)");
                        changed |= drag16(ui, "cy", &mut p.cy, "The culling circle's centre (m)");
                        changed |= drag16(ui, "r", &mut p.r, "The culling circle's radius (m)");
                    });
                    for (k, q) in p.xy.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            let hot = self.vertex == Some(k);
                            if ui.selectable_label(hot, format!("v{k}")).clicked() {
                                self.vertex = Some(k);
                            }
                            changed |= drag16(ui, "x", &mut q.0, "m east");
                            changed |= drag16(ui, "y", &mut q.1, "m north");
                        });
                    }
                    if ui.button("Fit the circle").on_hover_text("Centre the circle on the vertices, radius the farthest + 50 m (as ferrite_games::skerry makes them)").clicked() {
                        p.fit_circle(50);
                        changed = true;
                    }
                }
                Recs::Rwy(v) => {
                    let rw = &mut v[r];
                    ui.horizontal_wrapped(|ui| {
                        changed |= drag16(ui, "x", &mut rw.x, "The threshold (m east)");
                        changed |= drag16(ui, "y", &mut rw.y, "The threshold (m north)");
                        changed |= drag8(ui, "Heading", &mut rw.heading, false, "The landing direction, 256 a turn (0 north, 64 east)");
                        changed |= drag8(ui, "Width", &mut rw.width, false, "m");
                        changed |= drag16(ui, "Length", &mut rw.length, "m");
                    });
                }
                Recs::Mark(v) => {
                    let m = &mut v[r];
                    ui.horizontal_wrapped(|ui| {
                        changed |= drag16(ui, "x", &mut m.x, "The foot (m east)");
                        changed |= drag16(ui, "y", &mut m.y, "The foot (m north)");
                        changed |= drag8(ui, "Height", &mut m.h, false, "m");
                        changed |= drag8(ui, "Width", &mut m.w, false, "1/4 m");
                        changed |= drag8(ui, "Pattern", &mut m.pattern, true, "$80 + an attribute");
                    });
                }
                Recs::Bytes(_) => {}
            }
            if changed {
                put(s, &format!("{}[{r}]", grp.name), st, w2.to_lines());
            }
        } else {
            ui.label(weak("Click an island, strip, bar, runway threshold or landmark on the map (a drag moves it; on a selected polygon, its vertices)."));
        }
        ui.separator();
        let checks = w.checks();
        if checks.is_empty() {
            ui.label(theme::status_text(Status::Ok, "Checks: every polygon convex and inside its circle"));
        }
        for c in checks {
            ui.label(theme::status_text(Status::Warn, c));
        }
        self.export_ui(ui, || w.to_asm(), "gen/world.asm: the labels and records, assembled by the game's data.asm");
    }

    fn export_ui(&mut self, ui: &mut egui::Ui, text: impl Fn() -> String, what: &str) {
        ui.horizontal(|ui| {
            ui.toggle_value(&mut self.export, "Export").on_hover_text(what);
            if self.export && ui.button("Copy").clicked() {
                ui.ctx().copy_text(text());
            }
        });
        if self.export {
            let t = text();
            egui::ScrollArea::vertical().id_salt("flight-export").max_height(220.0).show(ui, |ui| {
                ui.label(RichText::new(t).monospace().small());
            });
        }
    }

    // -----------------------------------------------------------------
    // tuner

    fn curves_for(&mut self, c: &Craft) -> &Vec<Curve> {
        let key = hash_of(&c.0);
        if self.curves.as_ref().is_none_or(|(k, _)| *k != key) {
            self.curves = Some((key, flight::curves(c)));
        }
        &self.curves.as_ref().unwrap().1
    }

    fn tuner_view(&mut self, ui: &mut egui::Ui, cv: &mut CanvasState, c: &Craft) {
        let curves = self.curves_for(c).clone();
        let avail = ui.available_rect_before_wrap();
        let (rect, _) = ui.allocate_exact_size(avail.size(), Sense::hover());
        cv.rect = rect;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let cols = if rect.width() > 2.0 * rect.height() * 0.9 { 4 } else { 2 };
        let rows = curves.len().div_ceil(cols);
        let cw = rect.width() / cols as f32;
        let ch = rect.height() / rows as f32;
        for (i, cu) in curves.iter().enumerate() {
            let cell = Rect::from_min_size(rect.min + vec2((i % cols) as f32 * cw, (i / cols) as f32 * ch), vec2(cw, ch)).shrink(10.0);
            plot(&p, cell, cu);
        }
    }

    fn tuner_props(&mut self, ui: &mut egui::Ui, s: &mut Session, st: &StubItem, c: &Craft) {
        ui.label(RichText::new(format!("Aircraft: {} (fl_craft, 18 bytes)", st.name)).strong());
        let mut c2 = *c;
        let mut changed = false;
        egui::Grid::new("flight-craft").num_columns(2).striped(true).show(ui, |ui| {
            for (i, (name, tip)) in flight::CRAFT_FIELDS.iter().enumerate() {
                ui.label(*name).on_hover_text(*tip);
                let mut v = c2.0[i] as u32;
                if ui.add(egui::DragValue::new(&mut v).range(0..=255)).on_hover_text(*tip).changed() {
                    c2.0[i] = v as u8;
                    changed = true;
                }
                ui.end_row();
            }
        });
        if changed {
            put(s, &format!("{}: fl_craft", st.name), st, c2.to_lines());
        }
        ui.separator();
        ui.label(RichText::new("The Kit's fl_step against the f64 model").strong());
        let curves = self.curves_for(c).clone();
        egui::Grid::new("flight-craft-figures").num_columns(4).striped(true).show(ui, |ui| {
            for h in ["", "Z80", "f64", "apart"] {
                ui.label(weak(h));
            }
            ui.end_row();
            for cu in &curves {
                ui.label(cu.name).on_hover_text(cu.what);
                ui.label(format!("{:.2} {}", cu.figure.0, cu.unit));
                ui.label(format!("{:.2}", cu.figure.1));
                let e = cu.error();
                ui.label(theme::status_text(if e <= 5.0 { Status::Ok } else { Status::Warn }, format!("{e:.2} %")));
                ui.end_row();
            }
        });
        ui.label(weak("Spike S3's checks (FLIGHT.md §4.11): within 5 % passes. The turn's figure is deg/s; the take-off's the run to 10 m."));
        let label = st.name.clone();
        self.export_ui(ui, move || c2.to_asm(&label), "gen/craft.asm: the record, as data.asm's tern");
    }

    // -----------------------------------------------------------------
    // recorder

    fn replay_for(&mut self, s: &Session, st: &StubItem, rec: &Recording) -> Option<(Vec<FlState>, Vec<usize>, String)> {
        let (cname, craft) = first_of(s, What::Craft, Craft::from_lines)?;
        let start = st.lines.iter().find_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            (t.first() == Some(&"start") && t.len() == 3).then(|| Some((t[1].parse::<u16>().ok()?, t[2].parse::<u16>().ok()?))).flatten()
        });
        let (x, y) = start.unwrap_or((8000, 7760));
        let key = hash_of(&(rec.to_bytes(), craft.0, x, y));
        if self.replay.as_ref().is_none_or(|r| r.0 != key) {
            let (steps, starts) = flight::replay(&craft, rec, x, y, 20_000);
            self.replay = Some((key, steps, starts));
        }
        let r = self.replay.as_ref().unwrap();
        Some((r.1.clone(), r.2.clone(), cname))
    }

    fn recorder_view(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, st: &StubItem, rec: &Recording) {
        let Some((steps, _, _)) = self.replay_for(s, st, rec) else {
            ui.label("The replay needs an aircraft: a `flight NAME craft` item in this file.");
            return;
        };
        if steps.is_empty() {
            ui.label("The recording has no steps.");
            return;
        }
        self.step = self.step.min(steps.len() - 1);
        let avail = ui.available_rect_before_wrap();
        let (rect, resp) = ui.allocate_exact_size(avail.size(), Sense::click_and_drag());
        cv.rect = rect;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let top = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + rect.height() * 0.62)).shrink(12.0);
        let side = Rect::from_min_max(pos2(rect.min.x, top.max.y + 12.0), rect.max).shrink(12.0);
        // from above: the world's polygons, the path, the touchdowns
        let world = first_of(s, What::World, World::from_lines).map(|(_, w)| w);
        let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for st in &steps {
            b = (b.0.min(st.x()), b.1.min(st.y()), b.2.max(st.x()), b.3.max(st.y()));
        }
        let xf = MapXf::fit(top, b);
        p.rect_filled(top, 0.0, Color32::from_rgb(0, 0, 110));
        if let Some(w) = &world {
            let pp = p.with_clip_rect(top);
            for g in &w.groups {
                if let Recs::Poly(v) = &g.recs {
                    for poly in v {
                        let pts: Vec<Pos2> = poly.xy.iter().map(|&(x, y)| xf.to(x as f64, y as f64)).collect();
                        pp.add(egui::Shape::convex_polygon(pts, paper(poly.pattern & 0x7F).gamma_multiply(0.7), Stroke::NONE));
                    }
                }
            }
        }
        let path: Vec<Pos2> = steps.iter().map(|q| xf.to(q.x(), q.y())).collect();
        p.with_clip_rect(top).add(egui::Shape::line(path.clone(), Stroke::new(1.5, theme::YELLOW)));
        p.text(top.left_top() + vec2(6.0, 4.0), Align2::LEFT_TOP, "from above (north up)", FontId::proportional(11.0), theme::TEXT_STRONG);
        // from the side: height by distance flown
        p.rect_filled(side, 0.0, Color32::from_rgb(20, 40, 70));
        let hmax = steps.iter().map(|q| q.h()).fold(10.0, f64::max) * 1.1;
        let tmax = steps.iter().map(|q| q.trip()).fold(1.0, f64::max);
        let sp = |q: &FlState| pos2(side.min.x + (q.trip() / tmax) as f32 * side.width(), side.max.y - (q.h() / hmax) as f32 * side.height());
        let prof: Vec<Pos2> = steps.iter().map(sp).collect();
        p.add(egui::Shape::line(prof, Stroke::new(1.5, theme::SKY)));
        p.text(side.left_top() + vec2(6.0, 4.0), Align2::LEFT_TOP, format!("from the side: height (to {hmax:.0} m) by distance flown ({tmax:.0} m)"), FontId::proportional(11.0), theme::TEXT_STRONG);
        // touchdowns and lift-offs
        for (k, q) in steps.iter().enumerate() {
            let ev = q.events();
            if ev & 1 != 0 || ev & 2 != 0 {
                let c = if ev & 1 != 0 { theme::VERMILION } else { theme::OK };
                p.circle_filled(path[k], 4.0, c);
                p.circle_filled(sp(q), 4.0, c);
            }
        }
        // the step shown
        let q = &steps[self.step];
        p.circle_stroke(path[self.step], 6.0, Stroke::new(2.0, theme::TEXT_STRONG));
        p.circle_stroke(sp(q), 6.0, Stroke::new(2.0, theme::TEXT_STRONG));
        let hd = q.psi().to_radians();
        p.line_segment([path[self.step], path[self.step] + vec2(hd.sin() as f32, -hd.cos() as f32) * 18.0], Stroke::new(2.0, theme::TEXT_STRONG));
        // a click or drag on either view picks the nearest step
        if let Some(h) = resp.interact_pointer_pos()
            && (resp.clicked() || resp.dragged())
        {
            let near = |pts: &dyn Fn(usize) -> Pos2| (0..steps.len()).min_by(|&a, &b| pts(a).distance(h).total_cmp(&pts(b).distance(h)));
            let k = if top.contains(h) { near(&|k| path[k]) } else { near(&|k| sp(&steps[k])) };
            if let Some(k) = k {
                self.step = k;
            }
        }
    }

    fn recorder_props(&mut self, ui: &mut egui::Ui, s: &mut Session, st: &StubItem, rec: &Recording) {
        ui.label(RichText::new(format!("Flight recording: {}", st.name)).strong());
        let ups = rec.updates();
        let frames: u32 = ups.iter().map(|u| u.1 as u32).sum();
        ui.label(weak(format!("{} updates, {} frames ({:.1} s), {} bytes (rec_: the seed, {} runs)", ups.len(), frames, frames as f32 / 50.0, rec.to_bytes().len(), rec.runs.len())));
        let Some((steps, starts, craft)) = self.replay_for(s, st, rec) else {
            ui.label(theme::status_text(Status::Warn, "No aircraft in this file to replay it with"));
            return;
        };
        ui.label(weak(format!("Replayed through the Kit's fl_ (flat Z80) with {craft}: {} physics steps", steps.len())));
        let tds = steps.iter().filter(|q| q.events() & 1 != 0).count();
        ui.label(weak(format!("{tds} touchdowns (red), {} lift-offs (green)", steps.iter().filter(|q| q.events() & 2 != 0).count())));
        if steps.is_empty() {
            return;
        }
        let k = self.step.min(steps.len() - 1);
        let up = starts.iter().rposition(|&s0| s0 <= k).unwrap_or(0);
        let (now, el) = ups.get(up).copied().unwrap_or((0, 0));
        let keys: Vec<&str> = [(16, "FIRE"), (8, "UP"), (4, "DOWN"), (2, "LEFT"), (1, "RIGHT")].iter().filter(|(b, _)| now & b != 0).map(|x| x.1).collect();
        ui.separator();
        ui.label(RichText::new(format!("Step {} (update {up}: {} frames, controls {})", k + 1, el, if keys.is_empty() { "none".to_string() } else { keys.join("+") })).strong());
        egui::Grid::new("flight-state").num_columns(2).striped(true).show(ui, |ui| {
            for (n, v) in steps[k].fields() {
                ui.label(n);
                ui.label(RichText::new(v).monospace());
                ui.end_row();
            }
        });
        let bytes = rec.to_bytes();
        self.export_ui(ui, || format!("; {} ({} bytes: replay.asm's format)\n        db {}\n", st.name, bytes.len(), bytes.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", ")), "The recording's bytes, as rec_play reads them");
    }

    // -----------------------------------------------------------------
    // panel

    fn panel_view(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, st: &StubItem, pn: &Panel) {
        let avail = ui.available_rect_before_wrap();
        let (rect, resp) = ui.allocate_exact_size(avail.size(), Sense::click_and_drag());
        cv.rect = rect;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let z = ((rect.width() - 24.0) / 256.0).min((rect.height() - 24.0) / 192.0).floor().max(1.0);
        let scr = Rect::from_center_size(rect.center(), vec2(256.0 * z, 192.0 * z));
        p.rect_filled(scr, 0.0, Color32::BLACK);
        if self.sweep {
            let t = ui.input(|i| i.time);
            self.sample = (t / 4.0).fract();
            ui.ctx().request_repaint();
        }
        let preview = self.panel_preview(ui.ctx(), s, st, pn);
        if let Some(Ok(tex)) = &preview {
            p.image(tex.id(), scr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let cell = |c: f32, r: f32| pos2(scr.min.x + c * 8.0 * z, scr.min.y + r * 8.0 * z);
        // the view (rows 0-15) as the game has it, faint; the cell grid
        p.rect_filled(Rect::from_min_max(cell(0.0, 0.0), cell(32.0, 8.0)), 0.0, Color32::from_rgb(0, 120, 120));
        p.rect_filled(Rect::from_min_max(cell(0.0, 8.0), cell(32.0, 16.0)), 0.0, Color32::from_rgb(0, 0, 120));
        p.text(cell(16.0, 8.0), Align2::CENTER_CENTER, "the view (rows 0-15)", FontId::proportional(6.0 * z), Color32::from_rgba_unmultiplied(255, 255, 255, 120));
        let grid = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22));
        for c in 0..=32 {
            p.line_segment([cell(c as f32, 0.0), cell(c as f32, 24.0)], grid);
        }
        for r in 0..=24 {
            p.line_segment([cell(0.0, r as f32), cell(32.0, r as f32)], grid);
        }
        let font = FontId::monospace(7.5 * z);
        let z80 = matches!(preview, Some(Ok(_)));
        if let Some(Err(e)) = &preview {
            p.text(scr.left_bottom() + vec2(0.0, 4.0), Align2::LEFT_TOP, format!("No Z80 preview ({e}): sample pictures"), FontId::proportional(11.0), theme::WARN);
        }
        for (i, inst) in pn.insts.iter().enumerate() {
            let r = Rect::from_min_max(cell(inst.col as f32, inst.row as f32), cell((inst.col + inst.width) as f32, inst.row as f32 + 1.0));
            match inst.show.as_str() {
                _ if z80 => {}
                "bar" => {
                    p.rect_filled(r, 0.0, paper(inst.off));
                    let lit = (inst.width as f32 * 0.6).round();
                    p.rect_filled(Rect::from_min_max(r.min, cell(inst.col as f32 + lit, inst.row as f32 + 1.0)), 0.0, paper(inst.ink));
                }
                "light" => {
                    p.rect_filled(r, 0.0, paper(inst.ink));
                    p.text(r.center(), Align2::CENTER_CENTER, "STALL".chars().take(inst.width as usize).collect::<String>(), font.clone(), ink(inst.ink));
                }
                "tape" => {
                    let t: String = "...:...N...:...E".chars().skip(4).take(inst.width as usize).collect();
                    p.text(r.left_center(), Align2::LEFT_CENTER, t, font.clone(), ink(inst.ink));
                }
                _ => {
                    let sample = ["123", "0456", "270", "00000"];
                    let t: String = format!("{:0>w$}", sample[i % 4], w = inst.width as usize).chars().take(inst.width as usize).collect();
                    p.text(r.left_center(), Align2::LEFT_CENTER, t, font.clone(), ink(inst.ink));
                }
            }
            let on = i == self.inst;
            p.rect_stroke(r, 0.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on { theme::WARN } else { theme::ACCENT_TEXT }), StrokeKind::Outside);
            p.text(r.left_bottom() + vec2(0.0, 1.0), Align2::LEFT_TOP, &inst.name, FontId::proportional(10.0), theme::TEXT_WEAK);
        }
        let at = |h: Pos2| (((h.x - scr.min.x) / (8.0 * z)).floor() as i32, ((h.y - scr.min.y) / (8.0 * z)).floor() as i32);
        if (resp.clicked() || resp.drag_started())
            && let Some(h) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos())
        {
            let (c, r) = at(h);
            if let Some(i) = pn.insts.iter().position(|q| q.row as i32 == r && c >= q.col as i32 && c < (q.col + q.width) as i32) {
                self.inst = i;
                self.drag = resp.drag_started().then_some((c as f64, r as f64));
            }
        }
        if let Some((c0, r0)) = self.drag
            && let Some(h) = resp.interact_pointer_pos()
            && let Some(q) = pn.insts.get(self.inst)
        {
            let (c, r) = at(h);
            let (dc, dr) = (c - c0 as i32, r - r0 as i32);
            let nc = (q.col as i32 + dc).clamp(0, 32 - q.width as i32);
            let nr = (q.row as i32 + dr).clamp(0, 23);
            p.rect_stroke(Rect::from_min_max(cell(nc as f32, nr as f32), cell((nc + q.width as i32) as f32, nr as f32 + 1.0)), 0.0, Stroke::new(2.0, theme::WARN), StrokeKind::Outside);
            if resp.drag_stopped() {
                self.drag = None;
                if dc != 0 || dr != 0 {
                    let mut p2 = pn.clone();
                    p2.insts[self.inst].col = nc as u8;
                    p2.insts[self.inst].row = nr as u8;
                    put(s, &format!("Move {}", q.name), st, keep(st, "inst", p2.to_lines()));
                }
            }
        }
    }

    fn panel_props(&mut self, ui: &mut egui::Ui, s: &mut Session, st: &StubItem, pn: &Panel) {
        ui.label(RichText::new(format!("Panel: {} ({} pn_inst records, 10 bytes each)", st.name, pn.insts.len())).strong());
        let (changed_t, still_t) = pn.cost();
        ui.label(weak(format!("An update: {changed_t} T with every instrument changed, {still_t} T with none (panel.asm's ;@ cost lines; each screen of the 128K draws its own once)")));
        ui.horizontal_wrapped(|ui| {
            for (i, q) in pn.insts.iter().enumerate() {
                if ui.selectable_label(i == self.inst, &q.name).clicked() {
                    self.inst = i;
                }
            }
        });
        if let Some(q) = pn.insts.get(self.inst) {
            let mut p2 = pn.clone();
            let mut changed = false;
            let qq = &mut p2.insts[self.inst];
            ui.label(RichText::new(format!("{} ({}): {} T changed, {} T unchanged", q.name, q.show, q.cost().0, q.cost().1)).strong());
            egui::Grid::new("flight-inst").num_columns(2).show(ui, |ui| {
                for (lbl, v, hex, tip) in [
                    ("kind", &mut qq.kind, false, "0 (the routine is the call: pn_digits, pn_bar, pn_light, pn_tape)"),
                    ("col", &mut qq.col, false, "the first cell's column (0-31)"),
                    ("row", &mut qq.row, false, "the row (0-23)"),
                    ("width", &mut qq.width, false, "cells"),
                    ("ink", &mut qq.ink, true, "the lit colour (an attribute)"),
                    ("off", &mut qq.off, true, "the unlit colour (bars)"),
                ] {
                    ui.label(lbl);
                    let mut x = *v as u32;
                    let d = egui::DragValue::new(&mut x).range(0..=255);
                    if ui.add(if hex { d.hexadecimal(2, false, true) } else { d }).on_hover_text(tip).changed() {
                        *v = x as u8;
                        changed = true;
                    }
                    ui.end_row();
                }
            });
            if changed {
                put(s, &format!("{}: pn_inst", q.name), st, keep(st, "inst", p2.to_lines()));
            }
        }
        for c in pn.checks() {
            ui.label(theme::status_text(Status::Warn, c));
        }
        ui.separator();
        ui.label(RichText::new("Preview: the Kit's pn_ routines on a Z80").strong()).on_hover_text("panel.asm itself draws the picture (ferrite_games::flight::panel_screen); the game's frame has the same bytes in the instruments' cells (skerry_bas.rs)");
        ui.horizontal(|ui| {
            ui.label("Sample");
            ui.add_enabled(!self.sweep, egui::Slider::new(&mut self.sample, 0.0..=1.0).show_value(false)).on_hover_text("Each instrument's value, across its range");
            ui.toggle_value(&mut self.sweep, "Sweep").on_hover_text("Sweep the values (4 s a sweep)");
        });
        let vals = flight::sweep_values(pn, self.sample);
        ui.label(weak(pn.insts.iter().zip(&vals).map(|(i, v)| format!("{} {v}", i.name)).collect::<Vec<_>>().join(", ")));
        if panel_extras(st).0.is_none() {
            ui.label(weak("Add a `glyphs PATH` line (the game's glyph planes, relative to this file) and a `strip TEXT` line (the tape's) for the Z80 preview."));
        }
        let pc = pn.clone();
        self.export_ui(ui, move || pc.to_asm(), "gen/panel.asm: the pn_inst records");
    }
}

/// One tuner curve: the Z80's and the f64 model's lines in a box.
fn plot(p: &egui::Painter, r: Rect, cu: &Curve) {
    p.rect_filled(r, 2.0, Color32::from_rgb(28, 30, 36));
    p.rect_stroke(r, 2.0, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
    let title = format!("{}: Z80 {:.2}, f64 {:.2} {} ({:.2} % apart)", cu.name, cu.figure.0, cu.figure.1, cu.unit, cu.error());
    p.text(r.left_top() + vec2(6.0, 4.0), Align2::LEFT_TOP, title, FontId::proportional(12.0), theme::TEXT_STRONG);
    p.text(r.left_top() + vec2(6.0, 20.0), Align2::LEFT_TOP, cu.what, FontId::proportional(10.0), theme::TEXT_WEAK);
    let area = Rect::from_min_max(r.min + vec2(40.0, 38.0), r.max - vec2(8.0, 20.0));
    let all = cu.z80.iter().chain(&cu.f64);
    let (mut t1, mut v0, mut v1) = (0.0f64, f64::MAX, f64::MIN);
    for &(t, v) in all {
        t1 = t1.max(t);
        v0 = v0.min(v);
        v1 = v1.max(v);
    }
    if v1 - v0 < 1e-6 {
        v1 = v0 + 1.0;
    }
    let pad = (v1 - v0) * 0.08;
    let (v0, v1) = (v0 - pad, v1 + pad);
    let to = |t: f64, v: f64| pos2(area.min.x + (t / t1.max(1e-6)) as f32 * area.width(), area.max.y - ((v - v0) / (v1 - v0)) as f32 * area.height());
    let axis = Stroke::new(1.0, theme::LINE);
    p.line_segment([area.left_bottom(), area.right_bottom()], axis);
    p.line_segment([area.left_bottom(), area.left_top()], axis);
    p.text(area.left_top() - vec2(4.0, 0.0), Align2::RIGHT_TOP, format!("{v1:.0}"), FontId::monospace(9.0), theme::TEXT_WEAK);
    p.text(area.left_bottom() - vec2(4.0, 0.0), Align2::RIGHT_BOTTOM, format!("{v0:.0}"), FontId::monospace(9.0), theme::TEXT_WEAK);
    p.text(area.right_bottom() + vec2(0.0, 3.0), Align2::RIGHT_TOP, format!("{t1:.0} s"), FontId::monospace(9.0), theme::TEXT_WEAK);
    for (pts, col, name, dy) in [(&cu.f64, theme::ORANGE, "f64 model", 0.0), (&cu.z80, theme::SKY, "Z80 (fl_step)", 12.0)] {
        let line: Vec<Pos2> = pts.iter().map(|&(t, v)| to(t, v)).collect();
        p.add(egui::Shape::line(line, Stroke::new(if dy > 0.0 { 1.5 } else { 3.0 }, col)));
        p.text(area.right_top() + vec2(-4.0, 2.0 + dy), Align2::RIGHT_TOP, name, FontId::proportional(10.0), col);
    }
}

impl Plugin for Flight {
    fn name(&self) -> &'static str {
        "Flight"
    }

    fn edits(&self, kind: Kind) -> bool {
        kind == Kind::Flight
    }

    fn own_view(&self, s: &Session) -> bool {
        selected(s).is_some()
    }

    fn properties(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some((st, what)) = selected(s) else { return };
        self.fix(&st);
        // the file's flight items: one editor each
        ui.horizontal_wrapped(|ui| {
            for (name, w) in flight::items(&s.doc) {
                let tool = match w {
                    What::World => "world editor",
                    What::Craft => "aircraft tuner",
                    What::Rec => "flight recorder",
                    What::Panel => "panel layout",
                };
                if ui.selectable_label(name == st.name, format!("{name} ({tool})")).clicked() {
                    s.select(&name);
                }
            }
        });
        ui.separator();
        let r = match what {
            What::World => World::from_lines(&st.lines).map(|w| self.world_props(ui, s, &st, &w)),
            What::Craft => Craft::from_lines(&st.lines).map(|c| self.tuner_props(ui, s, &st, &c)),
            What::Rec => Recording::from_lines(&st.lines).map(|r| self.recorder_props(ui, s, &st, &r)),
            What::Panel => Panel::from_lines(&st.lines).map(|p| self.panel_props(ui, s, &st, &p)),
        };
        if let Err(e) = r {
            ui.label(theme::status_text(Status::Error, e));
        }
    }

    fn central(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState) -> bool {
        let Some((st, what)) = selected(s) else { return false };
        self.fix(&st);
        let title = match what {
            What::World => "World editor: click a record, drag to move it (a selected polygon's vertices alone)",
            What::Craft => "Aircraft tuner: the Kit's fl_step on a Z80 (blue) against the f64 model (orange)",
            What::Rec => "Flight recorder: the recording replayed through the Kit; click a point for its step",
            What::Panel => "Panel layout: the pn_inst records on the 32 x 24 cells; drag to move one",
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{} {}", what.word(), st.name)).strong());
            ui.label(weak(title));
        });
        if what == What::Rec {
            self.timeline(ui, s);
        }
        let r = match what {
            What::World => World::from_lines(&st.lines).map(|w| self.world_view(ui, s, cv, &st, &w)),
            What::Craft => Craft::from_lines(&st.lines).map(|c| self.tuner_view(ui, cv, &c)),
            What::Rec => Recording::from_lines(&st.lines).map(|r| self.recorder_view(ui, s, cv, &st, &r)),
            What::Panel => Panel::from_lines(&st.lines).map(|p| self.panel_view(ui, s, cv, &st, &p)),
        };
        if let Err(e) = r {
            ui.label(theme::status_text(Status::Error, e));
        }
        true
    }

    fn timeline(&mut self, ui: &mut egui::Ui, s: &mut Session) -> bool {
        let Some((st, What::Rec)) = selected(s) else { return false };
        let Ok(rec) = Recording::from_lines(&st.lines) else { return false };
        let Some((steps, _, _)) = self.replay_for(s, &st, &rec) else { return false };
        if steps.is_empty() {
            return false;
        }
        ui.horizontal(|ui| {
            ui.label("Step");
            let mut k = self.step.min(steps.len() - 1);
            ui.add(egui::Slider::new(&mut k, 0..=steps.len() - 1).show_value(true)).on_hover_text("The physics step shown (25 a second)");
            self.step = k;
            ui.label(weak(format!("{:.2} s of {:.2} s", (k + 1) as f32 / 25.0, steps.len() as f32 / 25.0)));
            for (lbl, d) in [("-25", -25i64), ("-1", -1), ("+1", 1), ("+25", 25)] {
                if ui.button(lbl).clicked() {
                    self.step = (self.step as i64 + d).clamp(0, steps.len() as i64 - 1) as usize;
                }
            }
        });
        true
    }

    fn cost_bar(&mut self, ui: &mut egui::Ui, s: &Session) -> bool {
        let Some((st, what)) = selected(s) else { return false };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}:", st.name)).strong());
            match what {
                What::World => {
                    if let Ok(w) = World::from_lines(&st.lines) {
                        let polys: usize = w.groups.iter().filter(|g| matches!(g.recs, Recs::Poly(_))).map(|g| g.recs.len()).sum();
                        ui.label(format!("{} bytes of records; {polys} ground polygons (wd_ground: 1.8 kT culled, ~25-60 kT near, FLIGHT.md §4.11)", w.to_bytes().len()));
                    }
                }
                What::Craft => {
                    ui.label("fl_step 14-18 kT a step (25 a second); fl_run carries odd frames");
                }
                What::Rec => {
                    if let Ok(r) = Recording::from_lines(&st.lines) {
                        ui.label(format!("{} bytes; {} updates", r.to_bytes().len(), r.updates().len()));
                    }
                }
                What::Panel => {
                    if let Ok(p) = Panel::from_lines(&st.lines) {
                        let (a, b) = p.cost();
                        ui.label(format!("{a} T an update with every instrument changed, {b} T with none: {:.1} % of the 12.5 fps budget at most", a as f32 * 100.0 / (4.0 * 70_908.0)));
                    }
                }
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> zx_assets::model::Document {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/skerry/gfx/skerry.zxa")).unwrap();
        zx_assets::text::parse(&text).unwrap()
    }

    #[test]
    fn the_skerry_file_has_the_four_flight_items() {
        let d = doc();
        let mut w: Vec<What> = flight::items(&d).into_iter().map(|x| x.1).collect();
        w.sort_by_key(|x| x.word());
        assert_eq!(w, [What::Craft, What::Panel, What::Rec, What::World]);
    }

    #[test]
    fn picking_and_moving_world_records() {
        let d = doc();
        let w = World::from_lines(&flight::stub(&d, "skerry").unwrap().lines).unwrap();
        // Ness's centre is in its island (group 0, record 0) and its strip
        // (group 2): the smaller, the strip, is picked
        let (g, r, v) = pick(&w, None, 8000.0, 8000.0, 20.0).unwrap();
        assert_eq!((w.groups[g].name.as_str(), r, v), ("strips", 0, None));
        // the open sea: nothing
        assert!(pick(&w, None, 5000.0, 5000.0, 20.0).is_none());
        // a landmark's foot (the lighthouse)
        let (g, _, _) = pick(&w, None, 7750.0, 8150.0, 20.0).unwrap();
        assert_eq!(w.groups[g].name, "posts");
        // a vertex of the selected island; moved alone
        let isle = &w.groups[0];
        let Recs::Poly(v) = &isle.recs else { panic!() };
        let (x, y) = v[0].xy[1];
        let p = pick(&w, Some((0, 0)), x as f64 + 3.0, y as f64, 20.0).unwrap();
        assert_eq!(p, (0, 0, Some(1)));
        let mut w2 = w.clone();
        move_rec(&mut w2, p, 25, -10);
        let Recs::Poly(v2) = &w2.groups[0].recs else { panic!() };
        assert_eq!(v2[0].xy[1], (x + 25, y - 10));
        assert_eq!(v2[0].xy[0], v[0].xy[0]);
    }
}
