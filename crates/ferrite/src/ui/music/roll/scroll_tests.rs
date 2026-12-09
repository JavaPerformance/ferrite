use super::{Out, RollView};
use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect, Role, Vec2, pos2, vec2};
use zx_music::{Note, Pattern, Song};

struct Desk {
    ctx: egui::Context,
    roll: RollView,
    song: Song,
    row: usize,
    playing: Option<usize>,
    edits: usize,
    horizontal_bar: Rect,
    follow_button: Rect,
    grid: Rect,
    ruler_rows: Vec<usize>,
}

impl Desk {
    fn new() -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut desk = Self {
            ctx,
            roll: RollView { low: 0, high: 95, fit: false, ..Default::default() },
            song: Song { patterns: vec![Pattern::new(256)], ..Default::default() },
            row: 0,
            playing: None,
            edits: 0,
            horizontal_bar: Rect::NOTHING,
            follow_button: Rect::NOTHING,
            grid: Rect::NOTHING,
            ruler_rows: Vec::new(),
        };
        desk.settle();
        desk
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = egui::RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640.0, 320.0))),
            ..Default::default()
        };
        let mut out = Out::default();
        let mut frame = self.ctx.run_ui(input, |ui| {
            self.roll.ui(ui, &self.song, 0, &mut self.row, self.playing, &mut 1, &mut out);
        });
        frame.textures_delta.clear();
        if let Some(edit) = out.edit {
            edit(&mut self.song);
            self.edits += 1;
        }
        for (_, node) in frame.platform_output.accesskit_update.unwrap().nodes {
            let Some(b) = node.bounds() else { continue };
            let rect = Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32));
            if node.role() == Role::ScrollBar && rect.width() > rect.height() {
                self.horizontal_bar = rect;
            }
            if node.label() == Some("Piano roll grid") {
                self.grid = rect;
            }
            if node.label() == Some("Follow playback") {
                self.follow_button = rect;
            }
        }
        // Read the row numbers actually painted above the visible grid. A
        // stored scroll position alone cannot prove the playhead is on screen.
        self.ruler_rows = frame
            .shapes
            .iter()
            .filter_map(|shape| {
                let egui::epaint::Shape::Text(text) = &shape.shape else { return None };
                let center = text.visual_bounding_rect().center();
                (self.grid.x_range().contains(center.x)
                    && (self.grid.top() - 20.0..self.grid.top()).contains(&center.y)
                    && shape.clip_rect.contains(center))
                .then(|| text.galley.text().parse().ok())
                .flatten()
            })
            .collect();
    }

    fn settle(&mut self) {
        // Wheel smoothing and native scrollbars may finish on a later frame.
        for _ in 0..35 {
            self.frame(vec![]);
        }
    }

    fn wheel(&mut self, at: Pos2, delta: Vec2, source: MouseWheelSource) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta,
            source,
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        }]);
        self.settle();
    }

    fn press(&mut self, at: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(at),
            Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
        ]);
    }

    fn click(&mut self, at: Pos2) {
        self.press(at, true);
        self.press(at, false);
        self.frame(vec![]);
    }

    fn note(&self) -> u8 {
        match self.song.patterns[0].rows[self.row].cells[0].note {
            Note::On(pitch) => pitch,
            other => panic!("expected a note at row {}, got {other:?}", self.row),
        }
    }
}

#[test]
fn ruler_wheel_moves_time_and_grid_wheel_moves_pitch_without_changing_the_song() {
    let mut d = Desk::new();
    let at = d.grid.center();
    d.click(at);
    let (first_row, first_pitch) = (d.row, d.note());
    let before = d.song.clone();
    let initial = d.roll.offset;
    d.wheel(pos2(at.x, d.grid.top() - 8.0), vec2(0.0, -260.0), MouseWheelSource::Wheel);
    assert!(d.roll.offset.x > initial.x + 80.0);
    assert_eq!(d.roll.offset.y, initial.y);
    assert_eq!((d.row, d.edits), (first_row, 1));
    assert_eq!(d.song, before);
    d.click(at);
    assert!(d.row > first_row + 3);
    assert_eq!(d.note(), first_pitch);

    // Return in time with a native horizontal trackpad gesture.
    d.wheel(at, vec2(1000.0, 0.0), MouseWheelSource::Trackpad);
    assert!(d.roll.offset.x <= 1.0);
    let pitch_scroll = d.roll.offset.y;
    d.wheel(at, vec2(0.0, -190.0), MouseWheelSource::Wheel);
    assert!(d.roll.offset.y > pitch_scroll + 40.0);
    assert!(d.roll.offset.x <= 1.0);
    d.click(at);
    assert_eq!(d.row, first_row);
    assert!(d.note() < first_pitch);
    assert_eq!(d.edits, 3);
}

#[test]
fn dragging_the_scrollbar_can_reach_both_ends_without_editing() {
    let mut d = Desk::new();
    let bar = d.horizontal_bar;
    assert!(bar.is_positive(), "missing timeline scrollbar");
    let left = pos2(bar.left() + 3.0, bar.center().y);
    let right = pos2(bar.right() - 3.0, bar.center().y);
    d.press(left, true);
    d.frame(vec![Event::PointerMoved(right)]);
    d.press(right, false);
    d.settle();
    let at = pos2(530.0, 180.0);
    assert!(d.roll.offset.x > 1000.0);
    assert_eq!((d.row, d.edits), (0, 0));
    d.click(at);
    assert!(d.row > 230, "expected last page, drew row {}", d.row);
    d.press(right, true);
    d.frame(vec![Event::PointerMoved(left)]);
    d.press(left, false);
    d.settle();
    assert!(d.roll.offset.x <= 1.0);
    assert_eq!(d.edits, 1);
}

#[test]
fn playback_pages_forward_and_loops_while_manual_browsing_holds_its_place() {
    let mut d = Desk::new();
    d.playing = Some(250);
    d.settle();
    let last_page = d.roll.offset.x;
    assert!(last_page > 1000.0, "transport must reveal a late starting row");
    assert!(d.ruler_rows.iter().any(|&row| row >= 244), "visible ruler: {:?}", d.ruler_rows);
    d.playing = Some(0);
    d.settle();
    assert!(d.roll.offset.x <= 1.0, "a loop must reveal row zero");
    assert!(d.ruler_rows.contains(&0), "visible ruler: {:?}", d.ruler_rows);
    d.wheel(d.grid.center(), vec2(0.0, -100.0), MouseWheelSource::Wheel);
    assert!(d.roll.follow, "pitch browsing must leave the playhead free to follow");
    d.wheel(pos2(d.grid.center().x, d.grid.top() - 8.0), vec2(0.0, -250.0), MouseWheelSource::Wheel);
    assert!(!d.roll.follow);
    let manual = d.roll.offset;
    assert!(manual.x > 80.0);
    d.playing = Some(250);
    d.settle();
    assert_eq!(d.roll.offset, manual);
    assert!(d.follow_button.is_positive());
    d.click(d.follow_button.center());
    d.settle();
    assert!(d.roll.follow);
    assert!((d.roll.offset.x - last_page).abs() < 1.0);
    assert_eq!((d.row, d.edits), (0, 0));
}
