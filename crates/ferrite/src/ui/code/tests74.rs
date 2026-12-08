//! U7.4: incremental colouring, signature help, quick fixes and views.

use super::*;
use egui::Modifiers;

fn font() -> FontId {
    FontId::monospace(13.0)
}

/// Each byte's colour of each line, from spans.
fn colours(text: &str, spans: &dyn Fn(usize) -> Vec<(u32, u32, Color32)>) -> Vec<Vec<Color32>> {
    text.split('\n')
        .enumerate()
        .map(|(l, t)| {
            let mut c = vec![Color32::TRANSPARENT; t.len()];
            for (a, b, col) in spans(l) {
                for x in c.iter_mut().take(b as usize).skip(a as usize) {
                    *x = col;
                }
            }
            c
        })
        .collect()
}

fn hl_c(s: u8, t: &str, f: FontId) -> (egui::text::LayoutJob, u8) {
    crate::ui::assembler::highlight_line_for_c(s, t, f)
}

/// The incremental colours of every line equal the whole text's.
fn check_same(st: &mut CodeState, what: &str) {
    let text = st.buf.text().to_string();
    let n = st.buf.line_count();
    let inc: Vec<Arc<Vec<(u32, u32, Color32)>>> = (0..n).map(|l| st.inc_spans(7, &hl_c, l, &font())).collect();
    // The whole text coloured and split by line as U7.1-U7.3 did.
    let whole: &dyn Fn(&str, FontId) -> egui::text::LayoutJob = &crate::ui::assembler::highlight_for_c;
    let wl = CodeState::new(&text).spans(1, whole, &font());
    let a = colours(&text, &|l| inc.get(l).map(|v| v.to_vec()).unwrap_or_default());
    let b = colours(&text, &|l| wl.get(l).cloned().unwrap_or_default());
    for (l, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x, y, "{what}: line {l} {:?} inc {:?} whole {:?}", text.split('\n').nth(l), inc.get(l), wl.get(l));
    }
}

const C_SRC: &str = "#include \"kit.h\"\n#define TWICE(x) \\\n    ((x) * 2)\n/* a block\n   comment */\nstatic int lives = 3;\nint main(void) {\n    char *s = \"a // b\";\n    kit_frame(); // call\n    return TWICE(lives);\n}\n";

/// U7.4 (1b): after edits that open and close comments, continue a
/// preprocessor line, paste lines, delete them and undo, the colours of
/// each line are those of the whole text coloured again; a keystroke
/// colours one line.
#[test]
fn incremental_colouring_matches_whole_text() {
    let mut text = String::new();
    for _ in 0..20 {
        text.push_str(C_SRC);
    }
    let mut st = CodeState::new(&text);
    check_same(&mut st, "first");
    let before = st.stats.coloured;
    // Typing in the middle of a line: one line coloured again.
    st.set_caret(Pos::new(40, 4));
    st.type_text("x", 0.0);
    let _ = st.inc_spans(7, &hl_c, st.buf.line_count() - 1, &font());
    assert_eq!(st.stats.coloured - before, 1, "a key colours its line only");
    check_same(&mut st, "typed");
    // Open a comment: every line after it changes (until a `*/`).
    st.set_caret(Pos::new(6, 0));
    st.type_text("/* ", 1.0);
    check_same(&mut st, "opened /*");
    st.backspace(false, 2.0);
    st.backspace(false, 2.0);
    st.backspace(false, 2.0);
    check_same(&mut st, "closed again");
    // A continued preprocessor line.
    st.set_caret(Pos::new(5, 0));
    st.type_text("#define LONG \\", 3.0);
    check_same(&mut st, "continued #define");
    // Paste several lines, delete a block, undo and redo.
    st.set_caret(Pos::new(30, 0));
    st.paste("int a;\n/* x\ny */ int b;\n", 4.0);
    check_same(&mut st, "pasted");
    st.select(Pos::new(10, 0), Pos::new(60, 3));
    st.delete(false, 5.0);
    check_same(&mut st, "deleted");
    st.undo();
    check_same(&mut st, "undone");
    st.redo();
    check_same(&mut st, "redone");
    // Several carets typing at once.
    st.set_caret(Pos::new(2, 0));
    st.add_cursor(Pos::new(50, 0));
    st.add_cursor(Pos::new(90, 0));
    st.type_text("/*", 6.0);
    check_same(&mut st, "three carets");
    // Replaced whole.
    st.set_text("int x; /* open\n", 7.0);
    check_same(&mut st, "set_text");
}

