//! The buffer, the cursor model, undo, IME, find and replace, and the
//! view drawn with a large file.

use super::find::{FindOpts, Matcher, find_matches, replace_all_in};
use super::*;
use egui::{Key, Modifiers};

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const SHIFT: Modifiers = Modifiers::SHIFT;

fn st(text: &str) -> CodeState {
    CodeState::new(text)
}

#[test]
fn buffer_round_trip_and_positions() {
    for t in ["", "a", "a\n", "one\ntwo\n\nthree", "\n\n", "é\nü✓x\n"] {
        let b = Buffer::new(t);
        assert_eq!(b.text(), t);
        assert_eq!(b.len(), t.len());
        for off in 0..=t.len() {
            if t.is_char_boundary(off) {
                assert_eq!(b.offset(b.pos_at(off)), off, "{t:?} @ {off}");
            }
        }
    }
    let mut b = Buffer::new("hello\nworld");
    let e = b.replace(Pos::new(0, 2), Pos::new(1, 3), "XY\nZ");
    assert_eq!(b.text(), "heXY\nZld");
    assert_eq!((e.old_text.as_str(), e.new_end), ("llo\nwor", Pos::new(1, 1)));
    b.replace(e.start, e.new_end, &e.old_text);
    assert_eq!(b.text(), "hello\nworld");
}

/// Several cursors type, delete and paste at once; the carets stay right
/// after edits above them on the same and other lines.
#[test]
fn multi_cursor_edits() {
    let mut s = st("ab\nab\nab");
    s.cursors = Cursors { sels: vec![Sel::caret(Pos::new(0, 1)), Sel::caret(Pos::new(1, 1)), Sel::caret(Pos::new(2, 1))], primary: 0 };
    s.type_text("X", 0.0);
    assert_eq!(s.text(), "aXb\naXb\naXb");
    assert!(s.cursors.sels.iter().all(|c| c.head.col == 2));
    s.newline(0.1);
    assert_eq!(s.text(), "aX\nb\naX\nb\naX\nb");
    assert_eq!(s.cursors.sels.iter().map(|c| c.head).collect::<Vec<_>>(), vec![Pos::new(1, 0), Pos::new(3, 0), Pos::new(5, 0)]);
    s.backspace(false, 0.2);
    s.backspace(false, 0.3);
    assert_eq!(s.text(), "ab\nab\nab");
    // Two carets on one line.
    let mut s = st("x = 1, y = 2");
    s.cursors = Cursors { sels: vec![Sel::caret(Pos::new(0, 1)), Sel::caret(Pos::new(0, 8))], primary: 1 };
    s.type_text("_a", 0.0);
    assert_eq!(s.text(), "x_a = 1, y_a = 2");
    assert_eq!(s.cursors.sels[1].head, Pos::new(0, 12));
    assert_eq!(s.cursors.primary, 1);
    // Paste one line a cursor.
    s.paste("P\nQ\n", 2.0);
    assert_eq!(s.text(), "x_aP = 1, y_aQ = 2");
    // Undo takes back the whole change at every cursor.
    s.undo();
    assert_eq!(s.text(), "x_a = 1, y_a = 2");
    // Overlapping selections merge.
    let mut c = Cursors { sels: vec![Sel::new(Pos::new(0, 0), Pos::new(0, 4)), Sel::new(Pos::new(0, 2), Pos::new(0, 6))], primary: 1 };
    c.normalize();
    assert_eq!(c.sels, vec![Sel::new(Pos::new(0, 0), Pos::new(0, 6))]);
}

