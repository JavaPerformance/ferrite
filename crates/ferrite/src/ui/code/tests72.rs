//! U7.2: several cursors, folding, the minimap (the split views are tested
//! with the Editor, `ui::assembler::tests`).

use super::*;
use egui::{Key, Modifiers};

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true };
const ALT_SHIFT: Modifiers = Modifiers { alt: true, ctrl: false, shift: true, mac_cmd: false, command: false };

fn st(text: &str) -> CodeState {
    CodeState::new(text)
}

fn heads(s: &CodeState) -> Vec<Pos> {
    s.cursors.sels.iter().map(|x| x.head).collect()
}

/// Alt+click adds carets; typing, Backspace, Delete, paste (a line a
/// caret), indent and Esc act on all of them; each is one undo step.
#[test]
fn multi_cursor_editing() {
    let mut s = st("ld a,1\nld b,2\nld c,3\n");
    s.set_caret(Pos::new(0, 0));
    s.add_cursor(Pos::new(1, 0));
    s.add_cursor(Pos::new(2, 0));
    assert_eq!(s.cursors.sels.len(), 3);
    s.type_text("  ", 0.0);
    assert_eq!(s.text(), "  ld a,1\n  ld b,2\n  ld c,3\n");
    s.backspace(false, 0.1);
    assert_eq!(s.text(), " ld a,1\n ld b,2\n ld c,3\n");
    s.move_caret(Move::End, false);
    s.delete(false, 0.2);
    assert_eq!(s.text(), " ld a,1 ld b,2 ld c,3", "Delete at three line ends joins them");
    // Undo takes back the Delete as one step, then the typing as one.
    s.undo();
    assert_eq!(s.text(), " ld a,1\n ld b,2\n ld c,3\n");
    assert_eq!(s.cursors.sels.len(), 3, "the carets come back with the undo");
    s.undo();
    s.undo();
    assert_eq!(s.text(), "ld a,1\nld b,2\nld c,3\n");
    s.redo();
    assert_eq!(s.text(), "  ld a,1\n  ld b,2\n  ld c,3\n");
    // Paste: one line of the clipboard a caret when the counts match.
    let mut s = st("a\nb\nc\n");
    s.set_caret(Pos::new(0, 1));
    s.add_cursor(Pos::new(1, 1));
    s.add_cursor(Pos::new(2, 1));
    s.paste("1\n2\n3\n", 0.0);
    assert_eq!(s.text(), "a1\nb2\nc3\n");
    s.paste("x\ny", 1.0);
    assert_eq!(s.text(), "a1x\ny\nb2x\ny\nc3x\ny\n", "other counts: the whole text at each");
    // Copy: one line a selection.
    let mut s = st("one two\nthree four\n");
    s.select(Pos::new(0, 0), Pos::new(0, 3));
    s.cursors.add(Sel::new(Pos::new(1, 0), Pos::new(1, 5)));
    assert_eq!(s.copy_text(), "one\nthree");
    // Tab indents every caret's line; Esc: one caret.
    let mut s = st("a\nb\n");
    s.set_caret(Pos::new(0, 0));
    s.add_cursor(Pos::new(1, 0));
    s.type_text("x", 0.0);
    assert_eq!(s.text(), "xa\nxb\n");
    assert!(s.key(Key::Escape, Modifiers::NONE, 0.0));
    assert_eq!(s.cursors.sels.len(), 1);
    // Alt+click on a caret removes it.
    let mut s = st("abc\ndef\n");
    s.set_caret(Pos::new(0, 1));
    s.add_cursor(Pos::new(1, 1));
    s.add_cursor(Pos::new(1, 1));
    assert_eq!(heads(&s), vec![Pos::new(0, 1)]);
}

