use super::super::MusicStudio;
use super::Out;
use egui::{Event, Modifiers, PointerButton, Pos2};
use std::collections::HashMap;
use zx_music::Note;

/// Exercise the painted tracker using pointer events at each visible control's actual bounds.
#[derive(Default)]
struct Desk {
    ctx: egui::Context,
    music: MusicStudio,
    controls: HashMap<String, egui::Rect>,
    previews: Vec<(u8, u8, u8)>,
}

impl Desk {
    fn new() -> Self {
        let mut desk = Self::default();
        desk.ctx.enable_accesskit();
        desk.frame(vec![]);
        desk.frame(vec![]);
        desk
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(880.0, 640.0))),
            events,
            ..Default::default()
        };
        let mut out = Out::default();
        let mut frame = self.ctx.run_ui(input, |ui| {
            ui.label("Outside pattern");
            self.music.keyboard_strip(ui);
            self.music.tracker.grid(ui, &self.music.song, None, &mut out);
        });
        frame.textures_delta.clear();
        self.previews.extend(out.preview_note);
        self.music.apply(out);
        self.controls = frame
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .into_iter()
            .filter_map(|(_, node)| {
                let label = node.label().or(node.value())?;
                let bounds = node.bounds()?;
                let rect = egui::Rect::from_min_max(
                    egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                    egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                );
                Some((label.to_owned(), rect))
            })
            .collect();
    }

    fn click(&mut self, label: &str, button: PointerButton) {
        let pos =
            self.controls.get(label).unwrap_or_else(|| panic!("missing {label}: {:?}", self.controls.keys())).center();
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }
        self.frame(vec![]);
    }
}

#[test]
fn mouse_pitches_edit_only_the_selected_cell_and_undo_cleanly() {
    use PointerButton::{Primary, Secondary};
    let mut desk = Desk::new();
    let target = "Channel B row 1 note";
    let before = desk.music.song.clone();
    desk.click(target, Primary);
    assert!(desk.music.undo.is_empty());
    desk.click("C#4", Primary);
    let cell = &desk.music.song.patterns[0].rows[1].cells[1];
    assert_eq!((cell.note, cell.sample), (Note::On(37), Some(1)));
    assert_eq!(desk.previews, [(37, 1, 0)]);
    assert!(!desk.controls.contains_key("Note off"));

    // Changing the pitch of an instrumented note must keep its other commands.
    let cell = &mut desk.music.song.patterns[0].rows[1].cells[1];
    cell.sample = Some(2);
    cell.ornament = Some(3);
    cell.volume = Some(7);
    let instrumented = desk.music.song.clone();
    desk.click(target, Primary);
    desk.click("Higher octave", Primary);
    desk.click("F-5", Primary);
    let mut expected = instrumented.clone();
    expected.patterns[0].rows[1].cells[1].note = Note::On(53);
    assert_eq!(desk.music.song, expected);
    assert_eq!(desk.music.undo.len(), 2);

    desk.click(target, Primary);
    desk.click("Note off", Primary);
    assert_eq!(desk.music.song.patterns[0].rows[1].cells[1].note, Note::Off);
    desk.click(target, Secondary);
    assert_eq!(desk.music.song.patterns[0].rows[1].cells[1].note, Note::Empty);
    for _ in 0..2 {
        desk.music.undo();
    }
    assert_eq!(desk.music.song, expected);
    desk.music.undo();
    assert_eq!(desk.music.song, instrumented);
    desk.music.undo();
    assert_eq!(desk.music.song, before);
}

#[test]
fn picker_can_dismiss_clear_and_yield_to_tracker_typing() {
    use PointerButton::Primary;
    let mut desk = Desk::new();
    let before = desk.music.song.clone();
    desk.click("Channel A row 0 note", Primary);
    desk.click("Outside pattern", Primary);
    assert!(!desk.controls.contains_key("Note off"));
    assert_eq!(desk.music.song, before);
    assert!(desk.music.undo.is_empty());

    desk.click("Channel A row 0 note", Primary);
    desk.click("Clear", Primary);
    assert_eq!(desk.music.song.patterns[0].rows[0].cells[0].note, Note::Empty);
    desk.click("Channel C row 1 note", Primary);
    for pressed in [true, false] {
        desk.frame(vec![Event::Key {
            key: egui::Key::X,
            physical_key: Some(egui::Key::X),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }
    desk.frame(vec![]);
    assert_eq!(desk.music.song.patterns[0].rows[1].cells[2].note, Note::On(38));
    assert!(!desk.controls.contains_key("Note off"));
}

#[test]
fn the_desk_piano_writes_to_a_clicked_cell_and_otherwise_auditions() {
    use PointerButton::Primary;
    let mut desk = Desk::new();
    let before = desk.music.song.clone();
    desk.click("Piano keyboard", Primary);
    assert_eq!(desk.music.song, before);
    assert!(desk.music.undo.is_empty());

    desk.click("Channel A row 1 note", Primary);
    desk.click("Piano keyboard", Primary);
    assert!(matches!(desk.music.song.patterns[0].rows[1].cells[0].note, Note::On(_)));
    assert_eq!(desk.music.undo.len(), 1);
    desk.music.undo();
    assert_eq!(desk.music.song, before);
}

#[test]
fn opening_a_pitch_at_the_bottom_keeps_its_cell_under_the_pointer() {
    let mut desk = Desk::new();
    let (_, grid) = desk.controls.iter().find(|(label, _)| label.starts_with("Pattern grid:")).unwrap();
    let (label, bounds) = desk
        .controls
        .iter()
        .filter(|(label, bounds)| label.starts_with("Channel C row ") && grid.contains_rect(**bounds))
        .max_by(|a, b| a.1.bottom().total_cmp(&b.1.bottom()))
        .unwrap();
    let label = label.clone();
    let before = *bounds;
    desk.click(&label, PointerButton::Primary);
    desk.frame(vec![]);
    assert!(desk.controls.contains_key("Note off"));
    assert_eq!(desk.controls[&label], before);
}

#[test]
fn mouse_composition_survives_saving_and_reopening_a_pt3() {
    let mut desk = Desk::new();
    for (cell, pitch) in [("Channel A row 1 note", "C#4"), ("Channel B row 2 note", "F-4")] {
        desk.click(cell, PointerButton::Primary);
        desk.click(pitch, PointerButton::Primary);
    }
    let bytes = zx_music::to_pt3(&desk.music.song).unwrap();
    let path = std::env::temp_dir().join(format!("ferrite-composition-{}.pt3", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();
    let mut reopened = MusicStudio::default();
    reopened.file_opened(path.clone(), std::fs::read(&path).unwrap());
    std::fs::remove_file(path).unwrap();
    assert_eq!(reopened.song.patterns[0].rows[1].cells[0].note, Note::On(37));
    assert_eq!(reopened.song.patterns[0].rows[2].cells[1].note, Note::On(41));
    assert_eq!(zx_music::to_pt3(&reopened.song).unwrap(), bytes);
}