fn run_c(ctx: &egui::Context, s: &mut CodeState, size: egui::Vec2, events: Vec<egui::Event>, t: &mut f64, stateful: bool) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        time: Some(*t),
        events,
        ..Default::default()
    };
    *t += 1.0 / 60.0;
    let mut out = ctx.run_ui(raw, |ui| {
        let v = CodeView::new(egui::Id::unique("test-c"), s);
        let whole: &dyn Fn(&str, FontId) -> egui::text::LayoutJob = &crate::ui::assembler::highlight_for_c;
        let v = if stateful { v.highlight_stateful((1, &hl_c)) } else { v.highlight((1, whole)) };
        let o = v.minimap(true).folding(FoldLang::C).show(ui);
        o.response.request_focus();
    });
    out.textures_delta.clear();
}

/// U7.4 (1b), timing: typing in a 20,000-line C file through the view
/// (900x700, the minimap and folding on), whole-text colouring (U7.1-
/// U7.3) against the incremental one.
#[test]
#[ignore]
fn incremental_colouring_speed() {
    let mut text = String::new();
    while text.lines().count() < 20_000 {
        text.push_str(C_SRC);
    }
    let size = egui::vec2(900.0, 700.0);
    let mut report = Vec::new();
    for stateful in [false, true] {
        let ctx = egui::Context::default();
        let mut s = CodeState::new(&text);
        let mut t = 0.0;
        let first = std::time::Instant::now();
        run_c(&ctx, &mut s, size, Vec::new(), &mut t, stateful);
        let first = first.elapsed();
        s.set_caret(Pos::new(10_000, 4));
        s.reveal(true);
        run_c(&ctx, &mut s, size, Vec::new(), &mut t, stateful);
        run_c(&ctx, &mut s, size, Vec::new(), &mut t, stateful);
        let mut typing = std::time::Duration::ZERO;
        let keys = 20;
        for _ in 0..keys {
            let k = std::time::Instant::now();
            run_c(&ctx, &mut s, size, vec![egui::Event::Text("x".into())], &mut t, stateful);
            typing += k.elapsed();
        }
        assert!(s.buf.line(10_000).contains("xxxx"), "typed");
        // A frame without colouring (the baseline the key adds to).
        let k = std::time::Instant::now();
        for _ in 0..keys {
            run_c(&ctx, &mut s, size, Vec::new(), &mut t, stateful);
        }
        let idle = k.elapsed() / keys;
        // Colouring alone: a key's colouring.
        let mut st2 = CodeState::new(&text);
        let _ = st2.inc_spans(1, &hl_c, 10_040, &font());
        st2.set_caret(Pos::new(10_000, 4));
        let k = std::time::Instant::now();
        for i in 0..keys {
            st2.type_text("x", i as f64);
            let _ = st2.inc_spans(1, &hl_c, 10_040, &font());
        }
        let col = k.elapsed() / keys;
        report.push(format!(
            "{}: first frame {first:?}, a key {:?} a frame (a frame without a key {idle:?}){}",
            if stateful { "incremental" } else { "whole text" },
            typing / keys,
            if stateful { format!(", the colouring of a key alone {col:?}") } else { String::new() }
        ));
    }
    eprintln!("20,000 lines of C, 900x700 view:\n  {}", report.join("\n  "));
}

#[allow(dead_code)]
const _M: Modifiers = Modifiers::NONE;

fn wrap_view(ctx: &egui::Context, s: &mut CodeState, size: egui::Vec2, events: Vec<egui::Event>, t: &mut f64) -> (egui::FullOutput, egui::Rect) {
    wrap_view_on(ctx, s, size, events, t, true)
}

fn wrap_view_on(ctx: &egui::Context, s: &mut CodeState, size: egui::Vec2, events: Vec<egui::Event>, t: &mut f64, wrap: bool) -> (egui::FullOutput, egui::Rect) {
    wrap_view_focus(ctx, s, size, events, t, wrap, false)
}