/// Ctrl+D: the word, then each next match (whole words, wrapping, never
/// twice); Ctrl+Shift+L: every match; Alt+Shift+Up/Down: carets above and
/// below; typing at all of them is one undo step.
#[test]
fn next_match_and_all_matches() {
    let text = "ld a,(hl)\nld hl,ld_tab\ncall ld\nld b,a\n";
    let mut s = st(text);
    s.set_caret(Pos::new(2, 6));
    assert!(s.key(Key::D, CTRL, 0.0));
    assert_eq!(s.cursors.primary(), Sel::new(Pos::new(2, 5), Pos::new(2, 7)), "the word under the caret");
    s.key(Key::D, CTRL, 0.0);
    assert_eq!(s.cursors.primary().start(), Pos::new(3, 0), "the next whole word");
    s.key(Key::D, CTRL, 0.0);
    assert_eq!(s.cursors.primary().start(), Pos::new(0, 0), "wraps to the start");
    s.key(Key::D, CTRL, 0.0);
    assert_eq!(s.cursors.primary().start(), Pos::new(1, 0));
    assert_eq!(s.cursors.sels.len(), 4, "ld_tab is not the word ld");
    assert!(!s.add_next_match(), "no more matches");
    s.type_text("LD", 1.0);
    assert_eq!(s.text(), "LD a,(hl)\nLD hl,ld_tab\ncall LD\nLD b,a\n");
    assert!(s.undo());
    assert_eq!(s.text(), text, "one undo for every caret");
    // A selection's text (not a whole word): matches inside words too.
    let mut s = st(text);
    s.select(Pos::new(0, 0), Pos::new(0, 2));
    s.add_next_match();
    s.add_next_match();
    assert_eq!(s.cursors.primary().start(), Pos::new(1, 6), "ld in ld_tab");
    // Ctrl+Shift+L: every whole-word match of the word at the caret.
    let mut s = st(text);
    s.set_caret(Pos::new(0, 1));
    assert!(s.key(Key::L, CTRL_SHIFT, 0.0));
    assert_eq!(s.cursors.sels.len(), 4);
    assert_eq!(s.cursors.primary().start(), Pos::new(0, 0), "the one at the caret stays primary");
    s.type_text("x", 0.0);
    assert_eq!(s.text(), "x a,(hl)\nx hl,ld_tab\ncall x\nx b,a\n");
    // Alt+Shift+Down twice: three carets in a column.
    let mut s = st("abcd\nab\nabcdef\n");
    s.set_caret(Pos::new(0, 3));
    s.key(Key::ArrowDown, ALT_SHIFT, 0.0);
    s.key(Key::ArrowDown, ALT_SHIFT, 0.0);
    assert_eq!(heads(&s), vec![Pos::new(0, 3), Pos::new(1, 2), Pos::new(2, 3)]);
    s.key(Key::ArrowUp, ALT_SHIFT, 0.0);
    assert_eq!(s.cursors.sels.len(), 3, "none above the first line");
}

/// A column selection: a box of the same columns on each line (short
/// lines: up to their end); typing replaces it on every line.
#[test]
fn column_selection() {
    let mut s = st("ld a,1\nld b,2\nnop\nld d,4\n");
    s.column_select(0, 3, 3, 4);
    assert_eq!(s.cursors.sels.len(), 4);
    assert_eq!(s.copy_text(), "a\nb\nd", "(the short line's caret selects nothing)");
    s.type_text("e", 0.0);
    assert_eq!(s.text(), "ld e,1\nld e,2\nnope\nld e,4\n");
    assert_eq!(s.history.steps(), 1);
    // Upwards: the primary is where the drag is.
    let mut s = st("abcdef\nabcdef\nabcdef\n");
    s.column_select(2, 4, 0, 1);
    assert_eq!(s.cursors.sels.len(), 3);
    assert_eq!(s.cursors.primary().head, Pos::new(0, 1));
    assert_eq!(s.copy_text(), "bcd\nbcd\nbcd");
}

fn regions_of(lang: FoldLang, text: &str) -> Vec<Region> {
    fold::regions(lang, &Buffer::new(text))
}

