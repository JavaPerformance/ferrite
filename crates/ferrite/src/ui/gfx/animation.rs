//! The Animation editor: the common frame's first plug-in, K3's sprite
//! animation editor (Kit stage K3, PLAN.md §5) moved onto the core. It
//! keeps K3's features:
//!
//! * images: New, Duplicate, Mirror (made at build time), Delete (refused
//!   while shown or mirrored), rename (steps and mirrors follow), size,
//!   pre-shifts 8/4/2, the outline mask, hotspot and hitbox (fit, centre),
//!   the memory each takes;
//! * animations: step lists (show an image for n frames, event, loop,
//!   stop, hide) with reordering, + show, delete, the build's checks;
//! * the 50 fps preview (play, from the start, one frame on, mirrored at
//!   run time), the onion skin, the assembler the build makes.
//!
//! and gains the core's: undo and redo of every change, layers, the
//! Timeline (`,` `.` frames, Enter plays, Insert or Shift+N a new frame), the
//! machine targets, the cost bar, the checks, frames imported from a PNG
//! strip or sheet, and grabbing from the running game.

use std::time::{Duration, Instant};

use egui::{Color32, RichText, Sense, Stroke, pos2, vec2};
use zx_assets::model::{AnimItem, ImageItem, Item, Kind, Layer, MAX_H, MAX_W, RefImage};
use zx_assets::Op;
use zx_gfx::anim::{Geom, Step};

use super::timeline::{self, KeyRow, Span};
use super::{Plugin, Session};
use crate::ui::theme::{self, Status};

const STEP_KINDS: [&str; 5] = ["show", "event", "loop", "stop", "hide"];

pub struct Animation {
    /// The selected animation.
    anim: Option<String>,
    playing: bool,
    /// Preview time: frames at `t0`, and when.
    t_frames: u32,
    t0: Instant,
    mirrored: bool,
    tl_zoom: f32,
    /// A name being typed: (item, text).
    name_edit: Option<(String, String)>,
    import: ImportForm,
    /// A reference picture's path being typed.
    ref_path: String,
    /// The mask and pre-shift strip (U5.1, `pixel::sprite_panel`).
    sprite_tex: [crate::ui::studio::CachedTexture; 2],
}

/// Frames from a PNG: the form.
struct ImportForm {
    base: String,
    fw: usize,
    fh: usize,
    /// 0: every frame in the picture.
    count: usize,
    hold: u8,
    /// The picture this form was set up for.
    for_name: String,
}

impl Default for Animation {
    fn default() -> Animation {
        Animation {
            anim: None,
            playing: true,
            t_frames: 0,
            t0: Instant::now(),
            mirrored: false,
            tl_zoom: 0.0,
            name_edit: None,
            import: ImportForm { base: "frame".into(), fw: 16, fh: 16, count: 0, hold: 4, for_name: String::new() },
            ref_path: String::new(),
            sprite_tex: Default::default(),
        }
    }
}

/// The preview's time `t` frames after the start, folded into the loop
/// (so a long preview does not walk the steps from the start).
pub fn fold(a: &AnimItem, t: u32) -> u32 {
    let Some(Step::Goto(k)) = a.steps.iter().rev().find(|s| !matches!(s, Step::Event(_))) else { return t };
    let shown = |steps: &[Step]| steps.iter().map(|s| if let Step::Show(_, n) = s { *n as u32 } else { 0 }).sum::<u32>();
    let k = (*k as usize).min(a.steps.len());
    let (lead, len) = (shown(&a.steps[..k]), shown(&a.steps[k..]));
    if len == 0 || t < lead { t } else { lead + (t - lead) % len }
}