#[test]
fn selection_by_word_and_line() {
    let mut s = st("  ld a,(hl) ; load\nnext_line: nop\nend");
    s.click(Pos::new(0, 3), 2, false);
    assert_eq!(s.buf.slice(s.cursors.primary().start(), s.cursors.primary().end()), "ld");
    // Dragging after a double click extends by words.
    s.drag_to(Pos::new(1, 3));
    assert_eq!(s.buf.slice(s.cursors.primary().start(), s.cursors.primary().end()), "ld a,(hl) ; load\nnext_line");
    s.release();
    s.click(Pos::new(1, 2), 3, false);
    assert_eq!(s.buf.slice(s.cursors.primary().start(), s.cursors.primary().end()), "next_line: nop\n");
    s.drag_to(Pos::new(2, 0));
    assert_eq!(s.buf.slice(s.cursors.primary().start(), s.cursors.primary().end()), "next_line: nop\nend");
    // Ctrl+Shift+Right selects by word; Home is smart.
    s.set_caret(Pos::new(0, 7));
    s.key(Key::ArrowRight, Modifiers { shift: true, ..CTRL }, 0.0);
    assert_eq!(s.buf.slice(s.cursors.primary().start(), s.cursors.primary().end()), "(");
    s.key(Key::Home, Modifiers::NONE, 0.0);
    assert_eq!(s.caret(), Pos::new(0, 2));
    s.key(Key::Home, Modifiers::NONE, 0.0);
    assert_eq!(s.caret(), Pos::new(0, 0));
    s.key(Key::End, SHIFT, 0.0);
    assert_eq!(s.cursors.primary().end(), Pos::new(0, 18));
    s.key(Key::A, CTRL, 0.0);
    assert_eq!((s.cursors.primary().start(), s.cursors.primary().end()), (Pos::default(), s.buf.end()));
    // Up and down keep the column through a short line.
    s.set_caret(Pos::new(0, 12));
    s.key(Key::ArrowDown, Modifiers::NONE, 0.0);
    s.key(Key::ArrowDown, Modifiers::NONE, 0.0);
    assert_eq!(s.caret(), Pos::new(2, 3));
    s.key(Key::ArrowUp, Modifiers::NONE, 0.0);
    assert_eq!(s.caret(), Pos::new(1, 12));
}

#[test]
fn undo_grouping() {
    let mut s = st("");
    for (i, c) in "hello".chars().enumerate() {
        s.type_text(&c.to_string(), i as f64 * 0.1);
    }
    // A pause: a new step.
    s.type_text(" world", 3.0);
    assert_eq!(s.history.steps(), 2);
    s.undo();
    assert_eq!(s.text(), "hello");
    s.undo();
    assert_eq!(s.text(), "");
    s.redo();
    s.redo();
    assert_eq!(s.text(), "hello world");
    // A caret move ends a step; deleting groups apart from typing.
    s.key(Key::ArrowLeft, Modifiers::NONE, 3.1);
    s.type_text("!", 3.2);
    s.backspace(false, 3.3);
    s.backspace(false, 3.4);
    assert_eq!(s.text(), "hello word");
    s.undo();
    assert_eq!(s.text(), "hello worl!d", "both deletions in one step");
    s.undo();
    assert_eq!(s.text(), "hello world", "then the !");
    assert_eq!(s.caret(), Pos::new(0, 10));
    // A typed line is one step.
    let mut s = st("");
    s.type_text("a", 0.0);
    s.newline(0.1);
    s.type_text("b", 0.2);
    s.undo();
    assert_eq!(s.text(), "a\n");
    // Undo after the whole text was replaced (an AI proposal, an insert).
    s.set_text("new text", 1.0);
    s.undo();
    assert_eq!(s.text(), "a\n");
    // Indenting a block and back.
    let mut s = st("a\nb\nc");
    s.select(Pos::new(0, 0), Pos::new(2, 1));
    s.key(Key::Tab, Modifiers::NONE, 0.0);
    assert_eq!(s.text(), "\ta\n\tb\n\tc");
    s.key(Key::Tab, SHIFT, 0.1);
    assert_eq!(s.text(), "a\nb\nc");
    s.undo();
    assert_eq!(s.text(), "\ta\n\tb\n\tc");
}