fn game(path: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games").join(path);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The fold regions of real game files (read only): asm labels to labels
/// and `;region`, C braces and `#if`, BASIC SUB / IF / FOR / DO.
#[test]
fn fold_regions_on_game_files() {
    let r = regions_of(FoldLang::Asm, &game("kit/util.asm"));
    assert!(r.contains(&Region { start: 21, end: 39 }), "rand: to its ret (the comments above srand are srand's): {r:?}");
    assert!(r.iter().any(|x| x.start == 41), "srand:");
    assert!(!r.iter().any(|x| x.start == 44), "a local label (.ok) starts no block");
    assert!(!r.iter().any(|x| x.start == 7), "nor a constant (equ)");
    let r = regions_of(FoldLang::Asm, "; top\n;region Tables\ntab: db 1\n    db 2\n; endregion\nmain:\n    ret\n");
    assert!(r.contains(&Region { start: 1, end: 4 }), "{r:?}");
    let c = game("kit/demo-c/main.c");
    let r = regions_of(FoldLang::C, &c);
    let lines: Vec<_> = c.lines().collect();
    let signature = lines.iter().position(|line| *line == "static void draw_map(void)").unwrap();
    let start = signature + 1;
    assert_eq!(lines[start], "{");
    let close = start + lines[start..].iter().position(|line| *line == "}").unwrap();
    let row = start + lines[start..close].iter().position(|line| line.trim_start().starts_with("for (uint8_t row")).unwrap();
    let row_close = row + lines[row..close].iter().position(|line| *line == "    }").unwrap();
    assert!(r.contains(&Region { start, end: close - 1 }), "draw_map's closing brace stays visible: {r:?}");
    assert!(r.contains(&Region { start: row, end: row_close - 1 }), "the row loop: {r:?}");
    let r = regions_of(FoldLang::C, "#ifndef X\n#define X\nint a;\n#endif\n/* one\n   two */\nint f() { return 1; }\n");
    assert!(r.contains(&Region { start: 0, end: 2 }), "#ifndef..#endif: {r:?}");
    assert!(r.contains(&Region { start: 4, end: 5 }), "a block comment");
    assert!(!r.iter().any(|x| x.start == 6), "braces on one line fold nothing");
    let r = regions_of(FoldLang::Basic, &game("dodge/main.bas"));
    assert!(r.contains(&Region { start: 92, end: 98 }), "DO .. LOOP WHILE: {r:?}");
    assert!(r.contains(&Region { start: 94, end: 96 }), "FOR .. NEXT");
    assert!(!r.iter().any(|x| x.start == 93), "a one-line IF .. THEN .. ELSE");
    let r = regions_of(FoldLang::Basic, &game("skerry-bas/main.bas"));
    assert!(r.contains(&Region { start: 75, end: 81 }), "SUB spawn() .. END SUB: {r:?}");
    assert!(r.contains(&Region { start: 70, end: 71 }), "FUNCTION height()");
    assert!(r.contains(&Region { start: 103, end: 106 }), "a block IF .. END IF");
    assert!(r.contains(&Region { start: 115, end: 116 }), "FOR .. NEXT i");
    let r = regions_of(FoldLang::Basic, "10 FOR i=1 TO 3: PRINT i: NEXT i\n20 PRINT \"SUB x\"\n");
    assert!(r.is_empty(), "one-line loops and strings: {r:?}");
}

/// Folds: hidden lines and rows; they move with edits before them, open
/// for an edit inside, keep a one-line edit on their own line, and a
/// caret (a find match) inside one opens it.
#[test]
fn folds_follow_edits() {
    let text = "a:\n  nop\n  nop\nb:\n  ret\n  ret\nc:\n  ret\n";
    let mut s = st(text);
    s.set_fold_lang(FoldLang::Asm);
    s.set_caret(Pos::new(3, 0));
    assert!(s.fold_at_caret());
    assert!(s.folds.is_folded(3));
    assert!(s.folds.is_hidden(4) && s.folds.is_hidden(5) && !s.folds.is_hidden(6));
    assert_eq!(s.folds.rows(s.buf.line_count()), 7);
    assert_eq!((s.folds.row_of(6), s.folds.line_of(4)), (4, 6));
    assert_eq!(s.folds.row_of(5), 3, "a hidden line is on its fold's row");
    // Down from the fold's line goes past it.
    s.move_caret(Move::Down, false);
    assert_eq!(s.caret(), Pos::new(6, 0));
    s.move_caret(Move::Up, false);
    assert_eq!(s.caret().line, 3);
    // A line added above moves the fold down.
    s.set_caret(Pos::new(0, 0));
    s.type_text("x\n", 0.0);
    assert!(s.folds.is_folded(4) && s.folds.is_hidden(6));
    // An edit on the fold's own line keeps it; one inside opens it.
    s.set_caret(Pos::new(4, 2));
    s.type_text(" ; b", 1.0);
    assert!(s.folds.is_folded(4));
    s.change(&[(Pos::new(5, 0), Pos::new(5, 0), " ".into())], Kind::Other, 2.0, None);
    assert!(!s.folds.is_folded(4), "an edit inside unfolds");
    // Fold all, unfold all; a selection made inside a fold (a find match)
    // opens it when shown.
    s.fold_all();
    assert!(s.folds.folded().len() >= 3);
    s.unfold_all();
    assert!(s.folds.is_empty());
    s.toggle_fold(4);
    s.select(Pos::new(6, 2), Pos::new(6, 5));
    let ctx = egui::Context::default();
    let mut t = 0.0;
    view(&ctx, &mut s, &mut NoProvider, egui::vec2(600.0, 300.0), Vec::new(), &mut t, &Marks::default(), false);
    assert!(!s.folds.is_folded(4), "the match inside is shown");
    // Undo brings the text back; the folds keep to valid regions.
    assert!(s.toggle_fold(1));
    s.undo();
    let r = s.regions_now();
    assert!(s.folds.folded().iter().all(|f| r.iter().any(|x| x.start == f.start)));
}

/// A provider that records what it is asked: the lines of decorations and
/// gutter cells; a background decoration on one line.
#[derive(Default)]
struct Recorder {
    deco_line: usize,
    ranges: Vec<Range<usize>>,
    cells: Vec<usize>,
}

impl CodeProvider for Recorder {
    fn decorations(&mut self, _doc: u64, _buf: &Buffer, lines: Range<usize>, out: &mut Vec<Decoration>) {
        self.ranges.push(lines.clone());
        if lines.contains(&self.deco_line) {
            out.push(Decoration {
                start: Pos::new(self.deco_line, 0),
                end: Pos::new(self.deco_line, 3),
                style: DecoStyle::Background,
                color: Color32::from_rgb(10, 200, 30),
                tooltip: None,
            });
        }
    }
    fn gutter_columns(&self, _doc: u64) -> Vec<GutterColumn> {
        vec![GutterColumn { name: "T".into(), chars: 2 }]
    }
    fn gutter_cell(&mut self, _doc: u64, _buf: &Buffer, _column: usize, line: usize) -> Option<GutterCell> {
        self.cells.push(line);
        Some(GutterCell { text: format!("c{line}"), color: None, tooltip: None })
    }
}

#[allow(clippy::too_many_arguments)]
fn view(
    ctx: &egui::Context,
    s: &mut CodeState,
    p: &mut dyn CodeProvider,
    size: egui::Vec2,
    events: Vec<egui::Event>,
    t: &mut f64,
    marks: &Marks,
    minimap: bool,
) -> (egui::FullOutput, egui::Rect) {
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), time: Some(*t), events, ..Default::default() };
    *t += 1.0 / 60.0;
    let mut rect = egui::Rect::NOTHING;
    let lang = s.fold_lang;
    let mut out = ctx.run_ui(raw, |ui| {
        let h: &dyn Fn(&str, egui::FontId) -> egui::text::LayoutJob = &crate::ui::assembler::highlight_for_asm;
        let o = CodeView::new(egui::Id::unique("test-code-72"), s)
            .highlight_lines((0, h))
            .marks(marks)
            .provider(p, 1)
            .folding(lang)
            .minimap(minimap)
            .show(ui);
        rect = o.response.rect;
    });
    out.textures_delta.clear();
    (out, rect)
}

