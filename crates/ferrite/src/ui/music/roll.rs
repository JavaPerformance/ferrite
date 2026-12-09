//! The piano roll (U6.1): the tracker's pattern drawn as notes on a time
//! grid. It reads and edits the same song (zx_music::roll), so an edit in
//! either view is in the other at once. Click to draw a note in the chosen
//! channel, drag a note to move it, right-click to delete it.

use egui::{Color32, RichText, Stroke};
use zx_music::Song;
use zx_music::roll::{RollNote, add_note, move_note, pattern_notes, remove_note};

use super::tracker::Out;

mod sounds;

/// Channel colours (A, B, C), also used by the scopes.
pub const CHAN_COLOURS: [Color32; 6] = [
    Color32::from_rgb(235, 110, 100),
    Color32::from_rgb(110, 205, 120),
    Color32::from_rgb(110, 160, 240),
    Color32::from_rgb(240, 170, 90),
    Color32::from_rgb(170, 230, 110),
    Color32::from_rgb(170, 130, 240),
];

const KEY_W: f32 = 44.0;
const RULER_H: f32 = 20.0;
const PITCH_COUNT: u8 = 96;

pub struct RollView {
    pub(super) follow: bool,
    offset: egui::Vec2,
    position: Option<(usize, usize)>,
    fitted_note_height: Option<f32>,
    /// The channel new notes go to.
    pub chan: usize,
    /// Rows a drawn note lasts.
    pub len: usize,
    /// Lowest and highest note shown.
    pub low: u8,
    pub high: u8,
    /// Fit the view to the pattern's notes.
    pub fit: bool,
    drag: Option<(usize, usize, egui::Pos2)>,
}

impl Default for RollView {
    fn default() -> Self {
        RollView {
            chan: 0, len: 2, low: 24, high: 72, fit: true, follow: true, drag: None,
            offset: egui::Vec2::ZERO, position: None, fitted_note_height: None,
        }
    }
}

/// The edit a click at (row, note) makes: a closure for the studio.
pub fn draw_edit(pat: usize, chan: usize, row: usize, len: usize, note: u8, sample: u8) -> Box<dyn FnOnce(&mut Song)> {
    Box::new(move |s: &mut Song| {
        if let Some(p) = s.patterns.get_mut(pat) {
            add_note(p, chan, row, len, note, Some(sample));
        }
    })
}

pub fn move_edit(pat: usize, chan: usize, row: usize, new_row: usize, note: u8) -> Box<dyn FnOnce(&mut Song)> {
    Box::new(move |s: &mut Song| {
        if let Some(p) = s.patterns.get_mut(pat) {
            move_note(p, chan, row, new_row, note);
        }
    })
}

pub fn remove_edit(pat: usize, chan: usize, row: usize) -> Box<dyn FnOnce(&mut Song)> {
    Box::new(move |s: &mut Song| {
        if let Some(p) = s.patterns.get_mut(pat) {
            remove_note(p, chan, row);
        }
    })
}

impl RollView {
    pub(super) fn reset_viewport(&mut self) {
        self.position = None;
        self.fitted_note_height = None;
        self.offset = egui::Vec2::ZERO;
        self.drag = None;
    }

