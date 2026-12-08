//! U5.3d: the cut-out rig view of the animation studio. A rig's parts on
//! their bones, posed on keyframes (the timeline's diamonds); the pose at
//! the playhead is edited bone by bone (a pose there is made or changed,
//! one undo step a drag); in-betweens and whole cycles (walk, run, jump,
//! attack: what the AI's make_inbetweens and make_cycle do); baking to
//! frames (nearest-neighbour rotation and "fix pixels") with the bytes
//! and T-states of baked frames against parts kept apart (K16).

use std::time::Instant;

use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use zx_assets::model::{Item, Kind};
use zx_assets::rig::{self, Pose, Rig};
use zx_assets::Op;

use super::Session;
use super::timeline::{self, KeyRow};
use crate::ui::theme::{self, Status};

pub struct RigView {
    pub rig: Option<String>,
    pub playing: bool,
    t0: Instant,
    t_frames: u32,
    pub frames: usize,
    pub fix: bool,
    tl_zoom: f32,
    between: usize,
}

impl Default for RigView {
    fn default() -> RigView {
        RigView { rig: None, playing: false, t0: Instant::now(), t_frames: 0, frames: 8, fix: true, tl_zoom: 0.0, between: 1 }
    }
}

/// The rig items of a document.
pub fn rigs(s: &Session) -> Vec<Rig> {
    s.doc.items.iter().filter_map(|it| if let Item::Stub(st) = it { (st.kind == Kind::Rig).then(|| Rig::from_stub(st).ok()).flatten() } else { None }).collect()
}

fn put(s: &mut Session, label: &str, r: &Rig, stroke: bool) {
    let op = Op::Put { item: Item::Stub(r.to_stub()), at: None };
    if stroke {
        s.stroke(label, op);
    } else {
        s.apply(label, op);
    }
}

/// Bake a rig into the document: its frames and a looping sequence, one
/// undo step.
pub fn bake_into(s: &mut Session, r: &Rig, n: usize, fix: bool) -> usize {
    let (images, anim, fixed) = rig::bake(r, &format!("{}_cycle", r.name), n, fix);
    let mut ops: Vec<Op> = images.into_iter().map(|i| Op::Put { item: Item::Image(i), at: None }).collect();
    ops.push(Op::Put { item: Item::Anim(anim), at: None });
    s.apply(&format!("Bake {} into {n} frames", r.name), Op::Batch(ops));
    fixed.iter().sum()
}

impl RigView {
    pub fn now(&self) -> u32 {
        if self.playing { self.t_frames + super::anim::ticks_after(25, self.t0.elapsed().as_secs_f64()) } else { self.t_frames }
    }

    pub fn go_to(&mut self, t: u32) {
        self.t_frames = t;
        self.t0 = Instant::now();
    }

    fn the_rig(&mut self, s: &Session) -> Option<Rig> {
        let rs = rigs(s);
        if self.rig.as_deref().is_none_or(|n| !rs.iter().any(|r| r.name == n)) {
            self.rig = rs.first().map(|r| r.name.clone());
        }
        let n = self.rig.clone()?;
        rs.into_iter().find(|r| r.name == n)
    }