fn texts_at(out: &egui::FullOutput) -> Vec<(String, egui::Pos2)> {
    fn walk(s: &egui::Shape, v: &mut Vec<(String, egui::Pos2)>) {
        match s {
            egui::Shape::Text(t) => v.push((t.galley.text().to_string(), t.pos)),
            egui::Shape::Vec(x) => x.iter().for_each(|s| walk(s, v)),
            _ => {}
        }
    }
    let mut v = Vec::new();
    for c in &out.shapes {
        walk(&c.shape, &mut v);
    }
    v
}

/// Through a fold, a line after it is drawn on its row: its number, its
/// breakpoint, the stopped line, a build error, the provider's gutter cell
/// and decoration; the hidden lines are never asked for.
#[test]
fn marks_map_through_folds() {
    let mut text = String::new();
    for i in 0..30 {
        if i % 10 == 0 {
            text.push_str(&format!("block{i}:\n"));
        } else {
            text.push_str(&format!("    ld a,{i}\n"));
        }
    }
    let mut s = st(&text);
    s.set_fold_lang(FoldLang::Asm);
    assert!(s.toggle_fold(0), "block0 folds (lines 1-9 hidden)");
    let ctx = egui::Context::default();
    let mut t = 0.0;
    let mut marks = Marks::default();
    marks.breakpoints.insert(12, (true, false));
    marks.stopped = Some(13);
    marks.errors.insert(14, vec!["bad".into()]);
    marks.errors.insert(5, vec!["hidden".into()]);
    let mut p = Recorder { deco_line: 12, ..Default::default() };
    let size = egui::vec2(700.0, 500.0);
    view(&ctx, &mut s, &mut p, size, Vec::new(), &mut t, &marks, false);
    let (out, rect) = view(&ctx, &mut s, &mut p, size, Vec::new(), &mut t, &marks, false);
    let row_h = ctx.fonts_mut(|f| f.row_height(&egui::FontId::monospace(13.0)));
    let y_of_row = |row: usize| rect.top() + PAD_Y + row as f32 * row_h;
    let texts = texts_at(&out);
    // Line 13 (index 12) is on row 3: rows 0 (block0, folded), 1 and 2 are
    // lines 10 and 11.
    let n13 = texts.iter().find(|(s, _)| s == "13").expect("line 13's number");
    assert!((n13.1.y - y_of_row(3)).abs() < 1.0, "line 13 on row 3: {} vs {}", n13.1.y, y_of_row(3));
    assert!(!texts.iter().any(|(s, _)| s == "5"), "hidden lines have no number");
    assert!(texts.iter().any(|(s, _)| s.starts_with("… 9 lines")), "the folded line says how many");
    // The breakpoint's circle on row 3.
    let mut circles = Vec::new();
    let mut rects = Vec::new();
    fn walk(s: &egui::Shape, c: &mut Vec<egui::Pos2>, r: &mut Vec<(egui::Rect, Color32)>) {
        match s {
            egui::Shape::Circle(x) => c.push(x.center),
            egui::Shape::Rect(x) => r.push((x.rect, x.fill)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, c, r)),
            _ => {}
        }
    }
    for c in &out.shapes {
        walk(&c.shape, &mut circles, &mut rects);
    }
    assert!(circles.iter().any(|c| (c.y - (y_of_row(3) + row_h / 2.0)).abs() < 1.0), "the breakpoint on row 3: {circles:?}");
    // The stopped line's band on row 4; the decoration on row 3.
    assert!(rects.iter().any(|(r, c)| *c == theme::CODE_STOPPED && (r.top() - y_of_row(4)).abs() < 1.0), "the stopped line on row 4");
    let deco = Color32::from_rgb(10, 200, 30).gamma_multiply(0.3);
    assert!(rects.iter().any(|(r, c)| *c == deco && (r.top() - y_of_row(3)).abs() < 1.0), "the decoration on row 3");
    // The error inside the fold marks the folded line; the one after it,
    // its own row (the ✖ glyphs).
    let crosses: Vec<f32> = texts.iter().filter(|(s, _)| s == "✖").map(|(_, p)| p.y).collect();
    assert_eq!(crosses.len(), 2, "{crosses:?}");
    // Never asked for hidden lines.
    assert!(p.cells.iter().all(|l| !(1..=9).contains(l)), "{:?}", p.cells);
    assert!(p.ranges.iter().all(|r| !r.contains(&5)), "{:?}", p.ranges);
    assert!(p.cells.contains(&12));
    // A click on the fold marker opens it.
    let cw = ctx.fonts_mut(|f| f.glyph_width(&egui::FontId::monospace(13.0), '0'));
    let gutter = 2.0 * cw + 8.0 + 12.0 + 3.0 * cw + 6.0 + FOLD_W;
    let at = egui::pos2(rect.left() + gutter - FOLD_W / 2.0, y_of_row(0) + row_h / 2.0);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    view(&ctx, &mut s, &mut p, size, vec![egui::Event::PointerMoved(at), press(true)], &mut t, &marks, false);
    view(&ctx, &mut s, &mut p, size, vec![press(false)], &mut t, &marks, false);
    assert!(!s.folds.is_folded(0), "the marker unfolds");
    // The stopped line moving into a fold opens it.
    s.toggle_fold(10);
    marks.stopped = Some(15);
    view(&ctx, &mut s, &mut p, size, Vec::new(), &mut t, &marks, false);
    assert!(!s.folds.is_folded(10), "a stop inside is shown");
}