#[test]
fn ime_commit() {
    let mut s = st("ab");
    s.set_caret(Pos::new(0, 1));
    s.ime(&egui::ImeEvent::Preedit { text: "に".into(), active_range_chars: None }, 0.0);
    assert_eq!(s.preedit.as_deref(), Some("に"));
    assert_eq!(s.text(), "ab", "composing does not change the text");
    s.ime(&egui::ImeEvent::Commit("日本".into()), 0.1);
    assert_eq!((s.text(), s.preedit.clone()), ("a日本b", None));
    assert_eq!(s.caret(), Pos::new(0, 7));
    s.key(Key::ArrowLeft, Modifiers::NONE, 0.2);
    assert_eq!(s.caret(), Pos::new(0, 4), "a character, not a byte");
    s.ime(&egui::ImeEvent::DeleteSurrounding { before_chars: 1, after_chars: 0 }, 0.3);
    assert_eq!(s.text(), "a本b");
}

#[test]
fn clipboard_cut_copy_paste() {
    let mut s = st("one\ntwo\nthree");
    s.set_caret(Pos::new(1, 1));
    assert_eq!(s.copy_text(), "two\n", "no selection: the line");
    let cut = s.cut(0.0);
    assert_eq!((cut.as_str(), s.text()), ("two\n", "one\nthree"));
    s.select(Pos::new(0, 0), Pos::new(0, 3));
    s.paste("ONE", 1.0);
    assert_eq!(s.text(), "ONE\nthree");
    s.paste("x\r\ny", 2.0);
    assert_eq!(s.text(), "ONEx\ny\nthree");
}

#[test]
fn find_and_replace() {
    let text = "ld a,1\nLD b,2 ; ld\nfold: ldir";
    let o = FindOpts::default();
    assert_eq!(find_matches(text, "ld", o).len(), 5, "case ignored, inside words too");
    assert_eq!(find_matches(text, "ld", FindOpts { case: true, ..o }).len(), 4);
    assert_eq!(find_matches(text, "ld", FindOpts { word: true, ..o }).len(), 3);
    assert_eq!(find_matches(text, "fo", FindOpts { word: true, ..o }).len(), 0);
    let re = FindOpts { regex: true, ..o };
    assert_eq!(find_matches(text, r"ld [a-c],\d", re).len(), 2);
    assert!(Matcher::new("(", re).is_err(), "a wrong pattern says so");
    let (t, n) = replace_all_in(text, r"ld (\w),(\w+)", re, "ld $2,$1");
    assert_eq!((t.as_str(), n), ("ld 1,a\nld 2,b ; ld\nfold: ldir", 2));
    let (t, n) = replace_all_in(text, "ld", FindOpts { word: true, case: true, ..o }, "LD");
    assert_eq!((t.as_str(), n), ("LD a,1\nLD b,2 ; LD\nfold: ldir", 2));
    // Replace all through the state is one undo step.
    let mut s = st(text);
    let m = Matcher::new("ld", FindOpts { word: true, ..o }).unwrap();
    let found = m.find(s.text(), usize::MAX);
    let changes: Vec<_> = found.iter().map(|&(a, b)| (s.buf.pos_at(a), s.buf.pos_at(b), "LOAD".to_string())).collect();
    s.change(&changes, Kind::Other, 0.0, None);
    assert_eq!(s.text(), "LOAD a,1\nLOAD b,2 ; LOAD\nfold: ldir");
    assert!(s.undo());
    assert_eq!(s.text(), text);
    assert!(!s.history.can_undo());
}

