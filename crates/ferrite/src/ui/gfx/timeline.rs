//! The one `Timeline` widget (UX.md §12.15): a ruler of ticks at the
//! asset's update rate, a frame row (holds are bars, the selected frame
//! marked with ▶ and a frame, not colour alone), keyframe rows (diamonds
//! ◆, filled when selected, lines between keys), the loop range in
//! brackets, the playhead. Clicking a frame selects it; clicking or
//! dragging on the ruler scrubs; Ctrl+wheel zooms. Durations read
//! "6 f · 120 ms". Animation uses it now; tile animation, attribute
//! effects and cutscenes (U5.x) will too. U5.3's animation studio edits
//! keys on it ([`timeline_keys`]: pick, drag, double-click to add).

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

use crate::ui::theme;

/// A span of the frame row.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub label: String,
    pub start: u32,
    pub len: u32,
    pub selected: bool,
}

/// A keyframe row.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyRow {
    pub name: String,
    /// (tick, selected).
    pub keys: Vec<(u32, bool)>,
}

pub struct Timeline<'a> {
    pub id: &'a str,
    pub spans: &'a [Span],
    pub rows: &'a [KeyRow],
    pub playhead: u32,
    pub duration: u32,
    pub loop_range: Option<(u32, u32)>,
    pub fps: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A span was clicked.
    Select(usize),
    /// The ruler was clicked or dragged: go to this tick.
    Scrub(u32),
}

/// "6 f · 120 ms" (§12.13: ms under a second, then s).
pub fn duration_text(frames: u32, fps: u8) -> String {
    let ms = frames as f32 * 1000.0 / fps.max(1) as f32;
    let t = if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.1} s", ms / 1000.0) };
    format!("{frames} f · {t}")
}

const RULER: f32 = 18.0;
const ROW: f32 = 26.0;
const LABEL_W: f32 = 64.0;

/// What happened to a key (U5.3: keys are edited on the timeline).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEvent {
    /// A diamond was clicked: (row, key).
    Pick(usize, usize),
    /// A diamond was dragged to another tick (on release).
    Move(usize, usize, u32),
    /// A row was double-clicked here: a new key.
    Add(usize, u32),
}

/// The widget; `zoom`: points a tick (kept by the caller; 0 fits the
/// animation to the width).
pub fn timeline(ui: &mut egui::Ui, tl: &Timeline<'_>, zoom: &mut f32) -> Vec<Event> {
    timeline_keys(ui, tl, zoom, None)
}