/// Alt+Shift+drag in the view makes a box; Alt+click adds a caret; every
/// caret is drawn.
#[test]
fn column_drag_and_alt_click_in_the_view() {
    let mut s = st("ld a,1\nld b,2\nld c,3\nld d,4\n");
    let ctx = egui::Context::default();
    let mut t = 0.0;
    let size = egui::vec2(600.0, 300.0);
    let (_, rect) = view(&ctx, &mut s, &mut NoProvider, size, Vec::new(), &mut t, &Marks::default(), false);
    let cw = ctx.fonts_mut(|f| f.glyph_width(&egui::FontId::monospace(13.0), '0'));
    let row_h = ctx.fonts_mut(|f| f.row_height(&egui::FontId::monospace(13.0)));
    let x_of = |col: f32| rect.left() + 12.0 + 3.0 * cw + 6.0 + PAD_X + col * cw;
    let y_of = |row: f32| rect.top() + PAD_Y + row * row_h + row_h / 2.0;
    let (a, b) = (egui::pos2(x_of(3.0), y_of(0.0)), egui::pos2(x_of(4.0), y_of(2.0)));
    let ev = |pos, pressed, m| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: m };
    view(&ctx, &mut s, &mut NoProvider, size, vec![egui::Event::PointerMoved(a), ev(a, true, ALT_SHIFT)], &mut t, &Marks::default(), false);
    for i in 1..=4 {
        let p = a + (b - a) * (i as f32 / 4.0);
        view(&ctx, &mut s, &mut NoProvider, size, vec![egui::Event::PointerMoved(p)], &mut t, &Marks::default(), false);
    }
    view(&ctx, &mut s, &mut NoProvider, size, vec![ev(b, false, ALT_SHIFT)], &mut t, &Marks::default(), false);
    assert_eq!(s.cursors.sels.len(), 3, "{:?}", s.cursors);
    assert_eq!(s.copy_text(), "a\nb\nc");
    // Alt+click on line 4.
    let c = egui::pos2(x_of(2.0), y_of(3.0));
    let alt = Modifiers { alt: true, ..Modifiers::NONE };
    view(&ctx, &mut s, &mut NoProvider, size, vec![egui::Event::PointerMoved(c), ev(c, true, alt)], &mut t, &Marks::default(), false);
    let (out, _) = view(&ctx, &mut s, &mut NoProvider, size, vec![ev(c, false, alt)], &mut t, &Marks::default(), false);
    assert_eq!(s.cursors.sels.len(), 4);
    assert_eq!(s.caret(), Pos::new(3, 2));
    // Every caret drawn (the caret colour, 1.5 or 2 px wide).
    let mut carets = 0;
    fn walk(s: &egui::Shape, n: &mut usize) {
        match s {
            egui::Shape::Rect(x) if x.fill == theme::CODE_CARET && x.rect.width() <= 2.5 => *n += 1,
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, n)),
            _ => {}
        }
    }
    for c in &out.shapes {
        walk(&c.shape, &mut carets);
    }
    assert_eq!(carets, 4, "a caret for each selection");
}