    /// The roll of the pattern at order position `pos`; `cursor` the
    /// tracker's row, `playing` the row heard now.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        song: &Song,
        pos: usize,
        cursor: &mut usize,
        playing: Option<usize>,
        sample: &mut u8,
        out: &mut Out,
    ) {
        let pat = song.order.get(pos).copied().unwrap_or(0) as usize;
        let Some(pattern) = song.patterns.get(pat) else { return };
        let notes = pattern_notes(pattern);
        let position_changed = self.position != Some((pos, pat));
        if position_changed {
            self.reset_viewport();
            self.position = Some((pos, pat));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("Pattern {pat:02} (position {pos})")).strong());
            ui.separator();
            ui.label("Draw in");
            for c in 0..3 {
                let t = RichText::new(format!("{}", ['A', 'B', 'C'][c])).color(CHAN_COLOURS[c]).strong();
                ui.selectable_value(&mut self.chan, c, t);
            }
            sounds::picker(ui, song, sample, out);
            ui.label("Length");
            ui.add(egui::DragValue::new(&mut self.len).range(1..=64).suffix(" rows"));
            ui.checkbox(&mut self.follow, "Follow playback").on_hover_text("Keep the playing row in view");
            ui.checkbox(&mut self.fit, "Fit notes").on_hover_text("Frame the pattern’s pitches; scroll to reach any note");
            if !self.fit {
                ui.label("Range");
                ui.add(egui::DragValue::new(&mut self.low).range(0..=94).custom_formatter(|v, _| zx_music::note_name(v as u8)));
                ui.add(egui::DragValue::new(&mut self.high).range(1..=95).custom_formatter(|v, _| zx_music::note_name(v as u8)));
                self.high = self.high.max(self.low + 1);
            }
            ui.add(egui::Label::new(RichText::new("Scroll on notes for pitch or on the ruler for time").small()).extend())
                .on_hover_text("Shift+wheel also scrolls time. Click to draw a note, drag to move it, or right-click to delete it.");
        });
        let rows = pattern.rows.len();
        if rows == 0 {
            return;
        }
        // Keep the scrollbars outside the canvas, even when the pointer is elsewhere.
        let mut scroll_style = egui::style::ScrollStyle::solid();
        scroll_style.bar_width = 10.0;
        // The roll clamps its own offset when a new song changes the pitch scale.
        scroll_style.kinetic.rubber_band = false;
        ui.spacing_mut().scroll = scroll_style;
        let outer = ui.available_rect_before_wrap();
        let view_size = (outer.size() - egui::Vec2::splat(scroll_style.allocated_width())).max(egui::Vec2::ZERO);
        if view_size.x <= KEY_W || view_size.y <= RULER_H {
            return;
        }
        let grid_size = view_size - egui::vec2(KEY_W, RULER_H);
        let row_w = (grid_size.x / rows as f32).clamp(20.0, 40.0);
        // Fit sets the scale and initial position. All eight octaves remain
        // available for painting and scrolling on the fitted roll.
        if self.fit && self.fitted_note_height.is_none() {
            let lo = notes.iter().map(|n| n.note).min().unwrap_or(36);
            let hi = notes.iter().map(|n| n.note).max().unwrap_or(47);
            self.low = lo.saturating_sub(3).min(83);
            self.high = (hi + 3).clamp(self.low + 12, 95);
        }
        let span = f32::from(self.high - self.low + 1);
        let min_height = if self.fit { 10.0 } else { 14.0 };
        let note_h = (grid_size.y / span).clamp(min_height, 22.0);
        let (low, high) = if self.fit { (0, PITCH_COUNT - 1) } else { (self.low, self.high) };
        let size = egui::vec2(KEY_W + row_w * rows as f32, RULER_H + note_h * f32::from(high - low + 1));
        let max_offset = (size - view_size).max(egui::Vec2::ZERO);
        if self.fit {
            if let Some(previous) = self.fitted_note_height {
                // Preserve the user's pitch position when the window changes size.
                self.offset.y *= note_h / previous;
            } else {
                self.offset.y = (f32::from(high - self.high) + span * 0.5) * note_h - grid_size.y * 0.5;
            }
            self.fitted_note_height = Some(note_h);
        } else if self.fitted_note_height.take().is_some() {
            self.offset.y = 0.0;
        }
        self.offset = self.offset.clamp(egui::Vec2::ZERO, max_offset);

        let view = egui::Rect::from_min_size(outer.min, view_size);
        if ui.rect_contains_pointer(view) {
            let scroll = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta));
            let on_ruler = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| p.y < outer.top() + RULER_H));
            let delta = if on_ruler { egui::vec2(scroll.x + scroll.y, 0.0) } else { scroll };
            let next = (self.offset - delta).clamp(egui::Vec2::ZERO, max_offset);
            if playing.is_some() && (next.x - self.offset.x).abs() > f32::EPSILON {
                self.follow = false;
            }
            self.offset = next;
        }
        if self.follow && self.drag.is_none() && let Some(row) = playing.filter(|&r| r < rows) {
            let x = row as f32 * row_w;
            if x < self.offset.x || x + row_w > self.offset.x + grid_size.x {
                self.offset.x = (x - grid_size.x * 0.2).clamp(0.0, max_offset.x);
            }
        }

        let output = egui::ScrollArea::both()
            .id_salt("roll")
            .auto_shrink([false, false])
            .min_scrolled_width(1.0)
            .min_scrolled_height(1.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .scroll_source(egui::scroll_area::ScrollSource::SCROLL_BAR)
            .scroll_offset(self.offset)
            .show_viewport(ui, |ui, viewport| {
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let view = egui::Rect::from_min_size(rect.min + viewport.min.to_vec2(), viewport.size());
                let grid_view = egui::Rect::from_min_max(view.min + egui::vec2(KEY_W, RULER_H), view.max);
                let resp = ui.interact(grid_view, ui.make_persistent_id("roll-grid"), egui::Sense::click_and_drag());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Grid, true, "Piano roll grid"));
                let p = ui.painter_at(grid_view);
                let keys = ui.painter_at(egui::Rect::from_min_max(egui::pos2(view.left(), grid_view.top()),
                    egui::pos2(grid_view.left(), view.bottom())));
                let ruler = ui.painter_at(egui::Rect::from_min_max(egui::pos2(grid_view.left(), view.top()),
                    egui::pos2(view.right(), grid_view.top())));
                let grid = egui::Rect::from_min_max(rect.min + egui::vec2(KEY_W, RULER_H), rect.max);
                let y_of = |n: u8| grid.top() + (i32::from(high) - i32::from(n)) as f32 * note_h;
                let x_of = |r: usize| grid.left() + r as f32 * row_w;
                let vis = ui.visuals().clone();
                p.rect_filled(grid_view, 0.0, vis.extreme_bg_color);
                // Keys and note lanes.
                for n in low..=high {
                    let black = matches!(n % 12, 1 | 3 | 6 | 8 | 10);
                    let lane = egui::Rect::from_min_max(egui::pos2(grid.left(), y_of(n)), egui::pos2(grid.right(), y_of(n) + note_h));
                    if black {
                        p.rect_filled(lane, 0.0, vis.faint_bg_color);
                    }
                    let key = egui::Rect::from_min_max(egui::pos2(view.left(), lane.top()), egui::pos2(grid_view.left() - 2.0, lane.bottom()));
                    keys.rect_filled(key.shrink2(egui::vec2(0.0, 0.5)), 1.0, if black { Color32::from_gray(40) } else { Color32::from_gray(225) });
                    if n % 12 == 0 && note_h >= 7.0 {
                        keys.text(
                            key.right_center() - egui::vec2(3.0, 0.0),
                            egui::Align2::RIGHT_CENTER,
                            zx_music::note_name(n),
                            egui::FontId::monospace((note_h - 1.0).clamp(8.0, 12.0)),
                            Color32::from_gray(30),
                        );
                        p.line_segment([egui::pos2(grid.left(), lane.bottom()), egui::pos2(grid.right(), lane.bottom())], Stroke::new(1.0, vis.weak_text_color().gamma_multiply(0.4)));
                    }
                }
                // Beats.
                for r in 0..=rows {
                    let strong = r % 16 == 0;
                    if r % 4 == 0 || strong {
                        let x = x_of(r);
                        p.line_segment(
                            [egui::pos2(x, grid.top()), egui::pos2(x, grid.bottom())],
                            Stroke::new(if strong { 1.5 } else { 0.8 }, vis.weak_text_color().gamma_multiply(if strong { 0.6 } else { 0.3 })),
                        );
                        if r < rows {
                            ruler.text(egui::pos2(x + 2.0, view.top() + 1.0), egui::Align2::LEFT_TOP, format!("{r}"), egui::FontId::monospace(10.0), vis.text_color());
                        }
                    }
                }
                // Cursor and playing rows.
                let col_rect = |r: usize| egui::Rect::from_min_max(egui::pos2(x_of(r), grid.top()), egui::pos2(x_of(r + 1), grid.bottom()));
                p.rect_filled(col_rect(*cursor), 0.0, vis.selection.bg_fill.gamma_multiply(0.25));
                if let Some(r) = playing {
                    p.rect_filled(col_rect(r), 0.0, Color32::from_rgba_unmultiplied(80, 200, 100, 50));
                }
                // Notes (the chosen channel on top).
                let mut order: Vec<&RollNote> = notes.iter().collect();
                order.sort_by_key(|n| n.chan == self.chan);
                let note_rect = |n: &RollNote| {
                    egui::Rect::from_min_max(egui::pos2(x_of(n.row) + 1.0, y_of(n.note) + 1.0), egui::pos2(x_of(n.row + n.len) - 1.0, y_of(n.note) + note_h - 1.0))
                };
                for n in &order {
                    if n.note < low || n.note > high {
                        continue;
                    }
                    let r = note_rect(n);
                    let c = CHAN_COLOURS[n.chan];
                    let fill = if n.chan == self.chan { c } else { c.gamma_multiply(0.55) };
                    p.rect_filled(r, 2.0, fill);
                    p.rect_stroke(r, 2.0, Stroke::new(1.0, Color32::from_gray(20)), egui::StrokeKind::Inside);
                    if r.width() > 26.0 && note_h >= 9.0 {
                        p.text(r.left_center() + egui::vec2(2.0, 0.0), egui::Align2::LEFT_CENTER, zx_music::note_name(n.note), egui::FontId::monospace((note_h - 2.0).min(11.0)), Color32::BLACK);
                    }
                }
                if let Some(row) = playing.filter(|&r| r < rows) {
                    let x = x_of(row) + 1.0;
                    p.line_segment([egui::pos2(x, grid_view.top()), egui::pos2(x, view.bottom())],
                        Stroke::new(2.0, Color32::from_rgb(112, 225, 140)));
                }

                // Interaction.
                let hit = |pos: egui::Pos2| -> Option<(usize, u8)> {
                    if !grid_view.contains(pos) || !grid.contains(pos) {
                        return None;
                    }
                    let r = ((pos.x - grid.left()) / row_w).floor() as usize;
                    let n = i32::from(high) - ((pos.y - grid.top()) / note_h).floor() as i32;
                    (r < rows && (0..96).contains(&n)).then_some((r, n as u8))
                };
                let under = |pos: egui::Pos2| order.iter().rev().find(|n| note_rect(n).contains(pos)).map(|n| **n);
                if resp.drag_started_by(egui::PointerButton::Primary)
                    && let Some(pos) = ui.input(|i| i.pointer.press_origin())
                    && let Some(n) = under(pos)
                {
                    self.drag = Some((n.chan, n.row, pos - rect.min.to_vec2()));
                }
                if let Some((chan, row, start)) = self.drag {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let d = (pos - rect.min.to_vec2()) - start;
                        p.rect_stroke(
                            notes.iter().find(|n| n.chan == chan && n.row == row).map(note_rect).unwrap_or(egui::Rect::NOTHING).translate(d),
                            2.0,
                            Stroke::new(2.0, Color32::WHITE),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if resp.drag_stopped() {
                        if let (Some(pos), Some(n)) = (resp.interact_pointer_pos(), notes.iter().find(|n| n.chan == chan && n.row == row)) {
                            let d = (pos - rect.min.to_vec2()) - start;
                            let dr = (d.x / row_w).round() as i32;
                            let dn = (-d.y / note_h).round() as i32;
                            let nr = (n.row as i32 + dr).clamp(0, rows as i32 - 1) as usize;
                            let nn = (n.note as i32 + dn).clamp(0, 95) as u8;
                            if nr != n.row || nn != n.note {
                                out.edit = Some(move_edit(pat, chan, row, nr, nn));
                                *cursor = nr;
                            }
                        }
                        self.drag = None;
                    }
                } else if resp.clicked()
                    && let Some(pos) = resp.interact_pointer_pos()
                    && let Some((r, n)) = hit(pos)
                {
                    *cursor = r;
                    if let Some(old) = under(pos) {
                        self.chan = old.chan;
                        out.preview_note = Some((old.note, old.sample.unwrap_or(*sample), 0));
                    } else {
                        out.edit = Some(draw_edit(pat, self.chan, r, self.len, n, *sample));
                        out.preview_note = Some((n, *sample, 0));
                    }
                } else if resp.secondary_clicked()
                    && let Some(pos) = resp.interact_pointer_pos()
                    && grid_view.contains(pos)
                    && let Some(n) = under(pos)
                {
                    out.edit = Some(remove_edit(pat, n.chan, n.row));
                }
            });
        // Wheel and transport were already applied above. Any further movement
        // here comes from dragging or clicking a native scrollbar.
        let actual = output.state.clamped_offset();
        let max_x = (output.content_size.x - output.inner_rect.width()).max(0.0);
        if playing.is_some() && (actual.x - self.offset.x.min(max_x)).abs() > 0.5 {
            self.follow = false;
        }
        self.offset = actual;
    }
}