/// The widget with editable keys (U5.3): clicks on diamonds pick them,
/// drags move them, a double click on a key row adds one; those come
/// back in `keys` (the frame row and the ruler work as in [`timeline`]).
pub fn timeline_keys(ui: &mut egui::Ui, tl: &Timeline<'_>, zoom: &mut f32, mut keys: Option<&mut Vec<KeyEvent>>) -> Vec<Event> {
    let mut out = Vec::new();
    let ticks = tl.duration.max(1) + 4;
    let rows = 1 + tl.rows.len();
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("{} fps", tl.fps)).small().color(theme::TEXT_WEAK)).on_hover_text("The game's update rate: one tick a game frame");
        ui.label(egui::RichText::new(duration_text(tl.duration, tl.fps)).small()).on_hover_text("The whole animation, to its loop or end");
        if let Some((a, b)) = tl.loop_range {
            ui.label(egui::RichText::new(format!("loop [{a}–{b}) · {}", duration_text(b - a, tl.fps))).small().color(theme::TEXT_WEAK));
        }
    });
    // Zoom 0: fit the whole animation in the width (until Ctrl+wheel).
    let fit = ((ui.available_width() - LABEL_W - 8.0) / ticks as f32).clamp(4.0, 40.0);
    let z = if *zoom > 0.0 { *zoom } else { fit };
    egui::ScrollArea::horizontal().id_salt((tl.id, "scroll")).show(ui, |ui| {
        let width = LABEL_W + ticks as f32 * z;
        let height = RULER + rows as f32 * ROW;
        let (rect, resp) = ui.allocate_exact_size(vec2(width.max(ui.available_width()), height), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::BG_FIELD);
        let x_of = |t: f32| rect.left() + LABEL_W + t * z;
        let t_of = |x: f32| ((x - rect.left() - LABEL_W) / z).max(0.0) as u32;
        let font = FontId::proportional(theme::MIN_TEXT);

        // The ruler: a tick a frame, numbers every 10 (5 when zoomed in).
        let every = if z >= 14.0 { 5 } else { 10 };
        for t in 0..=ticks {
            let x = x_of(t as f32);
            let long = t % every == 0;
            p.line_segment([pos2(x, rect.top() + if long { 4.0 } else { 11.0 }), pos2(x, rect.top() + RULER)], Stroke::new(1.0, theme::LINE));
            if long {
                p.text(pos2(x + 2.0, rect.top() + 1.0), Align2::LEFT_TOP, t.to_string(), font.clone(), theme::TEXT_WEAK);
            }
        }
        if let Some((a, b)) = tl.loop_range {
            let (xa, xb) = (x_of(a as f32), x_of(b as f32));
            let y = rect.top() + RULER - 3.0;
            let s = Stroke::new(2.0, theme::ACCENT_TEXT);
            p.line_segment([pos2(xa, y), pos2(xb, y)], s);
            p.text(pos2(xa, y), Align2::CENTER_CENTER, "[", FontId::monospace(14.0), theme::ACCENT_TEXT);
            p.text(pos2(xb, y), Align2::CENTER_CENTER, "]", FontId::monospace(14.0), theme::ACCENT_TEXT);
        }

        // The frame row: a bar a hold.
        let row_rect = |r: usize| Rect::from_min_size(pos2(rect.left(), rect.top() + RULER + r as f32 * ROW), vec2(rect.width(), ROW));
        p.text(row_rect(0).left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, "frames", font.clone(), theme::TEXT_WEAK);
        let mut span_rects = Vec::new();
        for s in tl.spans {
            let r = Rect::from_min_max(pos2(x_of(s.start as f32) + 1.0, row_rect(0).top() + 3.0), pos2(x_of((s.start + s.len) as f32) - 1.0, row_rect(0).bottom() - 3.0));
            p.rect_filled(r, 3.0, if s.selected { theme::ACCENT } else { theme::BG_CONTROL });
            if s.selected {
                p.rect_stroke(r, 3.0, Stroke::new(2.0, theme::TEXT_STRONG), StrokeKind::Inside);
            }
            let text = if s.selected { format!("▶{}", s.label) } else { s.label.clone() };
            let g = p.layout_no_wrap(text, font.clone(), theme::TEXT_STRONG);
            if g.size().x + 6.0 <= r.width() {
                p.galley(pos2(r.left() + 3.0, r.center().y - g.size().y / 2.0), g, theme::TEXT_STRONG);
            }
            span_rects.push(r);
        }

        // Keyframe rows: diamonds, lines between keys.
        for (k, row) in tl.rows.iter().enumerate() {
            let rr = row_rect(k + 1);
            p.text(rr.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, &row.name, font.clone(), theme::TEXT_WEAK);
            let y = rr.center().y;
            for w in row.keys.windows(2) {
                p.line_segment([pos2(x_of(w[0].0 as f32 + 0.5), y), pos2(x_of(w[1].0 as f32 + 0.5), y)], Stroke::new(1.5, theme::TEXT_WEAK));
            }
            for &(t, sel) in &row.keys {
                diamond(&p, pos2(x_of(t as f32 + 0.5), y), 6.0, sel);
            }
        }

        // Key editing (U5.3): the diamond under the pointer when a press
        // starts is dragged; it moves on release.
        if let Some(kev) = keys.as_deref_mut() {
            let drag_id = egui::Id::unique((tl.id, "key-drag"));
            let hit = |pos: Pos2| -> Option<(usize, usize)> {
                for (k, row) in tl.rows.iter().enumerate() {
                    let y = row_rect(k + 1).center().y;
                    for (j, &(t, _)) in row.keys.iter().enumerate() {
                        if (pos.x - x_of(t as f32 + 0.5)).abs() <= 7.0 && (pos.y - y).abs() <= 8.0 {
                            return Some((k, j));
                        }
                    }
                }
                None
            };
            if resp.drag_started()
                && let Some(pos) = resp.interact_pointer_pos()
                && let Some(h) = hit(pos)
            {
                ui.memory_mut(|m| m.data.insert_temp(drag_id, h));
            }
            let dragging: Option<(usize, usize)> = ui.memory(|m| m.data.get_temp(drag_id));
            if let (Some((k, j)), Some(pos)) = (dragging, resp.interact_pointer_pos().or(resp.hover_pos())) {
                let to = t_of(pos.x).min(tl.duration.saturating_sub(1).max(1) + 3);
                diamond(&p, pos2(x_of(to as f32 + 0.5), row_rect(k + 1).center().y), 7.0, true);
                if resp.drag_stopped() {
                    ui.memory_mut(|m| m.data.remove::<(usize, usize)>(drag_id));
                    if tl.rows[k].keys.get(j).is_some_and(|&(t, _)| t != to) {
                        kev.push(KeyEvent::Move(k, j, to));
                    }
                }
            }
            if let Some(pos) = resp.interact_pointer_pos() {
                if resp.double_clicked() && pos.y > row_rect(1).top() && pos.x >= rect.left() + LABEL_W {
                    let k = ((pos.y - row_rect(1).top()) / ROW) as usize;
                    if k < tl.rows.len() && hit(pos).is_none() {
                        kev.push(KeyEvent::Add(k, t_of(pos.x)));
                    }
                } else if resp.clicked()
                    && let Some((k, j)) = hit(pos)
                {
                    kev.push(KeyEvent::Pick(k, j));
                }
            }
        }

        // The playhead.
        let x = x_of(tl.playhead as f32 + 0.5);
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(2.0, theme::YELLOW));
        p.add(egui::Shape::convex_polygon(vec![pos2(x - 5.0, rect.top()), pos2(x + 5.0, rect.top()), pos2(x, rect.top() + 7.0)], theme::YELLOW, Stroke::NONE));

        // Input: frames, scrubbing, Ctrl+wheel zoom.
        if let Some(pos) = resp.interact_pointer_pos() {
            let on_ruler = pos.y < rect.top() + RULER;
            if resp.clicked() && !on_ruler {
                if let Some(i) = span_rects.iter().position(|r| r.expand2(vec2(0.0, 3.0)).contains(pos)) {
                    out.push(Event::Select(i));
                }
            } else if (resp.clicked() || resp.dragged()) && (on_ruler || resp.dragged()) && pos.x >= rect.left() + LABEL_W && !ui.memory(|m| m.data.get_temp::<(usize, usize)>(egui::Id::unique((tl.id, "key-drag"))).is_some()) {
                out.push(Event::Scrub(t_of(pos.x).min(tl.duration.saturating_sub(1))));
            }
        }
        if resp.hovered() {
            let (ctrl, wheel) = ui.input(|i| (i.modifiers.command, i.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum::<f32>()));
            if ctrl && wheel != 0.0 {
                *zoom = (z * if wheel > 0.0 { 1.25 } else { 0.8 }).clamp(4.0, 40.0);
            }
        }
        let label = format!("Timeline: {} frames, playhead at {}", tl.spans.len(), tl.playhead);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &label));
    });
    out
}

fn diamond(p: &egui::Painter, c: Pos2, r: f32, filled: bool) {
    let pts = vec![pos2(c.x, c.y - r), pos2(c.x + r, c.y), pos2(c.x, c.y + r), pos2(c.x - r, c.y)];
    let fill = if filled { theme::ORANGE } else { Color32::TRANSPARENT };
    p.add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.5, theme::ORANGE)));
}