/// The minimap: drawn when asked, a click near its bottom scrolls to the
/// end, near its top to the start; a drag follows.
#[test]
fn minimap_click_scrolls() {
    let mut text = String::new();
    for i in 0..2000 {
        text.push_str(&format!("l{i}: ld a,{} ; a line\n", i % 200));
    }
    let mut s = st(&text);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    let size = egui::vec2(800.0, 400.0);
    let (_, rect) = view(&ctx, &mut s, &mut NoProvider, size, Vec::new(), &mut t, &Marks::default(), true);
    let mini_x = rect.right() - BAR - MINI_W / 2.0;
    let click = |y: f32| {
        let p = egui::pos2(mini_x, y);
        let ev = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        vec![vec![egui::Event::PointerMoved(p), ev(true)], vec![ev(false)]]
    };
    for ev in click(rect.bottom() - 2.0) {
        view(&ctx, &mut s, &mut NoProvider, size, ev, &mut t, &Marks::default(), true);
    }
    let row_h = ctx.fonts_mut(|f| f.row_height(&egui::FontId::monospace(13.0)));
    assert!(s.scroll.y > 1900.0 * row_h, "near the end: {}", s.scroll.y);
    for ev in click(rect.top() + 1.0) {
        view(&ctx, &mut s, &mut NoProvider, size, ev, &mut t, &Marks::default(), true);
    }
    assert!(s.scroll.y < 10.0 * row_h, "near the start: {}", s.scroll.y);
    // A short text: a click on a row puts it in the middle of the view.
    let mut s = st(&text[..text.find("l60:").unwrap()]);
    view(&ctx, &mut s, &mut NoProvider, size, Vec::new(), &mut t, &Marks::default(), true);
    for ev in click(rect.top() + 2.0 + 50.0 * MINI_ROW) {
        view(&ctx, &mut s, &mut NoProvider, size, ev, &mut t, &Marks::default(), true);
    }
    let mid = (s.scroll.y + 400.0 / 2.0) / row_h;
    assert!((mid - 50.0).abs() < 3.0, "row 50 in the middle: {mid}");
    // The text's colours are drawn small (a mesh with the label colour).
    let (out, _) = view(&ctx, &mut s, &mut NoProvider, size, Vec::new(), &mut t, &Marks::default(), true);
    fn mesh_colours(s: &egui::Shape, v: &mut Vec<Color32>) {
        match s {
            egui::Shape::Mesh(m) => v.extend(m.vertices.iter().map(|x| x.color)),
            egui::Shape::Vec(x) => x.iter().for_each(|s| mesh_colours(s, v)),
            _ => {}
        }
    }
    let mut colours = Vec::new();
    for c in &out.shapes {
        mesh_colours(&c.shape, &mut colours);
    }
    assert!(colours.contains(&theme::SYN_LABEL.gamma_multiply(0.75)), "labels in their colour");
}