/// The hooks: events for the provider, the demo provider's answers, the
/// completion list's keys.
#[test]
fn hooks_and_demo_provider() {
    let mut s = st("  ld a,1\n  l");
    let mut p = DemoProvider::default();
    s.set_caret(Pos::new(1, 3));
    s.key(Key::Space, CTRL, 0.0);
    let ev = s.take_events();
    assert_eq!(ev, vec![CodeEvent::CompletionRequested(Pos::new(1, 3))]);
    s.popup = p.event(1, &s.buf, &ev[0]);
    let pop = s.popup.clone().unwrap();
    assert_eq!((pop.kind, pop.from), (PopupKind::Completion, Pos::new(1, 2)));
    assert!(pop.items.iter().all(|i| i.label.starts_with('l')));
    // Typing on asks again; Down and Enter insert the second item.
    s.type_text("d", 0.1);
    let ev = s.take_events();
    assert!(matches!(ev.last(), Some(CodeEvent::CompletionRequested(_))));
    s.popup = p.event(1, &s.buf, ev.last().unwrap());
    assert!(s.popup_key(Key::ArrowDown, 0.2));
    let want = s.popup.as_ref().unwrap().items[1].insert.clone();
    assert!(s.popup_key(Key::Enter, 0.3));
    assert_eq!(s.text(), format!("  ld a,1\n  {want}"));
    assert!(s.popup.is_none());
    assert!(matches!(s.take_events().last(), Some(CodeEvent::Changed(_))));
    // Esc closes a list without touching the text.
    s.popup = p.event(1, &s.buf, &CodeEvent::CompletionRequested(Pos::new(1, 3)));
    assert!(s.popup_key(Key::Escape, 0.4));
    assert!(s.popup.is_none());
    // Decorations and gutter cells.
    let b = Buffer::new("nop ; TODO tidy\n; FIXME\n");
    let mut d = Vec::new();
    p.decorations(1, &b, 0..3, &mut d);
    assert_eq!(d.len(), 2);
    assert_eq!((d[0].start, d[0].end, d[0].style), (Pos::new(0, 6), Pos::new(0, 10), DecoStyle::Squiggle));
    assert_eq!(p.gutter_columns(1).len(), 1);
    assert!(p.gutter_cell(1, &b, 0, 0).is_some() && p.gutter_cell(1, &b, 0, 1).is_none());
    // Hover gives the word.
    let h = p.event(1, &b, &CodeEvent::Hovered(Pos::new(0, 1))).unwrap();
    assert!(h.kind == PopupKind::Hover && h.text.starts_with("nop"));
}

// ---- The view in egui ----

fn run(ctx: &egui::Context, s: &mut CodeState, p: &mut dyn CodeProvider, size: egui::Vec2, events: Vec<egui::Event>, t: &mut f64) -> (egui::FullOutput, CodeOutputSummary) {
    run_mode(ctx, s, p, size, events, t, false)
}

/// `lines`: colour a line at a time (as asm), else the whole text (as C).
fn run_mode(
    ctx: &egui::Context,
    s: &mut CodeState,
    p: &mut dyn CodeProvider,
    size: egui::Vec2,
    events: Vec<egui::Event>,
    t: &mut f64,
    lines: bool,
) -> (egui::FullOutput, CodeOutputSummary) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        time: Some(*t),
        events,
        ..Default::default()
    };
    *t += 1.0 / 60.0;
    let mut sum = CodeOutputSummary { rect: egui::Rect::NOTHING, events: Vec::new(), focus_now: false };
    let mut out = ctx.run_ui(raw, |ui| {
        let v = CodeView::new(egui::Id::unique("test-code"), s);
        let h: &dyn Fn(&str, egui::FontId) -> egui::text::LayoutJob = &crate::ui::assembler::highlight_for_asm;
        let v = if lines { v.highlight_lines((0, h)) } else { v.highlight((0, h)) };
        let o = v.provider(p, 1).label("Editor: test").show(ui);
        sum.rect = o.response.rect;
        sum.events = o.events;
        if sum.focus_now {
            o.response.request_focus();
        }
    });
    out.textures_delta.clear();
    (out, sum)
}

struct CodeOutputSummary {
    rect: egui::Rect,
    events: Vec<CodeEvent>,
    focus_now: bool,
}