    pub fn properties(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        ui.label(RichText::new("Cut-out rigs").strong());
        let names: Vec<String> = rigs(s).into_iter().map(|r| r.name).collect();
        ui.horizontal_wrapped(|ui| {
            for n in &names {
                if ui.selectable_label(self.rig.as_deref() == Some(n.as_str()), n).clicked() {
                    self.rig = Some(n.clone());
                }
            }
        });
        let Some(r) = self.the_rig(s) else {
            ui.label("No rig in this file. A rig is parts (small pictures with pivots) on bones; the AI's make_cycle poses one.");
            return;
        };
        let len = r.length().max(1);
        let t = self.now() % len;
        ui.label(format!("{}: {} parts on {} bones, {} poses, {}", r.name, r.parts.len(), r.bones.len(), r.poses.len(), if r.cycle > 0 { format!("a cycle of {} ticks", r.cycle) } else { format!("{len} ticks") }));
        ui.separator();
        ui.label(RichText::new(format!("The pose at tick {t}")).strong()).on_hover_text("Changing an angle makes (or changes) the pose at the playhead");
        let angles = r.angles_at(t as f64);
        let mut changed = None;
        egui::Grid::new("u53-rig-bones").num_columns(2).striped(true).show(ui, |ui| {
            for (i, b) in r.bones.iter().enumerate() {
                ui.label(&b.name);
                let mut a = angles[i];
                if ui.add(egui::DragValue::new(&mut a).range(-180.0..=180.0).speed(1.0).suffix("°")).changed() {
                    changed = Some((i, a));
                }
                ui.end_row();
            }
        });
        if let Some((i, a)) = changed {
            let mut q = r.clone();
            let bone = r.bones[i].name.clone();
            match q.poses.iter_mut().find(|p| p.t == t) {
                Some(p) => match p.angles.iter_mut().find(|x| x.0 == bone) {
                    Some(x) => x.1 = a.round(),
                    None => p.angles.push((bone.clone(), a.round())),
                },
                None => {
                    let mut angles: Vec<(String, f64)> = r.bones.iter().zip(&angles).map(|(b, v)| (b.name.clone(), v.round())).collect();
                    angles[i].1 = a.round();
                    q.poses.push(Pose { t, angles });
                    q.poses.sort_by_key(|p| p.t);
                }
            }
            put(s, &format!("Pose {bone} at {t}"), &q, true);
        }
        ui.horizontal(|ui| {
            let has = r.poses.iter().any(|p| p.t == t);
            if ui.add_enabled(has, egui::Button::new("✖ Pose")).on_hover_text("Remove the pose at the playhead").on_disabled_hover_text("No pose at the playhead").clicked() {
                let mut q = r.clone();
                q.poses.retain(|p| p.t != t);
                put(s, &format!("Remove the pose at {t}"), &q, false);
            }
            ui.add(egui::DragValue::new(&mut self.between).range(1..=4)).on_hover_text("How many in-betweens");
            let next = r.poses.iter().find(|p| p.t > t).map(|p| p.t);
            let prev = r.poses.iter().rev().find(|p| p.t <= t).map(|p| p.t);
            if ui.add_enabled(prev.is_some() && next.is_some(), egui::Button::new("✨ In-betweens")).on_hover_text("Poses between the one at or before the playhead and the next (make_inbetweens)").clicked() {
                let q = rig::inbetweens(&r, prev.unwrap(), next.unwrap(), self.between);
                put(s, &format!("{} in-betweens", self.between), &q, false);
            }
        });
        ui.menu_button("✨ Make a cycle", |ui| {
            for k in rig::CYCLES {
                if ui.button(k).on_hover_text(format!("Poses for a {k} (make_cycle {k}): bones head, torso, arm_l, arm_r, leg_l, leg_r")).clicked() {
                    match rig::cycle(&r, k) {
                        Ok(q) => put(s, &format!("Cycle: {k}"), &q, false),
                        Err(e) => s.note(Status::Error, e),
                    }
                    ui.close();
                }
            }
        });
        ui.separator();
        ui.label(RichText::new("Bake or keep as parts").strong());
        ui.horizontal(|ui| {
            ui.label("frames");
            ui.add(egui::DragValue::new(&mut self.frames).range(1..=16));
            ui.checkbox(&mut self.fix, "fix pixels").on_hover_text("After the nearest-neighbour rotation: lone pixels off, one-pixel holes filled (review them)");
        });
        let c = rig::cost(&r, self.frames, &s.style);
        egui::Grid::new("u53-rig-cost").num_columns(3).striped(true).show(ui, |ui| {
            ui.label("");
            ui.label("bytes");
            ui.label("T an update");
            ui.end_row();
            ui.label(format!("baked: {} frames {}×{}", c.frames, r.w, r.h));
            ui.label(zx_assets::cost::fmt_bytes(c.baked_bytes));
            ui.label(zx_assets::cost::fmt_thousands(c.baked_t as u64));
            ui.end_row();
            ui.label(format!("parts (K16): {} pictures", c.part_pictures));
            ui.label(zx_assets::cost::fmt_bytes(c.parts_bytes));
            ui.label(zx_assets::cost::fmt_thousands(c.parts_t as u64));
            ui.end_row();
        });
        let better = if c.baked_bytes <= c.parts_bytes { "baked frames: fewer bytes and one blit" } else if c.baked_t <= c.parts_t { "parts save bytes; baked frames draw faster" } else { "parts: fewer bytes" };
        ui.label(theme::status_text(Status::Ok, format!("Here: {better}")));
        if ui.button("🔨 Bake frames").on_hover_text(format!("{} frames and a looping sequence {}_cycle, one undo step", self.frames, r.name)).clicked() {
            let fixed = bake_into(s, &r, self.frames, self.fix);
            s.note(Status::Ok, format!("Baked {} frames ({fixed} pixels fixed)", self.frames));
        }
    }

