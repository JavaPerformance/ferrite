//! U5.5: the isometric room editor, a plugin of the graphics studio for
//! `iso` items (zx_assets::iso::room; the Game Kit's iso.asm, K8). The
//! central view is the selected room as the Kit draws it, in its
//! projection, with the 3D grid over it: the floor's cells, each stack's
//! height on its top. Click a cell to stack a block of the palette's type
//! on it (Shift or the right button takes the top one off); in Object
//! mode a click places the palette's crate or thing there, on top of
//! whatever stands in the cell. Properties: the rooms, the room's title,
//! colour and doorways, the block palette, the depth-sort and mask
//! checks, Export (iso.asm's data, as `ferrite_games` makes it) and the
//! AI hook: a room from a description (the `make_iso_room` tool; the
//! model calling it writes the room, Ferrite calls none). The cost bar:
//! iso_room's T-states and an update's, against the 12.5 fps budget.

use egui::{Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use zx_assets::Op;
use zx_assets::iso::room::{self, Class, IsoItem, Placed, Room, NX, NY};
use zx_assets::iso::{AREA_H, AREA_W, CX, CY};
use zx_assets::model::{Item, Kind};

use super::canvas::CanvasState;
use super::{Plugin, Session};
use crate::ui::studio::{CachedTexture, hash_of};
use crate::ui::theme::{self, Status};

/// T-states an update may take at 12.5 fps (4 frames of the 48K).
pub const BUDGET: u32 = 4 * 69_888;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Block,
    Object,
}

#[derive(Default)]
pub struct Iso {
    pub room: usize,
    pub key: Option<char>,
    pub mode: Mode,
    /// The AI hook's fields: the description, and the room the model
    /// wrote for it (pasted, or filled in by the make_iso_room tool).
    pub description: String,
    pub reply: String,
    tex: CachedTexture,
    /// The export's prefix.
    pub prefix: String,
}

fn item_name(s: &Session) -> Option<String> {
    let n = s.selected.clone()?;
    match s.doc.get(&n)? {
        Item::Stub(st) if st.kind == Kind::Iso => Some(n),
        _ => None,
    }
}

/// The selected iso item, parsed.
pub fn current(s: &Session) -> Option<Result<IsoItem, String>> {
    IsoItem::from_doc(&s.doc, &item_name(s)?)
}

fn put(s: &mut Session, label: &str, it: &IsoItem) -> bool {
    s.apply(label, Op::Put { item: Item::Stub(it.to_stub()), at: None })
}

/// The floor point (x, y units) under area pixel (px, py) at height z.
pub fn unproject(px: f32, py: f32, z: f32) -> (f32, f32) {
    let sx = px - CX as f32;
    let sy = py - CY as f32 + z;
    ((2.0 * sy + sx) / 2.0, (2.0 * sy - sx) / 2.0)
}

/// The cell whose top (the stack's, or the floor) is under area pixel
/// (px, py): the frontmost one that matches.
pub fn pick(it: &IsoItem, r: usize, px: f32, py: f32) -> Option<(usize, usize)> {
    let room = it.rooms.get(r)?;
    let c = it.cell as f32;
    let mut best: Option<(usize, usize)> = None;
    for y in 0..NY {
        for x in 0..NX {
            let (k, h) = room.cells[y][x];
            let th = it.ty(k).map_or(0.0, |t| t.h as f32) * h as f32;
            let (ux, uy) = unproject(px, py, th);
            if ux >= x as f32 * c && ux < (x + 1) as f32 * c && uy >= y as f32 * c && uy < (y + 1) as f32 * c && best.is_none_or(|(bx, by)| x + y > bx + by) {
                best = Some((x, y));
            }
        }
    }
    best
}

/// A block of type `key` on cell (x, y), or the top one off.
pub fn stack(it: &mut IsoItem, r: usize, x: usize, y: usize, key: char, add: bool) -> bool {
    let Some(room) = it.rooms.get_mut(r) else { return false };
    let cell = &mut room.cells[y][x];
    if add {
        if cell.1 >= 9 || (cell.1 > 0 && cell.0 != key) {
            return false;
        }
        *cell = (key, cell.1 + 1);
    } else {
        if cell.1 == 0 {
            return false;
        }
        cell.1 -= 1;
        if cell.1 == 0 {
            cell.0 = '.';
        }
    }
    true
}

