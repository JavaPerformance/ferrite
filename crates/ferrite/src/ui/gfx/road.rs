//! K10: the road course editor, a plugin of the graphics studio for
//! `road NAME course` items (Kit 10's courses, docs/kit2/ROAD.md). The
//! model is `ferrite_games::course` (the records games/kit/road.asm
//! walks, byte for byte); this is its egui face:
//!
//! * Properties: the checks, the segment list (curve, hill, length,
//!   width, tunnel, the fork's step, objects; the fork's jumps and
//!   labels), the selected segment's fields, insert and delete, and
//!   Export (the asm records, as gen/course.asm).
//! * The view: the plan from above (the curves' turn; the other road at
//!   a fork beside it), the side profile (both branches' heights, the
//!   tunnels, the water line), and the live preview: the view at the
//!   selected slot as the Kit's own road_ draws it on a flat Z80 (with
//!   the game's patterns, panorama and colours), with its cost.
//!
//! Click the plan or the profile to pick a slot (and its segment).

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, pos2, vec2};
use ferrite_games::course::{self, Course, Rec, Step};
use zx_assets::Op;
use zx_assets::model::{Item, Kind, StubItem};

use super::canvas::CanvasState;
use super::{Plugin, Session};
use crate::ui::studio::hash_of;
use crate::ui::theme::{self, Status};

fn weak(t: impl Into<String>) -> RichText {
    RichText::new(t.into()).small().color(theme::TEXT_WEAK)
}

const BRANCH: [Color32; 2] = [Color32::from_rgb(90, 170, 255), Color32::from_rgb(255, 170, 60)];
const TUNNEL: Color32 = Color32::from_rgb(150, 110, 70);
const SEL: Color32 = Color32::from_rgb(255, 255, 120);
const WATER: Color32 = Color32::from_rgba_premultiplied(0, 60, 160, 120);

fn selected(s: &Session) -> Option<StubItem> {
    let n = s.selected.clone()?;
    match s.doc.get(&n)? {
        Item::Stub(st) if st.kind == Kind::Road && st.args.split_whitespace().next() == Some(course::COURSE) => Some(st.clone()),
        _ => None,
    }
}

fn put(s: &mut Session, label: &str, st: &StubItem, c: &Course) -> bool {
    let lines = c.to_lines();
    if lines == st.lines {
        return false;
    }
    s.apply(label, Op::Put { item: Item::Stub(StubItem { lines, ..st.clone() }), at: None })
}