fn wrap_view_focus(ctx: &egui::Context, s: &mut CodeState, size: egui::Vec2, events: Vec<egui::Event>, t: &mut f64, wrap: bool, focus: bool) -> (egui::FullOutput, egui::Rect) {
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), time: Some(*t), events, ..Default::default() };
    *t += 1.0 / 60.0;
    let mut rect = egui::Rect::NOTHING;
    let lang = s.fold_lang;
    let mut out = ctx.run_ui(raw, |ui| {
        let h: &dyn Fn(&str, egui::FontId) -> egui::text::LayoutJob = &crate::ui::assembler::highlight_for_asm;
        let o = CodeView::new(egui::Id::unique("test-wrap-74"), s).highlight_lines((0, h)).folding(lang).minimap(true).wrap(wrap).show(ui);
        if focus {
            o.response.request_focus();
        }
        rect = o.response.rect;
    });
    out.textures_delta.clear();
    (out, rect)
}

fn shapes_of(out: &egui::FullOutput) -> (Vec<(String, egui::Rect)>, Vec<(egui::Rect, Color32)>) {
    fn walk(s: &egui::Shape, t: &mut Vec<(String, egui::Rect)>, r: &mut Vec<(egui::Rect, Color32)>) {
        match s {
            egui::Shape::Text(x) => t.push((x.galley.text().to_string(), x.galley.rect.translate(x.pos.to_vec2()))),
            egui::Shape::Rect(x) => r.push((x.rect, x.fill)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, t, r)),
            _ => {}
        }
    }
    let (mut t, mut r) = (Vec::new(), Vec::new());
    for c in &out.shapes {
        walk(&c.shape, &mut t, &mut r);
    }
    (t, r)
}

/// U7.4 (4): word wrap: a long line goes on over rows inside the view
/// (no sideways scroll); the lines after it move down; the caret, a click
/// and a selection on a wrapped row; folding and the minimap with it.
#[test]
fn word_wrap_rows() {
    let long = format!("; {}", (0..60).map(|i| format!("word{i}")).collect::<Vec<_>>().join(" "));
    let mut text = format!("start:\n{long}\n    ld a,1\n");
    for i in 0..20 {
        text.push_str(&format!("    ld b,{i}\n"));
    }
    text.push_str("next:\n    ret\n");
    let mut s = CodeState::new(&text);
    s.set_fold_lang(FoldLang::Asm);
    let ctx = egui::Context::default();
    let mut t = 0.0;
    let size = egui::vec2(520.0, 400.0);
    wrap_view(&ctx, &mut s, size, Vec::new(), &mut t);
    let (out, rect) = wrap_view(&ctx, &mut s, size, Vec::new(), &mut t);
    let row_h = ctx.fonts_mut(|f| f.row_height(&font()));
    let y_of_row = |row: usize| rect.top() + PAD_Y + row as f32 * row_h;
    let (texts, _) = shapes_of(&out);
    // The long line's galley: several rows, none wider than the view.
    let g = texts.iter().find(|(x, _)| x.starts_with("; word0")).expect("the long line");
    let n = g.0.matches('\n').count() + 1;
    assert!(n >= 3, "the long line wraps: {n} rows");
    assert!(g.1.right() <= rect.right() - BAR - MINI_W + 1.0, "inside the view: {:?} {:?}", g.1, rect);
    assert!((g.1.height() - n as f32 * row_h).abs() < n as f32 * 0.2 + 0.5, "galley {} rows {n} row_h {row_h}", g.1.height());
    // Line 3's number is on the row after the long line's rows.
    let n3 = texts.iter().find(|(x, _)| x == "3").expect("line 3's number");
    assert!((n3.1.top() - y_of_row(1 + n)).abs() < 1.5, "line 3 on row {}: {} vs {}", 1 + n, n3.1.top(), y_of_row(1 + n));
    // The caret at the long line's end: on its last row, no sideways scroll.
    s.set_caret(Pos::new(1, long.len()));
    s.reveal(false);
    let (out, _) = wrap_view(&ctx, &mut s, size, Vec::new(), &mut t);
    assert_eq!(s.scroll.x, 0.0);
    let (_, rects) = shapes_of(&out);
    let caret = rects.iter().find(|(r, c)| *c == theme::CODE_CARET && r.width() <= 2.5).map(|x| x.0);
    // (The view is not focused: no caret drawn; the line's highlight covers its rows.)
    let hl = rects.iter().find(|(_, c)| *c == theme::CODE_LINE).map(|x| x.0);
    if let Some(c) = caret {
        assert!((c.top() - y_of_row(n)).abs() < 1.5, "the caret on the last row");
    }
    if let Some(h) = hl {
        assert!((h.height() - n as f32 * row_h).abs() < 1.0, "the current line's highlight covers its rows");
    }
    // A click on the long line's second row puts the caret on that row.
    let (_, first_row_text) = (0, g.0.split('\n').next().unwrap().to_string());
    let p = egui::pos2(g.1.left() + 3.5 * ctx.fonts_mut(|f| f.glyph_width(&font(), '0')), y_of_row(2) + row_h / 2.0);
    let ev = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    wrap_view(&ctx, &mut s, size, vec![egui::Event::PointerMoved(p), ev(true)], &mut t);
    wrap_view(&ctx, &mut s, size, vec![ev(false)], &mut t);
    let c = s.caret();
    assert_eq!(c.line, 1);
    assert!(c.col >= first_row_text.len() + 3 && c.col <= first_row_text.len() + 4, "col {} after the first row ({})", c.col, first_row_text.len());
    // Select the long line: a selection rect on each of its rows.
    s.click(Pos::new(1, 0), 1, false);
    s.click(Pos::new(1, long.len()), 1, true);
    let (out, _) = wrap_view(&ctx, &mut s, size, Vec::new(), &mut t);
    let (_, rects) = shapes_of(&out);
    let sel = rects.iter().filter(|(_, c)| *c == theme::CODE_SELECTION).count();
    assert_eq!(sel, n, "a selection rect per row");
    // Fold start: (the long line hidden): next: comes up to row 1.
    s.set_caret(Pos::new(0, 0));
    assert!(s.toggle_fold(0));
    wrap_view(&ctx, &mut s, size, Vec::new(), &mut t);
    let (out, _) = wrap_view(&ctx, &mut s, size, Vec::new(), &mut t);
    let (texts, _) = shapes_of(&out);
    let nn = texts.iter().find(|(x, _)| x == "24").expect("next:'s number");
    assert!((nn.1.top() - y_of_row(1)).abs() < 1.5, "next: on row 1 under the fold: {} vs {} hidden {:?} scroll {:?}", nn.1.top(), y_of_row(1), s.folds.hidden(), s.scroll);
}