/// The smallest box round the opaque ink, from the hotspot (the whole
/// image when there is no ink).
pub fn ink_box(img: &ImageItem, g: Geom) -> Geom {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..img.height() {
        for x in 0..img.width() {
            if img.ink_at(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    if x0 == usize::MAX {
        (x0, y0, x1, y1) = (0, 0, img.width() - 1, img.height() - 1);
    }
    Geom {
        box_x: (x0 as i32 - g.hot_x as i32) as i8,
        box_y: (y0 as i32 - g.hot_y as i32) as i8,
        box_w: (x1 - x0 + 1) as u8,
        box_h: (y1 - y0 + 1) as u8,
        ..g
    }
}

/// The images an animation shows, in step order.
fn shows(a: &AnimItem) -> Vec<String> {
    a.steps.iter().filter_map(|s| if let Step::Show(n, _) = s { Some(n.clone()) } else { None }).collect()
}

/// A name field that renames on Enter or when it loses focus (one undo
/// step; steps and mirrors follow).
fn name_field(ui: &mut egui::Ui, edit: &mut Option<(String, String)>, s: &mut Session, item: &str, width: f32) {
    let mut text = match edit {
        Some((i, t)) if i == item => t.clone(),
        _ => item.to_string(),
    };
    let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(width)).on_hover_text("The name (labels in the assembler): letters, digits and _; Enter renames");
    if r.changed() {
        *edit = Some((item.to_string(), text.clone()));
    }
    if r.lost_focus() {
        let t = text.trim().to_string();
        if t != item && !t.is_empty() {
            s.apply(&format!("Rename {item} to {t}"), Op::Rename { from: item.to_string(), to: t.clone() });
            if s.doc.get(&t).is_some() && s.selected.as_deref() == Some(item) {
                s.select(&t);
            }
        }
        *edit = None;
    }
}

/// Apply a change made with a widget: a drag is one step (merged until
/// the button comes up), anything else a step of its own.
fn edit(s: &mut Session, r: &egui::Response, label: &str, op: Op) {
    if r.dragged() {
        s.stroke(label, op);
    } else {
        s.apply(label, op);
    }
}

impl Animation {
    pub fn now(&self) -> u32 {
        if self.playing { self.t_frames + (self.t0.elapsed().as_millis() / 20) as u32 } else { self.t_frames }
    }

    fn restart(&mut self) {
        self.t_frames = 0;
        self.t0 = Instant::now();
    }

    fn go_to(&mut self, t: u32) {
        self.playing = false;
        self.t_frames = t;
    }

    /// The selected animation (kept valid; else the first that shows the
    /// selected image, else the first).
    pub(super) fn fix(&mut self, s: &mut Session) {
        if self.anim.as_deref().is_some_and(|n| s.doc.anim(n).is_none()) {
            self.anim = None;
        }
        if let Some(Item::Anim(a)) = s.selected_item() {
            // An animation was selected (the checks, a file opened on it):
            // edit its first frame.
            self.anim = Some(a.name.clone());
            if let Some(first) = shows(a).first().cloned() {
                s.select(&first);
            }
        }
        if self.anim.is_none() {
            let sel = s.selected.clone();
            self.anim = s.doc.anims().find(|a| sel.as_ref().is_some_and(|n| shows(a).contains(n))).or_else(|| s.doc.anims().next()).map(|a| a.name.clone());
        }
        s.context = self.anim.clone();
    }

    fn images_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        ui.label(RichText::new("Images").strong());
        let mut pick = None;
        egui::ScrollArea::vertical().id_salt("gfx-anim-images").max_height(132.0).show(ui, |ui| {
            for img in s.doc.images() {
                let bytes = zx_gfx::anim::frame_bytes(img.base(), img.shifts);
                let text = match &img.mirror_of {
                    Some(of) => format!("{}  ↔ {of}  {bytes} B", img.name),
                    None => format!("{}  {}×{} /{}  {bytes} B", img.name, img.width(), img.height(), img.shifts),
                };
                if ui.selectable_label(s.selected.as_deref() == Some(img.name.as_str()), text).clicked() {
                    pick = Some(img.name.clone());
                }
            }
        });
        if let Some(n) = pick {
            s.select(&n);
        }
        let sel = s.selected_image().cloned();
        let at = sel.as_ref().and_then(|i| s.doc.index_of(&i.name)).map(|i| i + 1);
        ui.horizontal_wrapped(|ui| {
            if ui.button("New").on_hover_text("A blank image (the style sheet's sprite size, else 16×16) with an outline mask").clicked() {
                let (w, h) = s.style.sprite.unwrap_or((16, 16));
                let name = s.doc.unique_name("frame");
                if s.apply(&format!("New image {name}"), Op::Put { item: Item::Image(ImageItem::new(&name, w.min(MAX_W), h.min(MAX_H))), at }) {
                    s.select(&name);
                }
            }
            if let Some(img) = &sel {
                if ui.button("Duplicate").clicked() {
                    let mut c = img.clone();
                    c.name = s.doc.unique_name(&img.name);
                    if let Some(of) = &img.mirror_of {
                        // A copy of a mirror is a drawing of its own.
                        c.mirror_of = None;
                        c.outline = s.doc.image(of).is_some_and(|i| i.outline);
                    }
                    let name = c.name.clone();
                    if s.apply(&format!("Duplicate {}", img.name), Op::Put { item: Item::Image(c), at }) {
                        s.select(&name);
                    }
                }
                if img.mirror_of.is_none() && ui.button("Mirror").on_hover_text("A left-right mirrored copy made at build time (full speed; costs its memory)").clicked() {
                    let mut m = img.clone();
                    m.name = s.doc.unique_name(&format!("{}_m", img.name));
                    m.mirror_of = Some(img.name.clone());
                    m.outline = false;
                    m.layers.truncate(1);
                    let name = m.name.clone();
                    if s.apply(&format!("Mirror {}", img.name), Op::Put { item: Item::Image(m), at }) {
                        s.select(&name);
                    }
                }
                if ui.button("Delete").on_hover_text("Refused while an animation shows it or an image mirrors it").clicked() {
                    s.apply(&format!("Delete {}", img.name), Op::Remove { name: img.name.clone() });
                }
            }
            if ui.button("Import frames from PNG…").on_hover_text("Cut a strip or sheet into frames and an animation").clicked() {
                s.want_png = true;
            }
        });
    }

    fn image_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(img) = s.selected_image().cloned() else {
            ui.label("No image: New makes one.");
            return;
        };
        ui.horizontal(|ui| {
            name_field(ui, &mut self.name_edit, s, &img.name, 120.0);
            if let Some(of) = &img.mirror_of {
                ui.label(RichText::new(format!("the mirror of {of}")).color(theme::TEXT_WEAK));
                if ui.small_button(format!("Edit {of}")).clicked() {
                    s.select(of);
                }
            }
        });
        if img.mirror_of.is_some() {
            return;
        }
        let name = img.name.clone();
        let put = |i: ImageItem| Op::Put { item: Item::Image(i), at: None };
        ui.horizontal_wrapped(|ui| {
            let (mut w, mut h) = (img.width(), img.height());
            let a = ui.add(egui::DragValue::new(&mut w).range(1..=MAX_W).prefix("w ")).on_hover_text("Width (pixels kept from the top left)");
            let b = ui.add(egui::DragValue::new(&mut h).range(1..=MAX_H).prefix("h "));
            if (w, h) != (img.width(), img.height()) {
                let mut n = img.resized(w, h);
                n.fix_outline();
                edit(s, if a.changed() { &a } else { &b }, &format!("Resize {name}"), put(n));
            }
            ui.label("shifts");
            for k in [8usize, 4, 2] {
                if ui.selectable_label(img.shifts == k, k.to_string()).on_hover_text("Pre-shifted copies: 8 any x, 4 even x, 2 every 4 pixels (fewer, less memory)").clicked() && img.shifts != k {
                    s.apply(&format!("Shifts {k} for {name}"), put(ImageItem { shifts: k, ..img.clone() }));
                }
            }
            let mut outline = img.outline;
            if ui.checkbox(&mut outline, "outline").on_hover_text("The mask from the ink: a one-pixel paper border round it").changed() {
                let mut n = ImageItem { outline, ..img.clone() };
                n.fix_outline();
                s.apply(&format!("Outline mask {} for {name}", if outline { "on" } else { "off" }), put(n));
            }
        });
        ui.horizontal_wrapped(|ui| {
            let mut g = img.geom;
            ui.label("hot");
            let r1 = ui.add(egui::DragValue::new(&mut g.hot_x).range(0..=MAX_W as u8 - 1));
            let r2 = ui.add(egui::DragValue::new(&mut g.hot_y).range(0..=255));
            ui.label("box");
            let r3 = ui.add(egui::DragValue::new(&mut g.box_x));
            let r4 = ui.add(egui::DragValue::new(&mut g.box_y));
            let r5 = ui.add(egui::DragValue::new(&mut g.box_w).range(1..=255));
            let r6 = ui.add(egui::DragValue::new(&mut g.box_h).range(1..=255));
            if g != img.geom {
                let r = [&r1, &r2, &r3, &r4, &r5, &r6].into_iter().find(|r| r.changed()).unwrap_or(&r1).clone();
                let label = if g.hot_x != img.geom.hot_x || g.hot_y != img.geom.hot_y { "Hotspot" } else { "Hitbox" };
                edit(s, &r, &format!("{label} of {name}"), put(ImageItem { geom: g, ..img.clone() }));
            }
            if ui.small_button("fit").on_hover_text("The hitbox round the ink").clicked() {
                s.apply(&format!("Fit the hitbox of {name}"), put(ImageItem { geom: ink_box(&img, img.geom), ..img.clone() }));
            }
            if ui.small_button("centre").on_hover_text("The hotspot at the middle, the hitbox the whole image").clicked() {
                s.apply(&format!("Centre {name}"), put(ImageItem { geom: Geom::centred(img.width(), img.height()), ..img.clone() }));
            }
        });
        super::pixel::sprite_panel(ui, s, &img, &mut self.sprite_tex);
        self.layers_ui(ui, s, &img);
        self.refs_ui(ui, s, &img);
        let hint = if img.outline { "Left: ink on / off (a stroke that starts on ink takes it off). The mask follows the ink." } else { "Left: the chosen paint (ink, paper or transparent in the tool strip; X swaps); right: transparent." };
        ui.label(RichText::new(hint).small().color(theme::TEXT_WEAK));
    }

    /// Layers: the one painted, shown or hidden, its ink colour.
    fn layers_ui(&mut self, ui: &mut egui::Ui, s: &mut Session, img: &ImageItem) {
        let name = img.name.clone();
        egui::CollapsingHeader::new(format!("Layers ({})", img.layers.len())).id_salt("gfx-layers").show(ui, |ui| {
            let mut change: Option<(String, ImageItem)> = None;
            for (k, l) in img.layers.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.radio(s.layer == k, &l.name).on_hover_text("The layer the canvas paints").clicked() {
                        s.layer = k;
                    }
                    let mut vis = l.visible;
                    if ui.checkbox(&mut vis, "shown").changed() {
                        let mut n = img.clone();
                        n.layers[k].visible = vis;
                        change = Some((format!("{} layer {}", if vis { "Show" } else { "Hide" }, l.name), n));
                    }
                    let mut has = l.ink.is_some();
                    if ui.checkbox(&mut has, "ink").on_hover_text("This layer's ink colour (0-15; 8-15 bright); off: the file's default").changed() {
                        let mut n = img.clone();
                        n.layers[k].ink = has.then_some(s.style.ink_or_default());
                        change = Some((format!("Ink of layer {}", l.name), n));
                    }
                    if let Some(mut c) = l.ink {
                        let r = ui.add(egui::DragValue::new(&mut c).range(0..=15));
                        if r.changed() {
                            let mut n = img.clone();
                            n.layers[k].ink = Some(c);
                            change = Some((format!("Ink of layer {}", l.name), n));
                        }
                        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        ui.painter().rect_filled(rect, 2.0, crate::ui::studio::zx_colour(c));
                    }
                });
            }
            ui.horizontal(|ui| {
                if ui.button("+ Layer").on_hover_text("A transparent layer over the others (colour detail; needs format 2)").clicked() {
                    let mut n = img.clone();
                    let lname = format!("layer{}", n.layers.len());
                    n.layers.push(Layer::empty(&lname, img.width(), img.height()));
                    change = Some((format!("Add layer {lname}"), n));
                    s.layer = img.layers.len();
                }
                if s.layer > 0 && ui.button("− Layer").on_hover_text("Delete the selected layer").clicked() {
                    let mut n = img.clone();
                    let l = n.layers.remove(s.layer);
                    n.fix_outline();
                    change = Some((format!("Delete layer {}", l.name), n));
                    s.layer -= 1;
                }
            });
            if let Some((label, n)) = change {
                s.apply(&format!("{label} of {name}"), Op::Put { item: Item::Image(n), at: None });
            }
        });
    }

    /// Reference pictures: PNGs of the project drawn over the image at an
    /// opacity, to trace (saved with it; format 2).
    fn refs_ui(&mut self, ui: &mut egui::Ui, s: &mut Session, img: &ImageItem) {
        let name = img.name.clone();
        egui::CollapsingHeader::new(format!("References ({})", img.refs.len())).id_salt("gfx-refs").show(ui, |ui| {
            let put = |n: ImageItem| Op::Put { item: Item::Image(n), at: None };
            for (k, r) in img.refs.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut vis = r.visible;
                    if ui.checkbox(&mut vis, &r.path).on_hover_text("Shown over the canvas (the view's Refs switch hides them all)").changed() {
                        let mut n = img.clone();
                        n.refs[k].visible = vis;
                        s.apply(&format!("{} reference {} of {name}", if vis { "Show" } else { "Hide" }, r.path), put(n));
                    }
                    let (mut x, mut y, mut o) = (r.x, r.y, r.opacity);
                    let rx = ui.add(egui::DragValue::new(&mut x).range(-255..=255).prefix("x ")).on_hover_text("Its left edge, in image pixels");
                    let ry = ui.add(egui::DragValue::new(&mut y).range(-255..=255).prefix("y ")).on_hover_text("Its top edge, in image pixels");
                    let ro = ui.add(egui::DragValue::new(&mut o).range(0..=100).suffix(" %")).on_hover_text("Opacity");
                    for (resp, what) in [(&rx, "Move"), (&ry, "Move"), (&ro, "Opacity of")] {
                        if resp.changed() {
                            let mut n = img.clone();
                            (n.refs[k].x, n.refs[k].y, n.refs[k].opacity) = (x, y, o);
                            edit(s, resp, &format!("{what} reference {} of {name}", r.path), put(n));
                        }
                    }
                    if ui.small_button("✖").on_hover_text("Remove this reference (the picture stays in the project)").clicked() {
                        let mut n = img.clone();
                        n.refs.remove(k);
                        s.apply(&format!("Remove reference {} of {name}", r.path), put(n));
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.ref_path).hint_text("art/sketch.png").desired_width(150.0))
                    .on_hover_text("A PNG in the project: its path from the project folder");
                let path = self.ref_path.trim().to_string();
                if ui.add_enabled(!path.is_empty(), egui::Button::new("Add reference")).on_hover_text("Draw the picture over the image, 40 % opaque, to trace").clicked() {
                    match s.project().map(|d| d.join(&path)) {
                        Some(p) if p.is_file() => {
                            let mut n = img.clone();
                            n.refs.push(RefImage { path: path.clone(), x: 0, y: 0, opacity: 40, visible: true });
                            if s.apply(&format!("Add reference {path} to {name}"), put(n)) {
                                self.ref_path.clear();
                            }
                        }
                        Some(_) => s.note(Status::Error, format!("No picture {path} in the project: give its path from the project folder")),
                        None => s.note(Status::Error, "References are pictures in a project: open the project first"),
                    }
                }
            });
        });
    }

    fn anims_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        ui.label(RichText::new("Animations").strong());
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for a in s.doc.anims() {
                if ui.selectable_label(self.anim.as_deref() == Some(a.name.as_str()), &a.name).clicked() {
                    pick = Some(a.name.clone());
                }
            }
            if ui.button("+").on_hover_text("A new animation showing the selected image").clicked() {
                let name = s.doc.unique_name("anim");
                let steps = s.selected_image().map(|i| vec![Step::Show(i.name.clone(), 8), Step::Goto(0)]).unwrap_or_default();
                if s.apply(&format!("New animation {name}"), Op::Put { item: Item::Anim(AnimItem::new(&name, steps)), at: None }) {
                    pick = Some(name);
                }
            }
        });
        if let Some(n) = pick {
            self.anim = Some(n);
            self.restart();
        }
        let Some(a) = self.anim.as_deref().and_then(|n| s.doc.anim(n)).cloned() else {
            ui.label("No animation: + makes one.");
            return;
        };
        let images: Vec<String> = s.doc.images().map(|i| i.name.clone()).collect();
        let put = |a: AnimItem| Op::Put { item: Item::Anim(a), at: None };
        ui.horizontal_wrapped(|ui| {
            name_field(ui, &mut self.name_edit, s, &a.name, 130.0);
            if s.doc.get(&a.name).is_none() {
                // Renamed just now.
                self.anim = None;
                return;
            }
            ui.label(timeline::duration_text(a.duration(), a.fps));
            let mut fps = a.fps;
            egui::ComboBox::from_id_salt("gfx-anim-fps").selected_text(format!("{fps} fps")).width(64.0).show_ui(ui, |ui| {
                for f in [50u8, 25, 17] {
                    ui.selectable_value(&mut fps, f, format!("{f} fps"));
                }
            })
            .response
            .on_hover_text("The game's update rate for this animation (a tick a game frame)");
            if fps != a.fps {
                s.apply(&format!("{fps} fps for {}", a.name), put(AnimItem { fps, ..a.clone() }));
            }
        });
        let Some(a) = self.anim.as_deref().and_then(|n| s.doc.anim(n)).cloned() else { return };
        let mut steps = a.steps.clone();
        let mut changed: Option<(String, Option<egui::Response>)> = None;
        let mut action: Option<(usize, i32)> = None;
        egui::Grid::new("gfx-anim-steps").num_columns(3).striped(true).show(ui, |ui| {
            let n = steps.len();
            for (k, step) in steps.iter_mut().enumerate() {
                ui.label(k.to_string());
                ui.horizontal(|ui| {
                    let kind = match step {
                        Step::Show(..) => 0,
                        Step::Event(_) => 1,
                        Step::Goto(_) => 2,
                        Step::Stop => 3,
                        Step::Hide => 4,
                    };
                    let mut nk = kind;
                    egui::ComboBox::from_id_salt(("gfx-anim-kind", k)).width(64.0).selected_text(STEP_KINDS[kind]).show_ui(ui, |ui| {
                        for (j, l) in STEP_KINDS.iter().enumerate() {
                            ui.selectable_value(&mut nk, j, *l);
                        }
                    });
                    if nk != kind {
                        *step = match nk {
                            0 => Step::Show(s.selected.clone().filter(|n| images.contains(n)).or_else(|| images.first().cloned()).unwrap_or_default(), 4),
                            1 => Step::Event(1),
                            2 => Step::Goto(0),
                            3 => Step::Stop,
                            _ => Step::Hide,
                        };
                        changed = Some((format!("Step {k} of {}", a.name), None));
                    }
                    match step {
                        Step::Show(img, f) => {
                            let before = img.clone();
                            egui::ComboBox::from_id_salt(("gfx-anim-img", k)).width(100.0).selected_text(img.as_str()).show_ui(ui, |ui| {
                                for m in &images {
                                    ui.selectable_value(img, m.clone(), m);
                                }
                            });
                            if *img != before {
                                changed = Some((format!("Step {k} of {}", a.name), None));
                            }
                            let r = ui.add(egui::DragValue::new(f).range(1..=255).suffix(" f")).on_hover_text("Frames (ticks) to show it");
                            if r.changed() {
                                changed = Some((format!("Hold of step {k} of {}", a.name), Some(r)));
                            }
                        }
                        Step::Event(e) => {
                            let r = ui.add(egui::DragValue::new(e).range(0..=255)).on_hover_text("The slot's event field takes this value");
                            if r.changed() {
                                changed = Some((format!("Event of step {k} of {}", a.name), Some(r)));
                            }
                        }
                        Step::Goto(t) => {
                            let r = ui.add(egui::DragValue::new(t).range(0..=n.saturating_sub(1) as u8).prefix("step "));
                            if r.changed() {
                                changed = Some((format!("Loop of {}", a.name), Some(r)));
                            }
                        }
                        _ => {}
                    }
                });
                ui.horizontal(|ui| {
                    if ui.small_button("⏶").on_hover_text("Move up").clicked() {
                        action = Some((k, -1));
                    }
                    if ui.small_button("⏷").on_hover_text("Move down").clicked() {
                        action = Some((k, 1));
                    }
                    if ui.small_button("✖").on_hover_text("Remove the step").clicked() {
                        action = Some((k, 0));
                    }
                });
                ui.end_row();
            }
        });
        match action {
            Some((k, 0)) => {
                steps.remove(k);
                changed = Some((format!("Remove step {k} of {}", a.name), None));
            }
            Some((k, d)) => {
                let j = k as i32 + d;
                if j >= 0 && (j as usize) < steps.len() {
                    steps.swap(k, j as usize);
                    changed = Some((format!("Move step {k} of {}", a.name), None));
                }
            }
            None => {}
        }
        let mut delete = false;
        ui.horizontal(|ui| {
            if ui.button("+ show").on_hover_text("Show the selected image (before a closing loop, stop or hide)").clicked() {
                let img = s.selected.clone().filter(|n| images.contains(n)).or_else(|| images.first().cloned()).unwrap_or_default();
                let at = steps.iter().rposition(|s| matches!(s, Step::Show(..) | Step::Event(_))).map_or(0, |p| p + 1);
                steps.insert(at, Step::Show(img, 4));
                changed = Some((format!("Add a step to {}", a.name), None));
            }
            delete = ui.button("Delete animation").clicked();
        });
        if let Some((label, r)) = changed {
            let op = put(AnimItem { steps, ..a.clone() });
            match r {
                Some(r) => edit(s, &r, &label, op),
                None => {
                    s.apply(&label, op);
                }
            }
        }
        if delete && s.apply(&format!("Delete animation {}", a.name), Op::Remove { name: a.name.clone() }) {
            self.anim = None;
        }
        if let Err(e) = s.doc.check() {
            ui.label(theme::status_text(Status::Error, e));
        }
    }

    /// Frames from a PNG strip or sheet (after Import frames from PNG…).
    fn import_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some((file, pic)) = s.import.clone() else { return };
        let f = &mut self.import;
        if f.for_name != file {
            f.for_name = file.clone();
            let stem: String = file.rsplit_once('.').map_or(file.as_str(), |x| x.0).chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
            f.base = if stem.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) { stem } else { format!("f_{stem}") };
            let (w, h) = s.style.sprite.unwrap_or((16, 16));
            // A strip one frame high: its height.
            let h = if pic.height <= MAX_H && pic.height < 2 * h { pic.height } else { h };
            (f.fw, f.fh) = (w.min(MAX_W), h);
        }
        ui.separator();
        ui.label(RichText::new(format!("Frames from {file} ({}×{})", pic.width, pic.height)).strong());
        ui.horizontal_wrapped(|ui| {
            ui.label("names");
            ui.add(egui::TextEdit::singleline(&mut f.base).desired_width(80.0));
            ui.label("frame");
            ui.add(egui::DragValue::new(&mut f.fw).range(1..=MAX_W).prefix("w "));
            ui.add(egui::DragValue::new(&mut f.fh).range(1..=MAX_H).prefix("h "));
            ui.add(egui::DragValue::new(&mut f.count).range(0..=64).prefix("count ")).on_hover_text("0: every frame in the picture (blank ones at the end left out)");
            ui.add(egui::DragValue::new(&mut f.hold).range(1..=255).suffix(" f each"));
        });
        let base = s.doc.unique_name(f.base.trim());
        let frames = zx_assets::grab::frames_from_image(&pic, &base, f.fw, f.fh, (f.count > 0).then_some(f.count), &zx_gfx::PixelRules::default());
        ui.horizontal(|ui| match &frames {
            Ok(v) => {
                if ui.button(format!("Add {} frames and an animation", v.len())).on_hover_text("The commonest colour is paper, the others ink; PNG transparency stays transparent (one undo step)").clicked() {
                    let mut ops = Vec::new();
                    let mut names = Vec::new();
                    let mut taken: Vec<String> = Vec::new();
                    for img in v {
                        let mut img = img.clone();
                        let mut n = s.doc.unique_name(&img.name);
                        while taken.contains(&n) {
                            n = format!("{n}_");
                        }
                        img.name = n.clone();
                        taken.push(n.clone());
                        names.push(n);
                        ops.push(Op::Put { item: Item::Image(img), at: None });
                    }
                    let mut steps: Vec<Step> = names.iter().map(|n| Step::Show(n.clone(), f.hold)).collect();
                    steps.push(Step::Goto(0));
                    ops.push(Op::Put { item: Item::Anim(AnimItem::new(&base, steps)), at: None });
                    if s.apply(&format!("Import {} frames from {file}", names.len()), Op::Batch(ops)) {
                        self.anim = Some(base.clone());
                        if let Some(n) = names.first() {
                            s.select(n);
                        }
                        s.import = None;
                        s.note(Status::Ok, format!("{} frames and the animation {base}", names.len()));
                    }
                }
            }
            Err(e) => {
                ui.label(theme::status_text(Status::Error, e));
            }
        });
        if ui.button("Cancel").clicked() {
            s.import = None;
        }
    }

    /// K3's preview: the frame on the paper, its hotspot at the middle of
    /// a `side`×`side` box (frames of different sizes stay put, as the Kit
    /// places them), mirrored at run time when asked.
    fn preview(&self, ui: &mut egui::Ui, s: &Session, frame: Option<&ImageItem>, side: usize, scale: f32, geometry: bool) {
        let (rect, resp) = ui.allocate_exact_size(vec2(side as f32 * scale, side as f32 * scale), Sense::hover());
        let (ink, paper) = (s.style.ink_or_default(), s.style.paper_or_default());
        let rgb = |c: u8| {
            let [r, g, b] = zx_gfx::palette::PALETTE[(c & 15) as usize];
            let [r, g, b] = zx_assets::cvd::simulate_rgb([r, g, b], s.vision);
            Color32::from_rgb(r, g, b)
        };
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, rgb(paper));
        p.rect_stroke(rect, 0.0, Stroke::new(1.0, Color32::from_gray(90)), egui::StrokeKind::Inside);
        let Some(f) = frame else { return };
        let f = if self.mirrored { f.flipped_h() } else { f.clone() };
        let g = f.geom;
        let ox = side as f32 / 2.0 - g.hot_x as f32;
        let oy = side as f32 / 2.0 - g.hot_y as f32;
        for y in 0..f.height() {
            for x in 0..f.width() {
                if let Some(c) = f.colour_at(x, y, ink, paper) {
                    let r = egui::Rect::from_min_size(pos2(rect.left() + (ox + x as f32) * scale, rect.top() + (oy + y as f32) * scale), vec2(scale, scale));
                    p.rect_filled(r, 0.0, rgb(c));
                }
            }
        }
        if geometry {
            super::canvas::geometry(&p, g, pos2(rect.left() + ox * scale, rect.top() + oy * scale), scale);
        }
        let label = format!("Preview: {}{}", f.name, if self.mirrored { ", mirrored" } else { "" });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
    }

    /// A new frame after the selected one: a copy of it, shown after it
    /// in the animation (Insert or Shift+N).
    pub(super) fn new_frame(&mut self, s: &mut Session) {
        let Some(img) = s.selected_image().cloned() else { return };
        let mut c = img.clone();
        c.name = s.doc.unique_name(&img.name);
        c.mirror_of = None;
        let name = c.name.clone();
        let at = s.doc.index_of(&img.name).map(|i| i + 1);
        let mut ops = vec![Op::Put { item: Item::Image(c), at }];
        if let Some(a) = self.anim.as_deref().and_then(|n| s.doc.anim(n)) {
            let mut a = a.clone();
            let k = a.steps.iter().position(|st| matches!(st, Step::Show(n, _) if *n == img.name));
            let hold = k.and_then(|k| if let Step::Show(_, h) = a.steps[k] { Some(h) } else { None }).unwrap_or(4);
            let at = k.map_or_else(|| a.steps.iter().rposition(|s| matches!(s, Step::Show(..) | Step::Event(_))).map_or(0, |p| p + 1), |k| k + 1);
            a.steps.insert(at, Step::Show(name.clone(), hold));
            // Loops past the new step still point at the same steps.
            for st in &mut a.steps {
                if let Step::Goto(t) = st
                    && *t as usize >= at
                {
                    *t += 1;
                }
            }
            ops.push(Op::Put { item: Item::Anim(a), at: None });
        }
        if s.apply(&format!("New frame {name}"), Op::Batch(ops)) {
            s.select(&name);
        }
    }

    /// The previous / next frame of the animation.
    pub(super) fn step_frame(&mut self, s: &mut Session, by: i32) {
        let Some(a) = self.anim.as_deref().and_then(|n| s.doc.anim(n)).cloned() else { return };
        let spans = a.spans();
        if spans.is_empty() {
            return;
        }
        let cur = s.selected.as_ref().and_then(|n| spans.iter().position(|sp| &sp.1 == n)).unwrap_or(0) as i32;
        let k = (cur + by).rem_euclid(spans.len() as i32) as usize;
        s.select(&spans[k].1.clone());
        self.go_to(spans[k].2);
    }
}