#[cfg(test)]
mod scroll_tests;

#[cfg(test)]
mod tests {
    use super::super::tracker::{Tracker, key_name};
    use super::*;
    use zx_music::Note;

    /// One song, two views: a note typed in the tracker is a note of the
    /// roll, a note drawn in the roll is a cell of the tracker.
    #[test]
    fn tracker_and_roll_show_the_same_edit() {
        let mut song = Song::default();
        let mut t = Tracker::default();
        // Tracker: type C-4 (key Z at octave 4) at row 0 of channel A.
        let mut out = Out::default();
        t.type_note_for_test(egui::Key::Z, &song.patterns[0].clone(), &mut out);
        (out.edit.take().unwrap())(&mut song);
        let notes = pattern_notes(&song.patterns[0]);
        assert_eq!(notes.len(), 1);
        assert_eq!((notes[0].chan, notes[0].row, notes[0].note), (0, 0, 36));
        // Roll: draw E-4 on channel B at row 8 for 4 rows.
        draw_edit(0, 1, 8, 4, 40, 1)(&mut song);
        let row8 = super::super::tracker::row_text_for_test(8, &song.patterns[0].rows[8]);
        assert!(row8.contains("E-4"), "{row8}");
        assert!(super::super::tracker::row_text_for_test(12, &song.patterns[0].rows[12]).contains("R--"));
        // Roll: move it; the tracker's cells follow.
        move_edit(0, 1, 8, 10, 43)(&mut song);
        assert_eq!(song.patterns[0].rows[8].cells[1].note, Note::Empty);
        assert_eq!(song.patterns[0].rows[10].cells[1].note, Note::On(43));
        // Roll: delete C-4; the tracker's row 0 is empty again.
        remove_edit(0, 0, 0)(&mut song);
        assert_eq!(song.patterns[0].rows[0].cells[0].note, Note::Empty);
        let _ = key_name(egui::Key::Z);
    }
}