/// U7.4 (4): word wrap's cost: 20,000 lines of asm (one in eight a long
/// comment), 900x700 with the minimap: the first frame, a key, a frame.
#[test]
#[ignore]
fn word_wrap_speed() {
    let mut text = String::new();
    for i in 0..20_000 {
        if i % 8 == 0 {
            text.push_str(&format!("; {}\n", "a long comment that goes on and on past the view's right edge ".repeat(3)));
        } else {
            text.push_str(&format!("    ld a,{} ; x\n", i % 200));
        }
    }
    let size = egui::vec2(900.0, 700.0);
    let mut report = Vec::new();
    for wrap in [false, true] {
        let ctx = egui::Context::default();
        let mut s = CodeState::new(&text);
        let mut t = 0.0;
        let first = std::time::Instant::now();
        wrap_view_focus(&ctx, &mut s, size, Vec::new(), &mut t, wrap, true);
        let first = first.elapsed();
        s.set_caret(Pos::new(10_001, 4));
        s.reveal(true);
        wrap_view_focus(&ctx, &mut s, size, Vec::new(), &mut t, wrap, true);
        let keys = 20;
        let k = std::time::Instant::now();
        for _ in 0..keys {
            wrap_view_focus(&ctx, &mut s, size, vec![egui::Event::Text("x".into())], &mut t, wrap, true);
        }
        let typing = k.elapsed() / keys;
        assert!(s.buf.line(10_001).contains("xxxx"), "typed");
        let k = std::time::Instant::now();
        for _ in 0..keys {
            wrap_view_focus(&ctx, &mut s, size, Vec::new(), &mut t, wrap, true);
        }
        let idle = k.elapsed() / keys;
        report.push(format!("wrap {}: first frame {first:?}, a key {typing:?} a frame, a frame without a key {idle:?}", if wrap { "on" } else { "off" }));
    }
    eprintln!("20,000 lines of asm, 900x700 view with the minimap:\n  {}", report.join("\n  "));
}
