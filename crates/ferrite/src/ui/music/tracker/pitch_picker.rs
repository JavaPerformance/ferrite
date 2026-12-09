use egui::{Align2, Button, Color32, CursorIcon, FontId, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, vec2};
use zx_music::{Note, note_name};

/// One octave at the selected tracker cell. A pitch click commits the note.
pub(super) fn show(ui: &mut Ui, octave: &mut u8, current: Note) -> Option<Note> {
    *octave = (*octave).clamp(1, 8);
    ui.horizontal(|ui| {
        let down = ui.add_enabled(*octave > 1, Button::new("−"));
        down.widget_info(|| WidgetInfo::labeled(Role::Button, down.enabled(), "Lower octave"));
        if down.on_hover_text("Lower octave").clicked() {
            *octave -= 1;
        }
        ui.label(format!("Octave {octave}"));
        let up = ui.add_enabled(*octave < 8, Button::new("+"));
        up.widget_info(|| WidgetInfo::labeled(Role::Button, up.enabled(), "Higher octave"));
        if up.on_hover_text("Higher octave").clicked() {
            *octave += 1;
        }
    });

    let key_width = 34.0;
    let (piano, _) = ui.allocate_exact_size(vec2(7.0 * key_width, 62.0), Sense::hover());
    let mut choice = None;
    let mut key = |semitone: u8, left: f32, sharp: bool| {
        let pitch = (*octave - 1) * 12 + semitone;
        let label = note_name(pitch);
        let size = if sharp { vec2(key_width * 0.78, 32.0) } else { vec2(key_width, piano.height()) };
        let rect = Rect::from_min_size(piano.left_top() + vec2(left * key_width, 0.0), size).shrink(0.5);
        let response =
            ui.interact(rect, ui.make_persistent_id(("pitch", pitch)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let selected = current == Note::On(pitch);
        response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, &label));
        let (fill, text) = if selected {
            (ui.visuals().selection.bg_fill, ui.visuals().selection.stroke.color)
        } else if sharp {
            (Color32::from_gray(35), Color32::WHITE)
        } else {
            (Color32::from_gray(235), Color32::from_gray(25))
        };
        ui.painter().rect_filled(rect, 2.0, fill);
        if response.hovered() || response.has_focus() {
            ui.painter().rect_stroke(rect, 2.0, Stroke::new(2.0, ui.visuals().hyperlink_color), StrokeKind::Inside);
        }
        ui.painter().text(
            rect.center_bottom() - vec2(0.0, 4.0),
            Align2::CENTER_BOTTOM,
            label,
            FontId::monospace(12.0),
            text,
        );
        if response.clicked() {
            choice = Some(Note::On(pitch));
        }
    };
    for (index, semitone) in [0, 2, 4, 5, 7, 9, 11].into_iter().enumerate() {
        key(semitone, index as f32, false);
    }
    // Black keys lie across the joins between the corresponding white keys.
    for (join, semitone) in [(1, 1), (2, 3), (4, 6), (5, 8), (6, 10)] {
        key(semitone, join as f32 - 0.39, true);
    }
    ui.horizontal(|ui| {
        if ui.button("Clear").on_hover_text("Remove this row’s note").clicked() {
            choice = Some(Note::Empty);
        }
        if ui.button("Note off").on_hover_text("Silence this channel at this row").clicked() {
            choice = Some(Note::Off);
        }
    });
    choice
}