impl Plugin for Animation {
    fn name(&self) -> &'static str {
        "Animation"
    }

    fn edits(&self, kind: Kind) -> bool {
        matches!(kind, Kind::Image | Kind::Anim)
    }

    fn properties(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        self.fix(s);
        if s.import.is_some() {
            self.import_ui(ui, s);
            ui.separator();
        }
        self.images_ui(ui, s);
        ui.separator();
        self.image_ui(ui, s);
        ui.separator();
        self.anims_ui(ui, s);
        let is_anim_file = s.path.as_ref().is_some_and(|p| p.extension().is_some_and(|e| e == "anim"));
        if is_anim_file && !s.doc.fits_format1() {
            ui.label(theme::status_text(Status::Warn, "This .anim now needs format 2 (layers, colours or file settings): Ferrite reads it; K3-era tools that read format 1 do not."));
        }
        egui::CollapsingHeader::new("Assembler (what the build makes of this file)").id_salt("gfx-anim-asm").show(ui, |ui| {
            let prefix = s.doc.export.as_ref().map_or("gfx_".to_string(), |e| e.prefix.clone());
            let (asm, bytes) = zx_assets::export::to_asm(&s.doc, &prefix);
            ui.label(format!("{bytes} bytes: frames (copy table, header, pre-shifted copies) and step lists, labels {prefix} + name"));
            egui::ScrollArea::vertical().id_salt("gfx-anim-asm-scroll").max_height(200.0).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(asm).monospace().size(11.0)).selectable(true));
            });
        });
    }

    fn onion(&self, s: &Session, depth: usize) -> (Vec<String>, Vec<String>) {
        let Some(sel) = s.selected.clone() else { return (Vec::new(), Vec::new()) };
        let order: Vec<String> = match self.anim.as_deref().and_then(|n| s.doc.anim(n)) {
            Some(a) if shows(a).contains(&sel) && shows(a).len() > 1 => shows(a),
            _ => s.doc.images().filter(|i| i.mirror_of.is_none()).map(|i| i.name.clone()).collect(),
        };
        let Some(k) = order.iter().position(|n| *n == sel) else { return (Vec::new(), Vec::new()) };
        let n = order.len();
        let wraps = self.anim.as_deref().and_then(|a| s.doc.anim(a)).is_some_and(|a| a.loop_range().is_some());
        let pick = |d: i32| -> Option<String> {
            let j = k as i32 + d;
            if (0..n as i32).contains(&j) {
                Some(order[j as usize].clone())
            } else if wraps {
                Some(order[j.rem_euclid(n as i32) as usize].clone())
            } else {
                None
            }
        };
        let depth = depth.min(n.saturating_sub(1));
        let before = (1..=depth as i32).filter_map(|d| pick(-d)).filter(|x| *x != sel).collect();
        let after = (1..=depth as i32).filter_map(pick).filter(|x| *x != sel).collect();
        (before, after)
    }

    fn timeline(&mut self, ui: &mut egui::Ui, s: &mut Session) -> bool {
        self.fix(s);
        let Some(a) = self.anim.as_deref().and_then(|n| s.doc.anim(n)).cloned() else {
            ui.label(RichText::new("No animation: + under Animations makes one, or Import frames from PNG…").color(theme::TEXT_WEAK));
            return true;
        };
        if self.playing {
            ui.ctx().request_repaint_after(Duration::from_millis(20));
        }
        let t = fold(&a, self.now());
        let frame = a.image_at(t).and_then(|n| s.doc.image(&n)).cloned();
        let geometry = true;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                let side = 56usize;
                let scale = ((ui.available_height() - 60.0) / side as f32).floor().clamp(1.0, 4.0);
                self.preview(ui, s, frame.as_ref(), side, scale, geometry);
                ui.horizontal(|ui| {
                    if ui.button(if self.playing { "⏸" } else { "▶" }).on_hover_text("Play / pause (Enter in the canvas)").clicked() {
                        self.t_frames = self.now();
                        self.t0 = Instant::now();
                        self.playing = !self.playing;
                    }
                    if ui.button("⏮").on_hover_text("From the start").clicked() {
                        self.restart();
                    }
                    if ui.button("+1").on_hover_text("One frame on").clicked() {
                        let n = self.now() + 1;
                        self.go_to(n);
                    }
                    ui.checkbox(&mut self.mirrored, "mirrored").on_hover_text("Mirrored at run time (spr_flip, SPR_MIRROR 1)");
                });
                ui.label(RichText::new(format!("tick {t}: {}", frame.as_ref().map_or("(hidden)", |f| f.name.as_str()))).small());
            });
            ui.vertical(|ui| {
                // Which animation the timeline plays (also under Animations).
                let names: Vec<String> = s.doc.anims().map(|x| x.name.clone()).collect();
                let mut pick = a.name.clone();
                egui::ComboBox::from_id_salt("gfx-anim-tl-pick").selected_text(&pick).show_ui(ui, |ui| {
                    for n in &names {
                        ui.selectable_value(&mut pick, n.clone(), n);
                    }
                })
                .response
                .on_hover_text("The animation on the timeline");
                if pick != a.name {
                    // Show its first frame in the canvas.
                    if let Some(first) = s.doc.anim(&pick).and_then(|x| x.image_at(0)) {
                        s.select(&first);
                    }
                    self.anim = Some(pick);
                    self.restart();
                }
                let spans: Vec<Span> = a
                    .spans()
                    .into_iter()
                    .map(|(_, n, start, len)| Span { selected: s.selected.as_deref() == Some(n.as_str()), label: n, start, len })
                    .collect();
                let rows: Vec<KeyRow> = a.tracks.iter().map(|tr| KeyRow { name: tr.name.clone(), keys: tr.keys.iter().map(|k| (k.t, false)).collect() }).collect();
                let tl = timeline::Timeline { id: "gfx-anim-tl", spans: &spans, rows: &rows, playhead: t, duration: a.duration(), loop_range: a.loop_range(), fps: a.fps };
                for e in timeline::timeline(ui, &tl, &mut self.tl_zoom) {
                    match e {
                        timeline::Event::Select(i) => {
                            s.select(&spans[i].label);
                            self.go_to(spans[i].start);
                        }
                        timeline::Event::Scrub(t) => {
                            self.go_to(t);
                            if let Some(n) = a.image_at(t) {
                                s.select(&n);
                            }
                        }
                    }
                }
            });
        });
        true
    }

    fn keys(&mut self, ctx: &egui::Context, s: &mut Session) {
        use egui::{Key as K, Modifiers as M};
        // Insert or Shift+N (Left Alt combinations are global: §12.11).
        if ctx.input_mut(|i| i.consume_key(M::NONE, K::Insert) || i.consume_key(M::SHIFT, K::N)) {
            self.new_frame(s);
        }
        if ctx.input_mut(|i| i.consume_key(M::NONE, K::Comma)) {
            self.step_frame(s, -1);
        }
        if ctx.input_mut(|i| i.consume_key(M::NONE, K::Period)) {
            self.step_frame(s, 1);
        }
        if ctx.input_mut(|i| i.consume_key(M::NONE, K::Enter)) {
            self.t_frames = self.now();
            self.t0 = Instant::now();
            self.playing = !self.playing;
        }
    }
}