/// A crate or thing of type `key` in cell (x, y), centred, on the stack.
pub fn place(it: &mut IsoItem, r: usize, x: usize, y: usize, key: char) -> bool {
    let Some(t) = it.ty(key).cloned() else { return false };
    let c = it.cell;
    let Some(room) = it.rooms.get_mut(r) else { return false };
    let (k, h) = room.cells[y][x];
    let z = it.types.iter().find(|t| t.key == k).map_or(0, |b| b.h * h);
    let px = (x as u8 * c + c.saturating_sub(t.w) / 2).min(96 - t.w);
    let py = (y as u8 * c + c.saturating_sub(t.d) / 2).min(96 - t.d);
    room.objs.retain(|o| !(o.x / c == x as u8 && o.y / c == y as u8 && o.z == z));
    room.objs.push(Placed { key, x: px, y: py, z });
    true
}

/// Take the objects in cell (x, y) out.
pub fn clear_objs(it: &mut IsoItem, r: usize, x: usize, y: usize) -> bool {
    let c = it.cell;
    let Some(room) = it.rooms.get_mut(r) else { return false };
    let n = room.objs.len();
    room.objs.retain(|o| !((o.x + 4) / c == x as u8 && (o.y + 4) / c == y as u8));
    room.objs.len() != n
}

fn weak(t: impl Into<String>) -> RichText {
    RichText::new(t.into()).small().color(theme::TEXT_WEAK)
}

impl Iso {
    fn fix(&mut self, it: &IsoItem) {
        if self.room >= it.rooms.len() {
            self.room = it.rooms.len().saturating_sub(1);
        }
        if self.key.is_none_or(|k| it.ty(k).is_none()) {
            self.key = it.types.first().map(|t| t.key);
        }
        if self.prefix.is_empty() {
            self.prefix = it.name.chars().take(3).collect();
        }
    }

    fn view(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState, it: &IsoItem) {
        let avail = ui.available_rect_before_wrap();
        let z = ((avail.width() - 16.0) / AREA_W as f32).min((avail.height() - 16.0) / AREA_H as f32).floor().clamp(1.0, 6.0);
        let size = vec2(AREA_W as f32 * z, AREA_H as f32 * z);
        let (rect, resp) = ui.allocate_exact_size(avail.size(), Sense::click());
        cv.rect = rect;
        let origin = pos2((rect.center().x - size.x / 2.0).round(), (rect.min.y + 8.0).round());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let key = hash_of(&(s.version, &it.name, self.room));
        let (doc, room) = (s.doc.clone(), self.room);
        let tex = self.tex.get(ui.ctx(), "iso-room", key, || room::picture(&doc, it, room));
        let pic = Rect::from_min_size(origin, size);
        p.image(tex.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        p.rect_stroke(pic.expand(1.0), 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
        let at = |x: f32, y: f32, zz: f32| -> Pos2 { pos2(origin.x + (x - y + CX as f32) * z, origin.y + ((x + y) / 2.0 - zz + CY as f32) * z) };
        let c = it.cell as f32;
        let r = &it.rooms[self.room];
        // the 3D grid: the floor's cells, the stacks' heights on their tops
        let grid = Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 140, 200, 90));
        for i in 0..=NX {
            p.line_segment([at(i as f32 * c, 0.0, 0.0), at(i as f32 * c, NY as f32 * c, 0.0)], grid);
        }
        for j in 0..=NY {
            p.line_segment([at(0.0, j as f32 * c, 0.0), at(NX as f32 * c, j as f32 * c, 0.0)], grid);
        }
        for (y, row) in r.cells.iter().enumerate() {
            for (x, &(k, h)) in row.iter().enumerate() {
                if h > 0 {
                    let th = it.ty(k).map_or(0.0, |t| t.h as f32) * h as f32;
                    let m = at((x as f32 + 0.5) * c, (y as f32 + 0.5) * c, th);
                    let g = p.layout_no_wrap(format!("{k}{h}"), FontId::monospace(8.0 + z), theme::TEXT_STRONG);
                    let at = m - g.size() / 2.0;
                    p.rect_filled(Rect::from_min_size(at, g.size()).expand(1.0), 2.0, Color32::from_rgba_unmultiplied(20, 30, 70, 210));
                    p.galley(at, g, theme::TEXT_STRONG);
                }
            }
        }
        for o in &r.objs {
            if let Some(t) = it.ty(o.key) {
                let m = at(o.x as f32 + t.w as f32 / 2.0, o.y as f32 + t.d as f32 / 2.0, o.z as f32);
                p.circle_stroke(m, 2.0 * z, Stroke::new(1.5, if t.class == Class::Crate { theme::WARN } else { theme::OK }));
                p.text(m + vec2(3.0 * z, 0.0), egui::Align2::LEFT_CENTER, o.key.to_string(), FontId::monospace(9.0 + z), theme::TEXT_BODY);
            }
        }
        let hover = resp.hover_pos().filter(|h| pic.contains(*h)).map(|h| ((h.x - origin.x) / z, (h.y - origin.y) / z));
        if let Some((hx, hy)) = hover
            && let Some((x, y)) = pick(it, self.room, hx, hy)
        {
            let (k, h) = r.cells[y][x];
            let th = it.ty(k).map_or(0.0, |t| t.h as f32) * h as f32;
            let (x0, y0) = (x as f32 * c, y as f32 * c);
            let pts = vec![at(x0, y0, th), at(x0 + c, y0, th), at(x0 + c, y0 + c, th), at(x0, y0 + c, th)];
            p.add(egui::Shape::closed_line(pts, Stroke::new(2.0, theme::ACCENT)));
            let tip = format!("cell {x},{y}: {}", if h == 0 { "floor".to_string() } else { format!("{h} x {k}") });
            p.text(pic.left_bottom() + vec2(4.0, 14.0), egui::Align2::LEFT_TOP, tip, FontId::proportional(12.0), theme::TEXT_WEAK);
            let take = resp.secondary_clicked() || (resp.clicked() && ui.input(|i| i.modifiers.shift));
            if resp.clicked() || resp.secondary_clicked() {
                let mut it2 = it.clone();
                let Some(key) = self.key else { return };
                let done = match (self.mode, take) {
                    (Mode::Block, false) => it.ty(key).is_some_and(|t| t.class == Class::Block) && stack(&mut it2, self.room, x, y, key, true),
                    (Mode::Block, true) => stack(&mut it2, self.room, x, y, key, false),
                    (Mode::Object, false) => it.ty(key).is_some_and(|t| t.class != Class::Block) && place(&mut it2, self.room, x, y, key),
                    (Mode::Object, true) => clear_objs(&mut it2, self.room, x, y),
                };
                if done {
                    put(s, &format!("Room {}: cell {x},{y}", r.name), &it2);
                }
            }
        }
    }
}