/// A screen's 6,912 bytes as a 256 x 192 picture.
fn screen_image(scr: &[u8]) -> egui::ColorImage {
    let col = |c: u8, br: bool| {
        let v = if br { 255 } else { 205 };
        Color32::from_rgb(if c & 2 != 0 { v } else { 0 }, if c & 4 != 0 { v } else { 0 }, if c & 1 != 0 { v } else { 0 })
    };
    let mut img = egui::ColorImage::new([256, 192], vec![Color32::BLACK; 256 * 192]);
    for y in 0..192usize {
        for cx in 0..32usize {
            let byte = scr[(y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2 | cx];
            let a = scr[6144 + (y >> 3) * 32 + cx];
            for bit in 0..8 {
                let on = byte & (0x80 >> bit) != 0;
                img.pixels[y * 256 + cx * 8 + bit] = col(if on { a & 7 } else { a >> 3 & 7 }, a & 0x40 != 0);
            }
        }
    }
    img
}

/// The walks of both branches, cached by the lines.
#[derive(Default)]
struct Walks {
    key: u64,
    w: [Vec<Step>; 2],
    checks: Vec<String>,
}

pub struct Road {
    item: String,
    /// The record selected.
    sel: usize,
    /// The slot shown (on `alt`'s lap).
    slot: u16,
    alt: u8,
    /// The camera's place across the road (units) and the water.
    x: i8,
    water: i16,
    far: u8,
    walks: Walks,
    tex: Option<(u64, egui::TextureHandle, u64)>,
    err: Option<String>,
    exported: Option<String>,
    /// The list scrolls to the selected record (picked elsewhere).
    scroll: bool,
}

impl Default for Road {
    fn default() -> Road {
        Road { item: String::new(), sel: 0, slot: 0, alt: 0, x: 0, water: -100, far: 16, walks: Walks::default(), tex: None, err: None, exported: None, scroll: false }
    }
}

impl Road {
    fn fix(&mut self, st: &StubItem, c: &Course) {
        if self.item != st.name {
            *self = Road { item: st.name.clone(), ..Default::default() };
        }
        let key = hash_of(&st.lines);
        if self.walks.key != key {
            self.walks = Walks { key, w: [c.walk(0), c.walk(1)], checks: c.checks() };
        }
        self.sel = self.sel.min(c.recs.len().saturating_sub(1));
    }

    fn lap(&self) -> &[Step] {
        &self.walks.w[self.alt as usize]
    }

    /// Select record `rec`: its first slot, on the branch it is on.
    /// (A jump or a label has no slots: the next segment's.)
    fn pick_rec(&mut self, rec: usize) {
        self.sel = rec;
        self.scroll = true;
        let n = self.walks.w[0].iter().chain(&self.walks.w[1]).map(|s| s.rec).max().unwrap_or(0);
        for r in rec..=n {
            for alt in [self.alt, self.alt ^ 1] {
                if let Some(p) = self.walks.w[alt as usize].iter().position(|s| s.rec == r) {
                    self.alt = alt;
                    self.slot = p as u16;
                    return;
                }
            }
        }
    }

    fn pick_slot(&mut self, alt: u8, slot: usize) {
        if let Some(s) = self.walks.w[alt as usize].get(slot) {
            self.alt = alt;
            self.slot = slot as u16;
            self.sel = s.rec;
            self.scroll = true;
        }
    }

    fn preview(&mut self, ctx: &egui::Context, c: &Course) -> Option<(egui::TextureHandle, u64)> {
        let key = hash_of(&(c.to_lines(), self.alt, self.slot, self.x, self.water, self.far));
        if self.tex.as_ref().is_none_or(|t| t.0 != key) {
            match course::preview(c, self.alt, self.slot, self.x, self.water, self.far) {
                Ok((scr, t)) => {
                    self.tex = Some((key, ctx.load_texture("road-preview", screen_image(&scr), egui::TextureOptions::NEAREST), t));
                    self.err = None;
                }
                Err(e) => {
                    self.err = Some(e);
                    return None;
                }
            }
        }
        self.tex.as_ref().map(|t| (t.1.clone(), t.2))
    }

    // -----------------------------------------------------------------
    // properties

    fn list(&mut self, ui: &mut egui::Ui, c: &Course) {
        let on: [Vec<bool>; 2] = std::array::from_fn(|a| {
            let mut v = vec![false; c.recs.len()];
            for s in &self.walks.w[a] {
                v[s.rec] = true;
            }
            v
        });
        egui::ScrollArea::vertical().id_salt("road-segs").max_height(300.0).show(ui, |ui| {
            for (i, r) in c.recs.iter().enumerate() {
                let br = match (on[0].get(i) == Some(&true), on[1].get(i) == Some(&true)) {
                    (true, false) => "1 ",
                    (false, true) => "2 ",
                    _ => "  ",
                };
                let text = match r {
                    Rec::Seg(g) => {
                        let mut t = format!("{i:2} {br}{:3} c{:+3} h{:+2} w{:2}", g.len, g.curve, g.slope, g.hw);
                        if g.tunnel() {
                            t += " tunnel";
                        }
                        if g.noline() {
                            t += " noline";
                        }
                        if g.fork_step() != 0 {
                            t += &format!(" fork{:+}", g.fork_step());
                        }
                        match g.obj {
                            1 => t += " poles",
                            2 => t += " box",
                            0 => {}
                            n => t += &format!(" obj{n}"),
                        }
                        t
                    }
                    Rec::Jump { alt: false, to } => format!("{i:2} {br}jump to {to}"),
                    Rec::Jump { alt: true, to } => format!("{i:2} {br}fork: 2nd to {to}"),
                    Rec::Label(n) => format!("{i:2}   {n}:"),
                    Rec::End => format!("{i:2}   end (the lap)"),
                };
                let resp = ui.selectable_label(i == self.sel, RichText::new(text).monospace().size(11.0));
                if resp.clicked() {
                    self.pick_rec(i);
                }
                if i == self.sel && self.scroll {
                    resp.scroll_to_me(Some(egui::Align::Center));
                    self.scroll = false;
                }
            }
        });
    }

    fn seg_fields(&mut self, ui: &mut egui::Ui, s: &mut Session, st: &StubItem, c: &Course) {
        let Some(&Rec::Seg(g0)) = c.recs.get(self.sel) else {
            if let Some(r) = c.recs.get(self.sel) {
                ui.label(weak(match r {
                    Rec::Jump { alt: true, .. } => "The fork: the walker keeps its state here (road_refork); the first branch goes on, the second jumps.",
                    Rec::Jump { .. } => "A jump: the first branch's end, to where the branches join.",
                    Rec::Label(_) => "A label: where a jump lands.",
                    _ => "The end: the walker starts the course again (the lap).",
                }));
            }
            return;
        };
        let mut g = g0;
        egui::Grid::new("road-seg").num_columns(2).spacing([8.0, 3.0]).show(ui, |ui| {
            let num = |ui: &mut egui::Ui, name: &str, v: &mut i32, lo: i32, hi: i32, tip: &str| {
                ui.label(name).on_hover_text(tip);
                ui.add(egui::DragValue::new(v).range(lo..=hi));
                ui.end_row();
            };
            let mut len = g.len as i32;
            num(ui, "Length", &mut len, 1, 255, "Slots of 4 m");
            let mut curve = g.curve as i32;
            num(ui, "Curve", &mut curve, -16, 16, "The bend: the road's sideways slope's change a slot");
            let mut slope = g.slope as i32;
            num(ui, "Hill", &mut slope, -8, 8, "The climb's change a slot (undo every climb so the lap closes)");
            let mut hw = g.hw as i32;
            num(ui, "Half width", &mut hw, 8, 80, "Units of 1/8 m");
            let mut fork = g.fork_step() as i32;
            num(ui, "Fork step", &mut fork, -8, 7, "The other road's offset change a slot (units of 4: 2 m)");
            let mut obj = g.obj as i32;
            num(ui, "Object", &mut obj, 0, 2, "0 none, 1 marker poles, 2 the post box");
            let mut objx = g.objx as i32;
            num(ui, "Object x", &mut objx, -127, 127, "Its place across the road (units)");
            let mut gap = g.gap as i32;
            num(ui, "Object gap", &mut gap, 0, 64, "Slots between objects (0: none)");
            g.len = len as u8;
            g.curve = curve as i8;
            g.slope = slope as i8;
            g.hw = hw as u8;
            g.set_fork_step(fork as i8);
            g.obj = obj as u8;
            g.objx = objx as i8;
            g.gap = gap as u8;
            ui.label("Tunnel");
            let mut t = g.tunnel();
            ui.checkbox(&mut t, "a roof (ROAD_TUNNEL)");
            g.set_flag(1, t);
            ui.end_row();
            ui.label("Centre line");
            let mut n = !g.noline();
            ui.checkbox(&mut n, "drawn");
            g.set_flag(2, !n);
            ui.end_row();
        });
        if g != g0 {
            let mut d = c.clone();
            d.recs[self.sel] = Rec::Seg(g);
            put(s, &format!("Segment {}", self.sel), st, &d);
        }
        ui.horizontal(|ui| {
            if ui.button("Insert after").on_hover_text("A copy of this segment after it").clicked() {
                let mut d = c.clone();
                d.recs.insert(self.sel + 1, Rec::Seg(g));
                if put(s, "Insert a segment", st, &d) {
                    self.sel += 1;
                }
            }
            if ui.button("Delete").clicked() {
                let mut d = c.clone();
                d.recs.remove(self.sel);
                put(s, "Delete a segment", st, &d);
            }
        });
        let b = g.to_bytes();
        ui.label(weak(format!("bytes: {}", b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" "))));
    }

    fn export(&mut self, s: &mut Session, st: &StubItem, c: &Course) {
        let asm = c.to_asm(&course::label_of(st));
        let dir = s.path.as_ref().and_then(|p| p.parent()).map(|d| if d.ends_with("gfx") { d.parent().unwrap_or(d).to_path_buf() } else { d.to_path_buf() });
        let Some(dir) = dir else {
            s.note(Status::Error, "Save the file first: the export goes beside it, in gen/");
            return;
        };
        let p = dir.join("gen/course.asm");
        let r = std::fs::create_dir_all(dir.join("gen")).and_then(|_| std::fs::write(&p, &asm));
        match r {
            Ok(()) => {
                let n = c.to_bytes(0).map(|b| b.len()).unwrap_or(0);
                s.note(Status::Ok, format!("Exported {n} bytes of records to gen/course.asm"));
                self.exported = Some(asm);
            }
            Err(e) => s.note(Status::Error, format!("{}: {e}", p.display())),
        }
    }

    // -----------------------------------------------------------------
    // the view

    fn plan(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let resp = ui.allocate_rect(rect, Sense::click());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4.0, theme::BG_FIELD);
        p.text(rect.left_top() + vec2(6.0, 4.0), Align2::LEFT_TOP, "Plan (the curves' turn; the other road beside at a fork, its offset x3)", FontId::proportional(10.0), theme::TEXT_WEAK);
        let w0 = &self.walks.w[0];
        if w0.is_empty() {
            return;
        }
        // the other road: perpendicular to the first branch, at its fork
        let side = |k: usize| -> (f64, f64) {
            let s = &w0[k];
            let n = &w0[(k + 1).min(w0.len() - 1)];
            let (dx, dy) = (n.x - s.x, n.y - s.y);
            let l = (dx * dx + dy * dy).sqrt().max(1e-6);
            let off = s.slot.fork as f64 * 4.0 / 8.0 * 3.0;
            (s.x + dy / l * off, s.y - dx / l * off)
        };
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for k in 0..w0.len() {
            for (x, y) in [(w0[k].x, w0[k].y), side(k)] {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
        let inner = rect.shrink2(vec2(14.0, 18.0));
        let sc = (inner.width() as f64 / (x1 - x0).max(1.0)).min(inner.height() as f64 / (y1 - y0).max(1.0));
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let to = |x: f64, y: f64| pos2(inner.center().x + ((x - cx) * sc) as f32, inner.center().y - ((y - cy) * sc) as f32);
        // the other branch: the first branch's slots with a fork, offset
        let alt_of: Vec<Option<usize>> = (0..w0.len()).map(|k| (w0[k].slot.fork != 0).then_some(k)).collect();
        for k in 1..w0.len() {
            let a = to(w0[k - 1].x, w0[k - 1].y);
            let b = to(w0[k].x, w0[k].y);
            let col = if w0[k].slot.flags & 1 != 0 { TUNNEL } else { BRANCH[0] };
            let wd = if w0[k].rec == self.sel && self.alt == 0 { 4.0 } else { 2.0 };
            p.line_segment([a, b], Stroke::new(wd, if wd > 3.0 { SEL } else { col }));
            if alt_of[k].is_some() && alt_of[k - 1].is_some() {
                let (ax, ay) = side(k - 1);
                let (bx, by) = side(k);
                p.line_segment([to(ax, ay), to(bx, by)], Stroke::new(if self.alt == 1 { 3.0 } else { 1.5 }, BRANCH[1]));
            }
            if w0[k].slot.obj == 2 {
                p.circle_filled(b, 4.0, Color32::from_rgb(230, 60, 60));
            }
        }
        // the camera
        let at = (self.slot as usize).min(self.lap().len().saturating_sub(1));
        let cam = if self.alt == 0 || w0.get(at).is_none_or(|s| s.slot.fork == 0) { w0.get(at).map(|s| (s.x, s.y)) } else { Some(side(at)) };
        if let Some((x, y)) = cam {
            p.circle_stroke(to(x, y), 6.0, Stroke::new(2.0, Color32::WHITE));
        }
        p.circle_filled(to(w0[0].x, w0[0].y), 3.0, Color32::WHITE);
        if resp.clicked()
            && let Some(m) = resp.interact_pointer_pos()
        {
            let mut best = (f32::MAX, 0u8, 0usize);
            for k in 0..w0.len() {
                let d = to(w0[k].x, w0[k].y).distance(m);
                if d < best.0 {
                    best = (d, 0, k);
                }
                if w0[k].slot.fork != 0 {
                    let (x, y) = side(k);
                    let d = to(x, y).distance(m);
                    if d < best.0 {
                        best = (d, 1, k);
                    }
                }
            }
            // (on the second branch: its lap's slot at the same distance)
            let k = best.2.min(self.walks.w[best.1 as usize].len().saturating_sub(1));
            self.pick_slot(best.1, k);
        }
    }

    fn profile(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let resp = ui.allocate_rect(rect, Sense::click());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4.0, theme::BG_FIELD);
        p.text(rect.left_top() + vec2(6.0, 4.0), Align2::LEFT_TOP, "Profile: height by slot (first branch blue, second orange; tunnels brown; the water line)", FontId::proportional(10.0), theme::TEXT_WEAK);
        let n = self.walks.w[0].len().max(self.walks.w[1].len()).max(1);
        let (mut lo, mut hi) = (self.water.min(-20) as f32, 20.0f32);
        for w in &self.walks.w {
            for s in w {
                lo = lo.min(s.slot.h as f32);
                hi = hi.max(s.slot.h as f32);
            }
        }
        let inner = Rect::from_min_max(rect.min + vec2(34.0, 20.0), rect.max - vec2(8.0, 14.0));
        let tx = |k: usize| inner.left() + k as f32 * inner.width() / n as f32;
        let ty = |h: f32| inner.bottom() - (h - lo) / (hi - lo).max(1.0) * inner.height();
        // the water, and 0
        p.rect_filled(Rect::from_min_max(pos2(inner.left(), ty(self.water as f32)), inner.right_bottom()), 0.0, WATER);
        p.text(pos2(inner.left() - 4.0, ty(self.water as f32)), Align2::RIGHT_CENTER, format!("{}", self.water), FontId::monospace(9.0), theme::TEXT_WEAK);
        p.line_segment([pos2(inner.left(), ty(0.0)), pos2(inner.right(), ty(0.0))], Stroke::new(1.0, Color32::from_gray(90)));
        p.text(pos2(inner.left() - 4.0, ty(0.0)), Align2::RIGHT_CENTER, "0", FontId::monospace(9.0), theme::TEXT_WEAK);
        p.text(pos2(inner.left() - 4.0, ty(hi)), Align2::RIGHT_CENTER, format!("{hi:.0}"), FontId::monospace(9.0), theme::TEXT_WEAK);
        for alt in [1usize, 0] {
            let w = &self.walks.w[alt];
            let line: Vec<Pos2> = (0..w.len()).map(|k| pos2(tx(k), ty(w[k].slot.h as f32))).collect();
            p.add(egui::Shape::line(line.clone(), Stroke::new(2.0, BRANCH[alt])));
            if self.alt as usize == alt {
                let sel: Vec<Pos2> = (0..w.len()).filter(|&k| w[k].rec == self.sel).map(|k| line[k]).collect();
                p.add(egui::Shape::line(sel, Stroke::new(4.0, SEL)));
            }
            for k in 0..w.len() {
                if w[k].slot.flags & 1 != 0 {
                    p.line_segment([line[k] - vec2(0.0, 10.0), line[k] - vec2(0.0, 4.0)], Stroke::new(3.0, TUNNEL));
                }
            }
        }
        let x = tx(self.slot as usize);
        p.line_segment([pos2(x, inner.top()), pos2(x, inner.bottom())], Stroke::new(1.0, Color32::WHITE));
        p.text(pos2(x + 3.0, inner.bottom() + 1.0), Align2::LEFT_TOP, format!("slot {}", self.slot), FontId::monospace(9.0), Color32::WHITE);
        if resp.clicked()
            && let Some(m) = resp.interact_pointer_pos()
        {
            let k = (((m.x - inner.left()) / inner.width() * n as f32).max(0.0) as usize).min(n - 1);
            // the branch nearer the click
            let d = |a: usize| self.walks.w[a].get(k).map(|s| (ty(s.slot.h as f32) - m.y).abs()).unwrap_or(f32::MAX);
            let alt = if d(1) + 2.0 < d(0) { 1 } else { 0 };
            self.pick_slot(alt, k.min(self.walks.w[alt as usize].len().saturating_sub(1)));
        }
    }

    fn view(&mut self, ui: &mut egui::Ui, cv: &mut CanvasState, c: &Course) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Branch");
            for (a, n) in [(0u8, "first"), (1, "second (the jump's)")] {
                if ui.selectable_label(self.alt == a, n).clicked() && self.alt != a {
                    let k = self.slot as usize;
                    self.pick_slot(a, k.min(self.walks.w[a as usize].len().saturating_sub(1)));
                }
            }
            ui.separator();
            ui.label("Slot");
            let n = self.lap().len().max(1) as u16 - 1;
            let mut k = self.slot.min(n);
            ui.add(egui::Slider::new(&mut k, 0..=n).show_value(true));
            for (lbl, d) in [("-10", -10i32), ("-1", -1), ("+1", 1), ("+10", 10)] {
                if ui.button(lbl).clicked() {
                    k = (k as i32 + d).clamp(0, n as i32) as u16;
                }
            }
            if k != self.slot {
                self.pick_slot(self.alt, k as usize);
            }
            ui.separator();
            ui.label("Next");
            for (lbl, f) in [("fork", 0u8), ("tunnel", 1), ("post box", 2)] {
                if ui.button(lbl).on_hover_text(format!("The next {lbl} on the course")).clicked() {
                    let n = c.recs.len();
                    let hit = (1..=n).map(|d| (self.sel + d) % n).find(|&k| match (&c.recs[k], f) {
                        (Rec::Jump { alt: true, .. }, 0) => true,
                        (Rec::Seg(g), 1) => g.tunnel(),
                        (Rec::Seg(g), 2) => g.obj == 2,
                        _ => false,
                    });
                    if let Some(k) = hit {
                        self.pick_rec(k);
                    }
                }
            }
            ui.separator();
            ui.label("Across");
            ui.add(egui::DragValue::new(&mut self.x).range(-100..=100));
            ui.label("Water");
            ui.add(egui::DragValue::new(&mut self.water).range(-200..=100));
            ui.label("Far");
            ui.add(egui::DragValue::new(&mut self.far).range(4..=24)).on_hover_text("road_far: the detail ladder's boundaries drawn");
        });
        let avail = ui.available_rect_before_wrap();
        cv.rect = avail;
        let wide = avail.width() >= 900.0;
        let (pw, ph) = if wide {
            let w = (avail.width() * 0.48).min(avail.height() * 4.0 / 3.0).min(768.0);
            (w, w * 0.75)
        } else {
            let w = (avail.width() * 0.55).min(512.0);
            (w, w * 0.75)
        };
        let (plan_r, prof_r, prev_r) = if wide {
            let left = Rect::from_min_max(avail.min, pos2(avail.right() - pw - 10.0, avail.bottom()));
            let ph2 = (left.height() * 0.58).max(120.0);
            (
                Rect::from_min_size(left.min, vec2(left.width(), ph2 - 6.0)),
                Rect::from_min_max(pos2(left.left(), left.top() + ph2), left.max),
                Rect::from_min_size(pos2(avail.right() - pw, avail.top()), vec2(pw, ph)),
            )
        } else {
            let top = avail.top();
            let prof_h = (avail.height() - ph - 8.0).clamp(90.0, 240.0);
            (
                Rect::from_min_size(pos2(avail.left(), top), vec2(avail.width() - pw - 8.0, ph)),
                Rect::from_min_size(pos2(avail.left(), top + ph + 8.0), vec2(avail.width(), prof_h)),
                Rect::from_min_size(pos2(avail.right() - pw, top), vec2(pw, ph)),
            )
        };
        self.plan(ui, plan_r);
        self.profile(ui, prof_r);
        let ctx = ui.ctx().clone();
        let pv = self.preview(&ctx, c);
        let p = ui.painter_at(avail);
        match pv {
            Some((tex, t)) => {
                p.image(tex.id(), prev_r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                let slot = self.lap().get(self.slot as usize).map(|s| s.slot);
                let text = format!(
                    "road_ on a Z80: {t} T{}",
                    slot.map(|s| format!("; height {}, fork {}", s.h, s.fork)).unwrap_or_default()
                );
                p.text(prev_r.left_top() + vec2(4.0, 4.0), Align2::LEFT_TOP, text, FontId::proportional(11.0), Color32::BLACK);
            }
            None => {
                p.text(prev_r.center(), Align2::CENTER_CENTER, self.err.clone().unwrap_or_default(), FontId::proportional(12.0), theme::TEXT_WEAK);
            }
        }
        ui.advance_cursor_after_rect(avail);
    }
}