    pub fn central(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let avail = ui.available_rect_before_wrap();
        let (rect, resp) = ui.allocate_exact_size(avail.size(), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let Some(r) = self.the_rig(s) else { return };
        if self.playing {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(20));
        }
        let len = r.length().max(1);
        let t = self.now() % len;
        // The pose, large, with the pivots.
        let strip_h = 90.0;
        let big = Rect::from_min_max(rect.min + vec2(8.0, 28.0), rect.max - vec2(8.0, strip_h + 16.0));
        let scale = (big.width() / r.w as f32).min(big.height() / r.h as f32).clamp(2.0, 24.0).floor();
        let origin = big.center() - vec2(r.w as f32 * scale / 2.0, r.h as f32 * scale / 2.0);
        let sp = r.draw(t as f64);
        for y in 0..r.h {
            for x in 0..r.w {
                let px = Rect::from_min_size(origin + vec2(x as f32 * scale, y as f32 * scale), vec2(scale, scale));
                if sp.opaque(x, y) {
                    p.rect_filled(px.shrink(0.5), 0.0, if sp.pixel(x, y) { Color32::from_rgb(230, 230, 230) } else { Color32::BLACK });
                } else {
                    p.rect_stroke(px, 0.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(80, 80, 90, 40)), StrokeKind::Inside);
                }
            }
        }
        p.rect_stroke(Rect::from_min_size(origin, vec2(r.w as f32 * scale, r.h as f32 * scale)), 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
        let layout = r.layout(&r.angles_at(t as f64));
        for (b, ((jx, jy), a)) in r.bones.iter().zip(&layout) {
            let c = origin + vec2(*jx as f32 * scale, *jy as f32 * scale);
            p.circle_stroke(c, 5.0, Stroke::new(2.0, theme::ORANGE));
            let (sn, cs) = a.sin_cos();
            p.line_segment([c, c + vec2(-sn as f32, cs as f32) * 3.0 * scale], Stroke::new(1.5, theme::ORANGE));
            p.text(c + vec2(7.0, -7.0), Align2::LEFT_BOTTOM, &b.name, FontId::proportional(12.0), theme::TEXT_BODY);
        }
        p.text(rect.left_top() + vec2(8.0, 8.0), Align2::LEFT_TOP, format!("{} at tick {t} of {len} · pivots (orange) · below: the {} baked frames at 1:1 and ×3", r.name, self.frames), FontId::proportional(13.0), theme::TEXT_BODY);
        // The baked frames.
        let (images, _, fixed) = rig::bake(&r, "f", self.frames, self.fix);
        let mut x = rect.left() + 12.0;
        let y = rect.bottom() - strip_h - 4.0;
        for (k, img) in images.iter().enumerate() {
            let fs = img.flattened();
            for (sc, dx) in [(1.0f32, 0.0f32), (3.0, r.w as f32 + 6.0)] {
                for py in 0..fs.height {
                    for px in 0..fs.width {
                        if fs.opaque(px, py) && fs.pixel(px, py) {
                            p.rect_filled(Rect::from_min_size(pos2(x + dx + px as f32 * sc, y + py as f32 * sc), vec2(sc, sc)), 0.0, theme::SKY);
                        }
                    }
                }
            }
            p.text(pos2(x, y + 3.0 * r.h as f32 + 4.0), Align2::LEFT_TOP, format!("{k}{}", if fixed[k] > 0 { format!(" ({} fixed)", fixed[k]) } else { String::new() }), FontId::proportional(11.0), theme::TEXT_WEAK);
            x += 4.0 * r.w as f32 + 18.0;
            if x > rect.right() - 4.0 * r.w as f32 {
                break;
            }
        }
        let label = format!("Rig {} at tick {t}", r.name);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
    }

    pub fn timeline(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(r) = self.the_rig(s) else {
            ui.label(RichText::new("No rig").color(theme::TEXT_WEAK));
            return;
        };
        let len = r.length().max(1);
        ui.horizontal(|ui| {
            if ui.button(if self.playing { "⏸" } else { "▶" }).on_hover_text("Play the poses at 25 updates a second").clicked() {
                self.t_frames = self.now();
                self.t0 = Instant::now();
                self.playing = !self.playing;
            }
            if ui.button("⏮").clicked() {
                self.go_to(0);
            }
            let mut t = self.now() % len;
            if ui.add(egui::Slider::new(&mut t, 0..=len.saturating_sub(1).max(1)).text("tick")).changed() {
                self.playing = false;
                self.go_to(t);
            }
        });
        let rows = vec![KeyRow { name: "poses".into(), keys: r.poses.iter().map(|p| (p.t, p.t == self.now() % len)).collect() }];
        let tl = timeline::Timeline { id: "u53-rig-tl", spans: &[], rows: &rows, playhead: self.now() % len, duration: len, loop_range: (r.cycle > 0).then_some((0, len)), fps: 25 };
        let mut kev = Vec::new();
        for e in timeline::timeline_keys(ui, &tl, &mut self.tl_zoom, Some(&mut kev)) {
            if let timeline::Event::Scrub(t) = e {
                self.playing = false;
                self.go_to(t);
            }
        }
        for e in kev {
            match e {
                timeline::KeyEvent::Pick(_, k) => {
                    self.playing = false;
                    self.go_to(r.poses[k].t);
                }
                timeline::KeyEvent::Move(_, k, to) => {
                    if !r.poses.iter().any(|p| p.t == to) {
                        let mut q = r.clone();
                        q.poses[k].t = to;
                        q.poses.sort_by_key(|p| p.t);
                        put(s, &format!("Move the pose to {to}"), &q, false);
                    }
                }
                timeline::KeyEvent::Add(_, at) => {
                    let mut q = r.clone();
                    let angles = r.bones.iter().zip(r.angles_at(at as f64)).map(|(b, v)| (b.name.clone(), v.round())).collect();
                    q.poses.push(Pose { t: at, angles });
                    q.poses.sort_by_key(|p| p.t);
                    put(s, &format!("Pose at {at}"), &q, false);
                }
            }
        }
    }
}