/// A 20,000-line file: only the lines on screen are laid out, every
/// frame, while it scrolls; the frame time stays small. Colouring the
/// whole text (C, BASIC) happens once per change; asm colours only the
/// lines on screen, also while typing.
#[test]
fn large_file_scrolls_with_bounded_layout() {
    let mut text = String::new();
    for i in 0..20_000 {
        text.push_str(&format!("label{i}: ld a,(ix+{}) ; line {i} of a long file with some text\n", i % 128));
    }
    let size = egui::vec2(900.0, 700.0);
    let rows = (700.0 / 15.0) as usize + 4;
    let mut report = Vec::new();
    for lines in [false, true] {
        let ctx = egui::Context::default();
        let mut s = CodeState::new(&text);
        let mut p = NoProvider;
        let mut t = 0.0;
        let first = std::time::Instant::now();
        run_mode(&ctx, &mut s, &mut p, size, Vec::new(), &mut t, lines);
        let first = first.elapsed();
        let mut worst = 0usize;
        let start = std::time::Instant::now();
        let frames = 120;
        for _ in 0..frames {
            let ev = vec![
                egui::Event::PointerMoved(egui::pos2(400.0, 300.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -400.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                },
            ];
            run_mode(&ctx, &mut s, &mut p, size, ev, &mut t, lines);
            worst = worst.max(s.stats.laid_out);
            assert!(!s.stats.highlighted || lines, "the whole text is not coloured again while scrolling");
        }
        let per = start.elapsed() / frames;
        assert!(s.scroll.y > 10_000.0, "it scrolled: {}", s.scroll.y);
        assert!(worst <= rows, "{worst} lines laid out for {rows} on screen");
        assert!(per < std::time::Duration::from_millis(40), "{per:?} a frame");
        // Typing in the middle of it.
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique("test-code")));
        run_mode(&ctx, &mut s, &mut p, size, Vec::new(), &mut t, lines);
        let mut typing = std::time::Duration::ZERO;
        for _ in 0..10 {
            let k = std::time::Instant::now();
            run_mode(&ctx, &mut s, &mut p, size, vec![egui::Event::Text("x".into())], &mut t, lines);
            typing += k.elapsed();
        }
        assert_eq!(s.buf.line(s.caret().line).matches('x').count() >= 10, true, "typed");
        report.push(format!(
            "{}: first frame {first:?}, scrolling {per:?} a frame (at most {worst} lines laid out), typing {:?} a key",
            if lines { "line by line (asm)" } else { "whole text (C, BASIC)" },
            typing / 10
        ));
        // Jumping to the end shows the last lines.
        s.set_caret(Pos::new(19_999, 0));
        s.reveal(true);
        run_mode(&ctx, &mut s, &mut p, size, Vec::new(), &mut t, lines);
        assert!(s.scroll.y > 19_000.0 * 15.0 * 0.9);
    }
    eprintln!("20,000 lines, 900x700 view:\n  {}", report.join("\n  "));
}

/// Long lines scroll sideways: the caret at the end of a long line is
/// shown, and the text is clipped to the view (nothing drawn past it).
#[test]
fn long_lines_scroll_sideways() {
    let long = format!("start {} end", "x".repeat(400));
    let ctx = egui::Context::default();
    let mut s = CodeState::new(&format!("short\n{long}\n"));
    let mut p = NoProvider;
    let mut t = 0.0;
    let size = egui::vec2(400.0, 300.0);
    run(&ctx, &mut s, &mut p, size, Vec::new(), &mut t);
    assert_eq!(s.scroll.x, 0.0);
    s.set_caret(Pos::new(1, long.len()));
    s.reveal(false);
    let (out, sum) = run(&ctx, &mut s, &mut p, size, Vec::new(), &mut t);
    assert!(s.scroll.x > 2000.0, "scrolled to the line's end: {}", s.scroll.x);
    for c in &out.shapes {
        assert!(c.clip_rect.right() <= sum.rect.right() + 0.5, "clipped to the view");
    }
}