/// U7.1's 20,000-line timings with U7.2's parts on: the minimap and folds
/// (a fold every 100 lines, all folded) still lay out only the rows on
/// screen and stay fast.
#[test]
fn large_file_with_minimap_and_folds() {
    let mut text = String::new();
    for i in 0..20_000 {
        if i % 100 == 0 {
            text.push_str(&format!("block{i}:\n"));
        } else {
            text.push_str(&format!("    ld a,(ix+{}) ; line {i} of a long file with some text\n", i % 128));
        }
    }
    let size = egui::vec2(900.0, 700.0);
    let rows = (700.0 / 15.0) as usize + 4;
    let mut report = Vec::new();
    for folded in [false, true] {
        let ctx = egui::Context::default();
        let mut s = CodeState::new(&text);
        s.set_fold_lang(FoldLang::Asm);
        let mut t = 0.0;
        let first = std::time::Instant::now();
        view(&ctx, &mut s, &mut NoProvider, size, Vec::new(), &mut t, &Marks::default(), true);
        if folded {
            s.fold_all();
            assert_eq!(s.folds.rows(s.buf.line_count()), 201);
        }
        let first = first.elapsed();
        let start = std::time::Instant::now();
        let frames = 60;
        let mut worst = 0;
        for _ in 0..frames {
            let ev = vec![
                egui::Event::PointerMoved(egui::pos2(400.0, 300.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, if folded { -40.0 } else { -400.0 }),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                },
            ];
            view(&ctx, &mut s, &mut NoProvider, size, ev, &mut t, &Marks::default(), true);
            worst = worst.max(s.stats.laid_out);
        }
        let per = start.elapsed() / frames;
        assert!(worst <= rows, "{worst} lines laid out");
        assert!(per < std::time::Duration::from_millis(40), "{per:?} a frame");
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique("test-code-72")));
        view(&ctx, &mut s, &mut NoProvider, size, Vec::new(), &mut t, &Marks::default(), true);
        let mut typing = std::time::Duration::ZERO;
        for _ in 0..10 {
            let k = std::time::Instant::now();
            view(&ctx, &mut s, &mut NoProvider, size, vec![egui::Event::Text("x".into())], &mut t, &Marks::default(), true);
            typing += k.elapsed();
        }
        report.push(format!(
            "minimap{}: first frame {first:?}, scrolling {per:?} a frame (at most {worst} lines laid out), typing {:?} a key",
            if folded { " + every block folded" } else { "" },
            typing / 10
        ));
    }
    eprintln!("20,000 lines, 900x700 view (U7.2):\n  {}", report.join("\n  "));
}

/// A second view of one text (a split): its own cursors and folds; edits
/// in one move the other's carets and folds.
#[test]
fn second_view_follows_edits() {
    let mut s = st("a:\n  nop\n  nop\nb:\n  ret\n");
    s.set_fold_lang(FoldLang::Asm);
    s.set_caret(Pos::new(4, 2));
    let mut other = s.view_copy();
    other.cursors = Cursors::one(Pos::new(3, 1));
    // This view adds two lines at the top.
    s.set_caret(Pos::new(0, 0));
    s.type_text("x\ny\n", 0.0);
    let edits: Vec<Edit> = s.take_events().into_iter().filter_map(|e| if let CodeEvent::Changed(v) = e { Some(v) } else { None }).flatten().collect();
    other.follow(&edits);
    assert_eq!(other.cursors.primary().head, Pos::new(5, 1), "the other caret moves with its line");
    // The other view folds b:, swapped in; this one does not.
    s.swap_view(&mut other);
    assert!(s.toggle_fold(5));
    s.swap_view(&mut other);
    assert!(s.folds.is_empty() && other.folds.is_folded(5));
}