impl Plugin for Road {
    fn name(&self) -> &'static str {
        "Road"
    }

    fn edits(&self, kind: Kind) -> bool {
        kind == Kind::Road
    }

    fn own_view(&self, s: &Session) -> bool {
        selected(s).is_some()
    }

    fn properties(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(st) = selected(s) else { return };
        let c = match Course::from_lines(&st.lines) {
            Ok(c) => c,
            Err(e) => {
                ui.label(theme::status_text(Status::Error, e));
                return;
            }
        };
        self.fix(&st, &c);
        ui.label(RichText::new("Course").strong());
        if self.walks.checks.is_empty() {
            ui.label(theme::status_text(Status::Ok, "an end; every label jumped to; both branches close"));
        } else {
            for e in self.walks.checks.clone() {
                ui.label(theme::status_text(Status::Warn, e));
            }
        }
        if ui.button("Export").on_hover_text("The records as asm (gen/course.asm), byte for byte").clicked() {
            self.export(s, &st, &c);
        }
        if let Some(a) = &self.exported {
            egui::ScrollArea::vertical().id_salt("road-export").max_height(120.0).show(ui, |ui| {
                ui.label(RichText::new(a.lines().take(40).collect::<Vec<_>>().join("\n")).monospace().size(10.0));
            });
        }
        ui.label(weak("Segments: length (slots), curve, hill, half width (1, 2: only on the fork's first or second branch)"));
        self.list(ui, &c);
        ui.separator();
        self.seg_fields(ui, s, &st, &c);
    }

    fn central(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState) -> bool {
        let Some(st) = selected(s) else { return false };
        let c = match Course::from_lines(&st.lines) {
            Ok(c) => c,
            Err(e) => {
                ui.label(theme::status_text(Status::Error, e));
                return true;
            }
        };
        self.fix(&st, &c);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("road {}", st.name)).strong());
            ui.label(weak("Course editor: click the plan or the profile for a slot; the preview is the Kit's road_ there"));
        });
        self.view(ui, cv, &c);
        true
    }

    fn cost_bar(&mut self, ui: &mut egui::Ui, s: &Session) -> bool {
        let Some(st) = selected(s) else { return false };
        let Ok(c) = Course::from_lines(&st.lines) else { return false };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}:", st.name)).strong());
            let n = c.to_bytes(0).map(|b| b.len()).unwrap_or(0);
            let t = self.tex.as_ref().map(|t| t.2).unwrap_or(0);
            ui.label(format!(
                "{n} bytes of records; a lap of {} slots (first branch), {} (second); the view {t} T of the 128K's 354,540 T an update ({:.0} %)",
                self.walks.w[0].len(),
                self.walks.w[1].len(),
                t as f64 * 100.0 / 354_540.0
            ));
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> zx_assets::model::Document {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/tideway/gfx/tideway.zxa")).unwrap();
        zx_assets::text::parse(&text).unwrap()
    }

    #[test]
    fn the_course_item_picks_and_edits() {
        let d = doc();
        let (name, c) = course::items(&d).pop().unwrap();
        let c = c.unwrap();
        assert_eq!(name, "tideway");
        let mut r = Road::default();
        let st = course::stub(&name, &c, "course");
        r.fix(&st, &c);
        // a record on the second branch only: picking it switches branch
        let k = c.recs.iter().position(|x| *x == Rec::Label("sands".into())).unwrap() + 1;
        r.pick_rec(k);
        assert_eq!((r.alt, r.sel), (1, k));
        let first = r.slot;
        r.pick_slot(0, first as usize);
        assert_eq!(r.alt, 0);
        assert_ne!(r.sel, k, "the first branch's record at that slot");
    }
}