/// The demo provider's decoration, gutter column and popup are drawn, and
/// the view tells screen readers what it is.
#[test]
fn provider_draws_and_accesskit() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut s = CodeState::new("start: ld a,1 ; TODO\n  l\n");
    let mut p = DemoProvider::default();
    let mut t = 0.0;
    let size = egui::vec2(600.0, 300.0);
    run(&ctx, &mut s, &mut p, size, Vec::new(), &mut t);
    ctx.memory_mut(|m| m.request_focus(egui::Id::unique("test-code")));
    s.set_caret(Pos::new(1, 3));
    let space = egui::Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: CTRL };
    run(&ctx, &mut s, &mut p, size, vec![space], &mut t);
    assert!(s.popup.as_ref().is_some_and(|x| x.kind == PopupKind::Completion), "Ctrl+Space: the list");
    let (out, _) = run(&ctx, &mut s, &mut p, size, Vec::new(), &mut t);
    let mut texts = Vec::new();
    for c in &out.shapes {
        collect(&c.shape, &mut texts);
    }
    assert!(texts.iter().any(|x| x.starts_with("ld ")), "the list is drawn: {texts:?}");
    assert!(texts.iter().any(|x| x == "11" || x == "4" || x == "7" || x == "10" || x == "13" || x == "16"), "the gutter column: {texts:?}");
    assert!(p.events.iter().any(|e| matches!(e, CodeEvent::CursorMoved(_))));
    let update = out.platform_output.accesskit_update.expect("accesskit is on");
    let node = update.nodes.iter().find(|(_, n)| n.role() == egui::accesskit::Role::MultilineTextInput).map(|x| &x.1).expect("a text field node");
    assert_eq!(node.label().as_deref(), Some("Editor: test"));
    assert_eq!(node.value().as_deref(), Some("  l"));
    assert!(node.description().is_some_and(|d| d.starts_with("Line 2 of 3, column 4")));
    // Enter takes the first item.
    let enter = egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    run(&ctx, &mut s, &mut p, size, vec![enter], &mut t);
    assert_eq!(s.text(), "start: ld a,1 ; TODO\n  ld\n");
}

fn collect(s: &egui::Shape, out: &mut Vec<String>) {
    match s {
        egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
        egui::Shape::Vec(v) => v.iter().for_each(|x| collect(x, out)),
        _ => {}
    }
}

/// The pointer resting on a word: Hovered goes to the provider, its hover
/// text is shown; a decoration's tooltip too.
#[test]
fn hover_reaches_the_provider() {
    let ctx = egui::Context::default();
    let mut s = CodeState::new("start: ld a,1 ; TODO\n  ret\n");
    let mut p = DemoProvider::default();
    let mut t = 0.0;
    let size = egui::vec2(600.0, 300.0);
    let (_, sum) = run(&ctx, &mut s, &mut p, size, Vec::new(), &mut t);
    // Over "ld" on the first line (columns 7 and 8; the text starts after
    // the gutter: the demo's column, the marks, three digits).
    let cw = ctx.fonts_mut(|f| f.glyph_width(&egui::FontId::monospace(13.0), '0'));
    let gutter = 3.0 * cw + 8.0 + 12.0 + 3.0 * cw + 6.0;
    let at = egui::pos2(sum.rect.left() + gutter + 4.0 + 7.6 * cw, sum.rect.top() + 9.0);
    for _ in 0..40 {
        run(&ctx, &mut s, &mut p, size, vec![egui::Event::PointerMoved(at)], &mut t);
    }
    assert!(p.events.iter().any(|e| matches!(e, CodeEvent::Hovered(_))), "{:?}", p.events);
    assert!(s.popup.as_ref().is_some_and(|x| x.kind == PopupKind::Hover && x.text.starts_with("ld")), "{:?}", s.popup);
}