impl Plugin for Iso {
    fn name(&self) -> &'static str {
        "Isometric"
    }

    fn edits(&self, kind: Kind) -> bool {
        kind == Kind::Iso
    }

    fn own_view(&self, s: &Session) -> bool {
        item_name(s).is_some()
    }

    fn properties(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let it = match current(s) {
            Some(Ok(it)) => it,
            Some(Err(e)) => {
                ui.label(theme::status_text(Status::Error, e));
                return;
            }
            None => return,
        };
        self.fix(&it);
        ui.label(RichText::new(format!("Isometric rooms: {}", it.name)).strong());
        ui.label(weak(format!("{} rooms of {NX} x {NY} cells ({} units), walls {} high", it.rooms.len(), it.cell, it.wall)));
        ui.horizontal_wrapped(|ui| {
            for (i, r) in it.rooms.iter().enumerate() {
                if ui.selectable_label(i == self.room, &r.name).clicked() {
                    self.room = i;
                }
            }
            if ui.button("+ Room").on_hover_text("A new empty room after the others").clicked() {
                let mut it2 = it.clone();
                let n = (1..).map(|k| format!("room{k}")).find(|n| it.rooms.iter().all(|r| &r.name != n)).unwrap();
                it2.rooms.push(Room::new(&n));
                self.room = it2.rooms.len() - 1;
                put(s, &format!("New room {n}"), &it2);
            }
        });
        if let Some(r) = it.rooms.get(self.room) {
            let mut it2 = it.clone();
            let mut changed = false;
            let rr = &mut it2.rooms[self.room];
            ui.horizontal(|ui| {
                ui.label("Title");
                changed |= ui.text_edit_singleline(&mut rr.title).changed();
            });
            ui.horizontal(|ui| {
                ui.label("Colour");
                let mut a = rr.attr as u32;
                changed |= ui.add(egui::DragValue::new(&mut a).range(0..=255).hexadecimal(2, false, true)).on_hover_text("The play area's attribute byte (flash, bright, paper, ink)").changed();
                rr.attr = a as u8;
                for (lbl, d) in [("Door x", &mut rr.door_x), ("y", &mut rr.door_y)] {
                    ui.label(lbl);
                    let mut v = d.map_or(-1, |v| v as i32);
                    if ui.add(egui::DragValue::new(&mut v).range(-1..=7)).on_hover_text("The doorway's cell in that back wall (-1: none)").changed() {
                        *d = (v >= 0).then_some(v as u8);
                        changed = true;
                    }
                }
            });
            if changed {
                put(s, &format!("Room {}", r.name), &it2);
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Click:");
            ui.selectable_value(&mut self.mode, Mode::Block, "Block").on_hover_text("Stack a block on the cell; Shift or right click: take one off");
            ui.selectable_value(&mut self.mode, Mode::Object, "Object").on_hover_text("Place a crate or thing in the cell; Shift or right click: take them out");
        });
        ui.label(RichText::new("Palette").strong());
        ui.horizontal_wrapped(|ui| {
            for t in &it.types {
                let on = self.key == Some(t.key);
                let txt = format!("{} {} ({}, {}x{}x{})", t.key, t.image, t.class.word(), t.w, t.d, t.h);
                if ui.selectable_label(on, txt).clicked() {
                    self.key = Some(t.key);
                    self.mode = if t.class == Class::Block { Mode::Block } else { Mode::Object };
                }
            }
        });
        ui.separator();
        ui.label(RichText::new("Checks (depth sort, masks)").strong());
        let checks = room::checks(&s.doc, &it);
        if checks.is_empty() {
            ui.label(theme::status_text(Status::Ok, "no problems: every pair of boxes has a depth order"));
        }
        for c in checks.iter().take(12) {
            let where_ = if c.room.is_empty() { String::new() } else { format!("{}: ", c.room) };
            ui.label(theme::status_text(if c.error { Status::Error } else { Status::Warn }, format!("{where_}{}", c.text)));
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Export prefix");
            ui.add(egui::TextEdit::singleline(&mut self.prefix).desired_width(60.0));
            if ui.button("Export gen/iso.asm").on_hover_text("iso.asm's data: frames, block types, rooms, objects, titles").clicked() {
                let text = room::export(&s.doc, &it, &self.prefix);
                match s.project().map(|d| d.join("gen/iso.asm")) {
                    Some(out) => {
                        let _ = std::fs::create_dir_all(out.parent().unwrap());
                        match std::fs::write(&out, &text) {
                            Ok(()) => s.note(Status::Ok, format!("Exported gen/iso.asm ({} bytes of text)", text.len())),
                            Err(e) => s.note(Status::Error, format!("{}: {e}", out.display())),
                        }
                    }
                    None => s.note(Status::Warn, "no project: open the game's folder to export into its gen/"),
                }
            }
        });
        egui::CollapsingHeader::new(RichText::new("Items of the file").strong()).id_salt("iso-items").show(ui, |ui| {
            ui.label(weak("The figures' images open in the Animation editor."));
            super::items_list(ui, s);
        });
        ui.separator();
        ui.label(RichText::new("Room from a description (AI)").strong());
        ui.label(weak("The AI designer's make_iso_room tool: describe the room; the model writes it in the room grammar, checked here before it is added (one undo step)."));
        ui.add(egui::TextEdit::singleline(&mut self.description).hint_text("a cellar with two pillars and a crate by the door"));
        ui.add(egui::TextEdit::multiline(&mut self.reply).desired_rows(3).hint_text("the model's room (room ..., 8 rows, obj ...)").font(egui::TextStyle::Monospace));
        ui.horizontal(|ui| {
            if ui.button("Copy the prompt").on_hover_text("The grammar, this item's keys and the description, for any model").clicked() {
                ui.ctx().copy_text(room::prompt(&it, &self.description));
            }
            if ui.add_enabled(!self.reply.trim().is_empty(), egui::Button::new("Add the room")).clicked() {
                match room::room_from_reply(&it, &self.reply) {
                    Ok(r) => {
                        let n = r.name.clone();
                        let it2 = room::with_room(&it, r);
                        self.room = it2.rooms.iter().position(|x| x.name == n).unwrap_or(0);
                        put(s, &format!("AI: room {n}"), &it2);
                        self.reply.clear();
                    }
                    Err(e) => s.note(Status::Error, format!("The room was not added: {e}")),
                }
            }
        });
    }

    fn central(&mut self, ui: &mut egui::Ui, s: &mut Session, cv: &mut CanvasState) -> bool {
        let it = match current(s) {
            Some(Ok(it)) => it,
            Some(Err(e)) => {
                ui.label(theme::status_text(Status::Error, e));
                return true;
            }
            None => return false,
        };
        self.fix(&it);
        if it.rooms.is_empty() {
            ui.add_space(theme::SPACE_L);
            ui.label("No rooms yet: + Room in Properties, or a room from a description.");
            return true;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Isometric editor: {} ({}/{})", it.rooms[self.room].title, self.room + 1, it.rooms.len())).strong());
            ui.label(weak("click: stack the palette's block (Object mode: place it); right click or Shift: take off"));
        });
        self.view(ui, s, cv, &it);
        true
    }

    fn cost_bar(&mut self, ui: &mut egui::Ui, s: &Session) -> bool {
        let Some(Ok(it)) = current(s) else { return false };
        if it.rooms.is_empty() {
            return false;
        }
        let r = self.room.min(it.rooms.len() - 1);
        let (room_t, update_t) = room::costs(&s.doc, &it, r);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}:", it.rooms[r].name)).strong());
            ui.label(format!("iso_room {} T ({:.1} frames)", room_t, room_t as f32 / 69_888.0)).on_hover_text("Drawing the room into the background buffer and onto the screen, once on entering it");
            ui.label("·");
            let pct = 100.0 * update_t as f32 / BUDGET as f32;
            let (bar, _) = ui.allocate_exact_size(vec2(80.0, 10.0), Sense::hover());
            ui.painter().rect_filled(bar, 2.0, theme::BG_FIELD);
            let fill = Rect::from_min_size(bar.min, vec2(bar.width() * (pct / 100.0).min(1.0), bar.height()));
            ui.painter().rect_filled(fill, 2.0, if update_t > BUDGET { theme::ERROR } else { theme::ACCENT });
            ui.label(format!("an update with every crate and thing moving: {} T, {pct:.0}% of 12.5 fps", update_t))
                .on_hover_text("zx_assets::iso::update_cost: iso_frame's rectangles, the sort and the draw, iso_move's collisions (measured on the Kit’s isometric renderer)");
            ui.label("·");
            ui.label(format!("{} blocks, {} objects", room::blocks(&it, r).len(), it.rooms[r].objs.len()));
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tower() -> IsoItem {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/cogwhistle/gfx/cogwhistle.zxa")).unwrap();
        let doc = zx_assets::text::parse(&text).unwrap();
        IsoItem::from_doc(&doc, "tower").unwrap().unwrap()
    }

    #[test]
    fn pick_finds_floor_cells_and_stack_tops() {
        let it = tower();
        // the floor cell 4, 4's middle: x = y = 54 projects to (96, 118)
        assert_eq!(pick(&it, 0, 96.0, 118.0), Some((4, 4)));
        // the landing's stack of two at 2, 2: its top's middle (30, 30, 24)
        assert_eq!(pick(&it, 0, 96.0, 64.0 + 30.0 - 24.0), Some((2, 2)));
        assert_eq!(pick(&it, 0, 2.0, 2.0), None, "outside the room");
    }

    #[test]
    fn stacking_and_placing_edit_the_room() {
        let mut it = tower();
        assert!(stack(&mut it, 0, 0, 0, 's', true));
        assert!(stack(&mut it, 0, 0, 0, 's', true));
        assert_eq!(it.rooms[0].cells[0][0], ('s', 2));
        assert!(!stack(&mut it, 0, 0, 0, 'c', true), "one type a stack");
        assert!(stack(&mut it, 0, 0, 0, 's', false));
        assert_eq!(it.rooms[0].cells[0][0], ('s', 1));
        // a crate on the stack: z 12, centred in the cell
        let n = it.rooms[0].objs.len();
        assert!(place(&mut it, 0, 0, 0, 'c'));
        assert_eq!(it.rooms[0].objs.last(), Some(&Placed { key: 'c', x: 0, y: 0, z: 12 }));
        assert!(clear_objs(&mut it, 0, 0, 0));
        assert_eq!(it.rooms[0].objs.len(), n);
        // the checks see a crate pushed into a block
        it.rooms[0].objs.push(Placed { key: 'c', x: 26, y: 26, z: 0 });
        assert!(room::checks(&zx_assets::model::Document::default(), &it).iter().any(|c| c.error && c.text.contains("interpenetrate")));
    }

    #[test]
    fn unproject_inverts_the_kit_projection() {
        for (x, y, z) in [(0.0, 0.0, 0.0), (50.0, 20.0, 12.0), (95.0, 95.0, 36.0)] {
            let (px, py) = (x - y + CX as f32, (x + y) / 2.0 - z + CY as f32);
            assert_eq!(unproject(px, py, z), (x, y));
        }
    }
}
