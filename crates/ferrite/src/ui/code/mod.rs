//! `CodeView` (U7.1): the Editor's own text widget, in place of egui's
//! `TextEdit` (which cannot do several cursors, folding, inline
//! diagnostics or gutter columns).
//!
//! * A line buffer ([`Buffer`]), selections built for several cursors
//!   ([`Cursors`]), grouped undo ([`buffer::History`]).
//! * Keyboard: arrows, Ctrl+arrows by word, smart Home / End, Ctrl+Home /
//!   End, PgUp / PgDn, Shift to select, Tab / Shift+Tab indent, Ctrl+A,
//!   Ctrl+Z / Ctrl+Y (Ctrl+Shift+Z), Ctrl+Space (completion, U7.3), Enter
//!   keeps the indentation. Mouse: click, drag (scrolls at the edges),
//!   double click a word, triple click a line, Shift+click extends, the
//!   wheel (Shift: sideways), the scroll bars. The clipboard and IME come
//!   as egui events (Copy, Cut, Paste, Ime).
//! * Only the lines on screen are laid out and drawn, so a 20,000-line
//!   file scrolls as fast as a short one; long lines scroll sideways.
//! * The gutter: line numbers, the debugger's breakpoints and the line it
//!   stopped on, build errors ([`Marks`]), and a language service's own
//!   columns. Colours are theme tokens (`ui::theme`, `SYN_*`, `CODE_*`).
//!
//! # U7.2: several cursors, folding, the minimap, split views
//!
//! * **Cursors** ([`KEYS`] lists the keys): Alt+click adds (or removes) a
//!   caret, Alt+Shift+drag a column box ([`CodeState::column_select`]),
//!   Ctrl+D the word then each next match ([`CodeState::add_next_match`]),
//!   Ctrl+Shift+L every match, Alt+Shift+Up / Down a caret above / below,
//!   Esc one caret. Every edit (typing, deleting, paste a line a caret,
//!   indent) acts at every caret as one undo step; all are drawn.
//! * **Folding** ([`CodeView::folding`], [`fold`]): the regions by
//!   language, ▾ / ▸ markers right of the line numbers, Ctrl+Shift+[ / ],
//!   Ctrl+Shift+- / = fold all / unfold all, "… N lines" after a folded
//!   line (a click past it opens it). Folds ([`Folds`]) are anchored to
//!   lines and move with the edits; an edit inside one, a caret moved into
//!   one (a find match, a jump, undo) or a new debugger stop inside one
//!   opens it. The regions are recomputed when typing pauses (0.35 s; the
//!   old ones move with the edits meanwhile).
//! * **Rows:** the view draws rows; a folded line's hidden lines have no
//!   row. **The hooks keep buffer positions**: [`Marks`], find matches,
//!   decorations, gutter cells and every [`CodeEvent`] are in buffer lines,
//!   and the view maps them to rows. `decorations` is asked once per run
//!   of lines on screen (a fold between two runs is not asked for), and
//!   `gutter_cell` only for lines shown.
//! * **The minimap** ([`CodeView::minimap`]): token colours at 1 px a
//!   character and 3 px a row, the box of the lines on screen, a click or
//!   drag to scroll, and marks at its right edge for errors, breakpoints,
//!   find matches and carets (over the whole text).
//! * **Split views:** one [`CodeState`] (text, undo) shown twice; the second
//!   view keeps its own [`ViewState`] (cursors, scroll, folds) and swaps it
//!   in to draw ([`CodeState::swap_view`]), then follows the first's edits
//!   ([`ViewState::follow`]). The Editor (`ui::assembler`) owns the split.
//!
//! # Hooks for the language service (U7.3)
//!
//! A [`CodeProvider`] plugs into a view ([`CodeView::provider`]); every
//! method has a default, so a provider implements only what it gives:
//!
//! ```text
//! trait CodeProvider {
//!     // Styled spans (squiggle, underline, background) with a tooltip,
//!     // asked for the lines on screen only.
//!     fn decorations(&mut self, doc: u64, buf: &Buffer, lines: Range<usize>, out: &mut Vec<Decoration>);
//!     // Extra gutter columns (left of the line numbers), e.g. T-states,
//!     // and their cells for the lines on screen.
//!     fn gutter_columns(&self, doc: u64) -> Vec<GutterColumn>;
//!     fn gutter_cell(&mut self, doc: u64, buf: &Buffer, column: usize, line: usize) -> Option<GutterCell>;
//!     // CodeEvent::{Hovered(pos), CursorMoved(pos), Changed(edits),
//!     // CompletionRequested(pos)}; the answer may be a Popup (hover text
//!     // or a completion list) anchored at a text position.
//!     fn event(&mut self, doc: u64, buf: &Buffer, e: &CodeEvent) -> Option<Popup>;
//! }
//! ```
//!
//! `doc` is the tab's id (stable while it is open). Positions are
//! [`Pos`] (0-based line, byte column). `Changed` carries the [`Edit`]s in
//! the order they were applied (undo and redo too), so a service can keep
//! its own copy in step. A completion popup has the keys while it is up:
//! Up / Down choose, Enter or Tab insert (replacing `from..caret`), Esc
//! closes; typing goes on into the text and asks again. [`DemoProvider`]
//! is the test provider (TODO squiggles, a T-states-like column, hover and
//! completion); `FERRITE_EDITOR_DEMO=1` puts it into the Editor.

pub mod buffer;
pub mod find;
pub mod lang;
pub mod fold;
mod wrap;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::{Color32, Event, FontId, Galley, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};

use super::theme;
pub use buffer::{Buffer, Cursors, Edit, Kind, Pos, Sel};
use buffer::{Group, History};
pub use fold::{FoldLang, Folds, Region};

/// The view's own keys and mouse (for the Keys tab; the view acts on them
/// while it has the keyboard, so they never reach the Spectrum).
pub const KEYS: &[(&str, &str)] = &[
    ("Alt+click", "Add a cursor (on a cursor: remove it)"),
    ("Alt+Shift+drag", "Column (box) selection"),
    ("Alt+Shift+Up / Down", "Add a cursor on the line above / below"),
    ("Ctrl+D", "Select the word, then add the next match as a selection"),
    ("Ctrl+Shift+L", "A cursor on every match of the selection or word"),
    ("Esc", "Back to one cursor"),
    ("Ctrl+Shift+[ / ]", "Fold / unfold the block around the cursor"),
    ("Ctrl+Shift+- / =", "Fold all / unfold all"),
    ("Click ▾ / ▸", "Fold / unfold (the gutter, right of the line numbers)"),
    ("Ctrl+Z / Ctrl+Y", "Undo / redo (an edit at every cursor is one step)"),
    ("Ctrl+Space", "Completion"),
];

// ---- The hooks (U7.3) ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecoStyle {
    /// A wavy line under the text (errors, warnings).
    Squiggle,
    Underline,
    /// A tinted background.
    Background,
}

/// A styled span of text, with a tooltip.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoration {
    pub start: Pos,
    pub end: Pos,
    pub style: DecoStyle,
    pub color: Color32,
    pub tooltip: Option<String>,
}

/// A gutter column of a provider: its name (the header's tooltip) and its
/// width in characters.
#[derive(Clone, Debug, PartialEq)]
pub struct GutterColumn {
    pub name: String,
    pub chars: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GutterCell {
    pub text: String,
    pub color: Option<Color32>,
    pub tooltip: Option<String>,
}

/// What happened in a view, for its provider (and the owner).
#[derive(Clone, Debug, PartialEq)]
pub enum CodeEvent {
    /// The pointer rested on this place (once per place).
    Hovered(Pos),
    /// The primary caret moved (at most once a frame).
    CursorMoved(Pos),
    /// The text changed: the edits, in the order applied.
    Changed(Vec<Edit>),
    /// Ctrl+Space, or typing on while a completion list is up.
    CompletionRequested(Pos),
    /// U7.4: signature help: Ctrl+Shift+Space, a `(` or `,` typed, and
    /// any edit while it is up (a `)` closing the call closes it: the
    /// provider answers nothing).
    SignatureRequested(Pos),
    /// U7.4: quick fixes for the line: Ctrl+. or a click on the gutter's
    /// lightbulb.
    ActionsRequested(Pos),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupKind {
    Hover,
    Completion,
    /// U7.4: signature help (above the line; `text`'s first line is the
    /// signature, `emphasis` the parameter being written).
    Signature,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PopupItem {
    pub label: String,
    pub detail: String,
    /// The text inserted (in place of `Popup::from..caret`).
    pub insert: String,
}

/// A popup anchored at a text position: hover text, or a list to choose
/// from with the keyboard.
#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub kind: PopupKind,
    pub at: Pos,
    pub text: String,
    pub items: Vec<PopupItem>,
    pub selected: usize,
    /// A completion replaces the text from here to the caret.
    pub from: Pos,
    /// Bytes of `text` drawn stronger (signature help's parameter).
    pub emphasis: Option<(usize, usize)>,
}

/// The language service's side of a view (see the module's doc).
pub trait CodeProvider {
    fn decorations(&mut self, _doc: u64, _buf: &Buffer, _lines: Range<usize>, _out: &mut Vec<Decoration>) {}
    fn gutter_columns(&self, _doc: u64) -> Vec<GutterColumn> {
        Vec::new()
    }
    fn gutter_cell(&mut self, _doc: u64, _buf: &Buffer, _column: usize, _line: usize) -> Option<GutterCell> {
        None
    }
    fn event(&mut self, _doc: u64, _buf: &Buffer, _e: &CodeEvent) -> Option<Popup> {
        None
    }
    /// U7.4: a line with quick fixes (the gutter's lightbulb).
    fn lightbulb(&self, _doc: u64) -> Option<usize> {
        None
    }
}

/// No language service.
pub struct NoProvider;
impl CodeProvider for NoProvider {}

/// The test provider (and `FERRITE_EDITOR_DEMO=1`): squiggles under TODO
/// and FIXME, a column with a made-up cost per line, the word under the
/// pointer as hover text, and Z80 mnemonics to complete.
#[derive(Default)]
pub struct DemoProvider {
    pub events: Vec<CodeEvent>,
}

const DEMO_WORDS: &[(&str, &str)] = &[
    ("call", "call a routine"),
    ("cp", "compare with A"),
    ("djnz", "decrement B, jump if not zero"),
    ("jp", "jump"),
    ("jr", "jump relative"),
    ("ld", "load"),
    ("ldd", "load and decrement"),
    ("lddr", "block copy down"),
    ("ldi", "load and increment"),
    ("ldir", "block copy up"),
    ("pop", "pop a pair"),
    ("push", "push a pair"),
    ("ret", "return"),
];

impl CodeProvider for DemoProvider {
    fn decorations(&mut self, _doc: u64, buf: &Buffer, lines: Range<usize>, out: &mut Vec<Decoration>) {
        for l in lines {
            let t = buf.line(l);
            for (word, color, style) in
                [("TODO", theme::WARN, DecoStyle::Squiggle), ("FIXME", theme::ERROR, DecoStyle::Squiggle), ("NOTE", theme::OK, DecoStyle::Underline)]
            {
                for (i, _) in t.match_indices(word) {
                    out.push(Decoration {
                        start: Pos::new(l, i),
                        end: Pos::new(l, i + word.len()),
                        style,
                        color,
                        tooltip: Some(format!("⚠ Demo provider: a {word} (U7.3 puts the language service's diagnostics here)")),
                    });
                }
            }
        }
    }

    fn gutter_columns(&self, _doc: u64) -> Vec<GutterColumn> {
        vec![GutterColumn { name: "Demo: a made-up cost per line (U7.3: T-states)".into(), chars: 3 }]
    }

    fn gutter_cell(&mut self, _doc: u64, buf: &Buffer, _column: usize, line: usize) -> Option<GutterCell> {
        let t = buf.line(line).trim();
        if t.is_empty() || t.starts_with(';') || t.starts_with("//") || t.ends_with(':') {
            return None;
        }
        Some(GutterCell { text: format!("{}", 4 + (t.len() % 5) * 3), color: None, tooltip: Some("Demo: not real T-states".into()) })
    }

    fn event(&mut self, _doc: u64, buf: &Buffer, e: &CodeEvent) -> Option<Popup> {
        self.events.push(e.clone());
        match e {
            CodeEvent::Hovered(p) => {
                let (a, b) = buf.word_at(*p);
                let w = buf.slice(a, b);
                (!w.trim().is_empty() && w.chars().all(buffer::is_word)).then(|| Popup {
                    kind: PopupKind::Hover,
                    at: a,
                    text: format!("{w}\nDemo provider: U7.3 shows the type, value or contract here."),
                    items: Vec::new(),
                    selected: 0,
                    from: a,
                    emphasis: None,
                })
            }
            CodeEvent::CompletionRequested(p) => {
                let l = buf.line(p.line);
                let mut a = p.col.min(l.len());
                while a > 0 && l[..a].chars().next_back().is_some_and(buffer::is_word) {
                    a = buffer::prev_char(l, a);
                }
                let prefix = l[a..p.col.min(l.len())].to_ascii_lowercase();
                let items: Vec<PopupItem> = DEMO_WORDS
                    .iter()
                    .filter(|(w, _)| w.starts_with(&prefix))
                    .map(|(w, d)| PopupItem { label: w.to_string(), detail: d.to_string(), insert: w.to_string() })
                    .collect();
                (!items.is_empty()).then(|| Popup {
                    kind: PopupKind::Completion,
                    at: Pos::new(p.line, a),
                    text: String::new(),
                    items,
                    selected: 0,
                    from: Pos::new(p.line, a),
                    emphasis: None,
                })
            }
            _ => None,
        }
    }
}

// ---- The gutter's marks ----

/// The debugger's and the build's marks for the gutter (0-based lines).
#[derive(Clone, Debug, Default)]
pub struct Marks {
    /// Line -> (enabled, has a condition).
    pub breakpoints: HashMap<usize, (bool, bool)>,
    /// The line the debugger stopped on.
    pub stopped: Option<usize>,
    /// Build errors: line -> messages.
    pub errors: HashMap<usize, Vec<String>>,
    /// A click on a line number does something (the tooltip says what).
    pub click_hint: Option<String>,
}

// ---- The state of one document's view ----

#[derive(Clone, Copy, Debug)]
enum Drag {
    Char(Pos),
    Word(Pos, Pos),
    Line(usize),
    /// Alt+Shift+drag: a box from this line and character column.
    Column(usize, usize),
}

/// How much the last frame laid out (the scroll test bounds it).
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Lines laid out and drawn.
    pub laid_out: usize,
    /// The whole text was coloured again (it changed).
    pub highlighted: bool,
    /// Lines coloured by the incremental colouring (U7.4), since the
    /// state was made.
    pub coloured: usize,
}

type Spans = Vec<Vec<(u32, u32, Color32)>>;

/// The incremental colouring's cache (U7.4): the state at each line's
/// start and its colours (`None`: to colour again). Lines before `dirty`
/// are right; from `dirty` on they are coloured again when asked for,
/// until a line's new end state equals the next line's cached start state
/// and that line's colours are still there.
#[derive(Clone, Debug)]
struct IncSpans {
    key: usize,
    version: u64,
    states: Vec<u8>,
    spans: Vec<Option<Arc<Vec<(u32, u32, Color32)>>>>,
    dirty: usize,
}

impl IncSpans {
    fn new(key: usize, version: u64, lines: usize) -> IncSpans {
        IncSpans { key, version, states: vec![0; lines], spans: vec![None; lines], dirty: 0 }
    }

    /// Follow an edit: its lines are coloured again, from its first.
    fn edited(&mut self, e: &Edit) {
        let s = e.start.line.min(self.spans.len());
        let old = (e.old_end.line + 1).min(self.spans.len()).max(s);
        let new = e.new_end.line + 1 - e.start.line;
        let st = self.states.get(s).copied().unwrap_or(0);
        self.spans.splice(s..old, std::iter::repeat_n(None, new));
        self.states.splice(s..old, std::iter::repeat_n(st, new));
        self.dirty = self.dirty.min(s);
    }
}

/// A stateful line colouring (U7.4: C and BASIC): the key of its
/// language and `(state at the line's start, the line) -> (colours, state
/// after it)`.
pub type LineHighlighter<'a> = (usize, &'a dyn Fn(u8, &str, FontId) -> (LayoutJob, u8));

/// One document's text, cursors, undo and scroll.
pub struct CodeState {
    pub buf: Buffer,
    pub cursors: Cursors,
    pub history: History,
    /// The text's scroll offset (points).
    pub scroll: Vec2,
    /// Show the primary caret next frame (true: in the middle).
    reveal: Option<bool>,
    drag: Option<Drag>,
    clicks: (f64, Pos, u32),
    /// IME text being composed (drawn at the caret, not yet in the text).
    pub preedit: Option<String>,
    pub popup: Option<Popup>,
    /// U7.4: signature help, above the caret's line (beside a completion
    /// list, which goes below).
    pub signature: Option<Popup>,
    hover: Option<(Pos, f64, bool)>,
    events: Vec<CodeEvent>,
    spans: Option<(u64, usize, Arc<Spans>)>,
    /// U7.4: stateful line colouring (C, BASIC): each line's state and
    /// colours, re-coloured from an edit until a line's state is as before.
    inc: Option<IncSpans>,
    /// Word wrap's rows (U7.4), for the width last drawn.
    wrap_rows: Option<Arc<wrap::WrapRows>>,
    /// Word wrap's width in characters while it is on (Up/Down move by
    /// rows).
    wrap_cols: Option<usize>,
    /// Line-by-line colouring (asm, plain text): by the line's text.
    line_spans: HashMap<u64, Arc<Vec<(u32, u32, Color32)>>>,
    last_caret: Pos,
    bar_drag: Option<(bool, f32)>,
    page_rows: usize,
    pub stats: Stats,
    /// The folded regions (U7.2), anchored to lines.
    pub folds: Folds,
    /// The language's folding rules (the view sets them each frame).
    fold_lang: FoldLang,
    /// The regions: of this text version, or of an older one moved with the
    /// edits since (recomputed once typing pauses).
    regions: Option<(u64, FoldLang, Arc<Vec<Region>>)>,
    /// When the text last changed (the regions wait for a pause).
    edit_time: f64,
    /// The clock as of the last frame.
    now: f64,
    /// The word Ctrl+D started from (its matches are whole words).
    next_word: Option<String>,
    /// The minimap is being dragged.
    mini_drag: bool,
    /// The line the debugger stopped on, as last seen (a new stop there
    /// unfolds it).
    stopped_seen: Option<usize>,
    /// S6: the owner's items at the end of the right-click menu, and the
    /// one chosen with the text position right-clicked.
    pub menu_extra: Vec<String>,
    pub menu_chosen: Option<(String, Pos)>,
    menu_at: Option<Pos>,
}

/// One view's own state of a [`CodeState`]: cursors, scroll, folds and the
/// pointer. A second view of the same text (a split) keeps its own and
/// swaps it in to draw ([`CodeState::swap_view`]).
#[derive(Clone, Debug)]
pub struct ViewState {
    pub cursors: Cursors,
    pub scroll: Vec2,
    pub folds: Folds,
    reveal: Option<bool>,
    drag: Option<Drag>,
    clicks: (f64, Pos, u32),
    preedit: Option<String>,
    popup: Option<Popup>,
    signature: Option<Popup>,
    hover: Option<(Pos, f64, bool)>,
    last_caret: Pos,
    bar_drag: Option<(bool, f32)>,
    page_rows: usize,
    next_word: Option<String>,
    mini_drag: bool,
}

impl ViewState {
    /// The other view's carets and folds after edits made in this one.
    pub fn follow(&mut self, edits: &[Edit]) {
        for e in edits {
            for s in &mut self.cursors.sels {
                s.anchor = follow_pos(s.anchor, e);
                s.head = follow_pos(s.head, e);
            }
            self.folds.edited(e);
        }
        self.cursors.normalize();
        self.last_caret = self.cursors.primary().head;
    }
}

/// `p` after the edit `e` (a place inside the replaced text goes to its
/// start).
pub fn follow_pos(p: Pos, e: &Edit) -> Pos {
    if p <= e.start {
        p
    } else if p >= e.old_end {
        buffer::shift(p, e)
    } else {
        e.start
    }
}

impl Default for CodeState {
    fn default() -> Self {
        CodeState::new("")
    }
}

/// Where the caret goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    Home,
    End,
    DocStart,
    DocEnd,
    PageUp,
    PageDown,
}

const MAC: bool = cfg!(target_os = "macos");

impl CodeState {
    pub fn new(text: &str) -> CodeState {
        CodeState {
            buf: Buffer::new(text),
            cursors: Cursors::default(),
            history: History::default(),
            scroll: Vec2::ZERO,
            reveal: None,
            drag: None,
            clicks: (f64::NEG_INFINITY, Pos::default(), 0),
            preedit: None,
            popup: None,
            signature: None,
            hover: None,
            events: Vec::new(),
            spans: None,
            inc: None,
            wrap_rows: None,
            wrap_cols: None,
            line_spans: HashMap::new(),
            last_caret: Pos::default(),
            bar_drag: None,
            page_rows: 20,
            stats: Stats::default(),
            folds: Folds::default(),
            fold_lang: FoldLang::None,
            regions: None,
            edit_time: f64::NEG_INFINITY,
            now: 0.0,
            next_word: None,
            mini_drag: false,
            stopped_seen: None,
            menu_extra: Vec::new(),
            menu_chosen: None,
            menu_at: None,
        }
    }

    /// A copy of this view's state (a new split of the same text starts
    /// where this one is).
    pub fn view_copy(&self) -> ViewState {
        ViewState {
            cursors: self.cursors.clone(),
            scroll: self.scroll,
            folds: self.folds.clone(),
            reveal: None,
            drag: None,
            clicks: (f64::NEG_INFINITY, Pos::default(), 0),
            preedit: None,
            popup: None,
            signature: None,
            hover: None,
            last_caret: self.last_caret,
            bar_drag: None,
            page_rows: self.page_rows,
            next_word: self.next_word.clone(),
            mini_drag: false,
        }
    }

    /// Swap this state's view with another's (draw a second view of the
    /// same text, then swap back).
    pub fn swap_view(&mut self, v: &mut ViewState) {
        use std::mem::swap;
        swap(&mut self.cursors, &mut v.cursors);
        swap(&mut self.scroll, &mut v.scroll);
        swap(&mut self.folds, &mut v.folds);
        swap(&mut self.reveal, &mut v.reveal);
        swap(&mut self.drag, &mut v.drag);
        swap(&mut self.clicks, &mut v.clicks);
        swap(&mut self.preedit, &mut v.preedit);
        swap(&mut self.popup, &mut v.popup);
        swap(&mut self.signature, &mut v.signature);
        swap(&mut self.hover, &mut v.hover);
        swap(&mut self.last_caret, &mut v.last_caret);
        swap(&mut self.bar_drag, &mut v.bar_drag);
        swap(&mut self.page_rows, &mut v.page_rows);
        swap(&mut self.next_word, &mut v.next_word);
        swap(&mut self.mini_drag, &mut v.mini_drag);
    }

    /// The text changed (every edit, undo and redo come here): the event
    /// for the provider, the folds and the regions follow.
    fn changed(&mut self, edits: Vec<Edit>) {
        for e in &edits {
            self.folds.edited(e);
        }
        if let Some(inc) = &mut self.inc {
            for e in &edits {
                inc.edited(e);
            }
            if inc.spans.len() == self.buf.line_count() {
                inc.version = self.buf.version();
            }
        }
        if let Some((_, _, r)) = &mut self.regions {
            let r = Arc::make_mut(r);
            for e in &edits {
                let (b, delta) = (e.old_end.line, e.new_end.line as isize - e.old_end.line as isize);
                if delta == 0 {
                    continue;
                }
                for x in r.iter_mut() {
                    if x.start > b {
                        x.start = (x.start as isize + delta).max(0) as usize;
                    }
                    if x.end >= b {
                        x.end = (x.end as isize + delta).max(x.start as isize) as usize;
                    }
                }
            }
        }
        self.edit_time = self.now;
        self.events.push(CodeEvent::Changed(edits));
    }

    /// The language's folding rules now.
    #[allow(dead_code)] // (tests)
    pub fn fold_lang(&self) -> FoldLang {
        self.fold_lang
    }

    /// The language's folding rules (the view sets them; the session sets
    /// them before restoring folds).
    pub fn set_fold_lang(&mut self, l: FoldLang) {
        if self.fold_lang != l {
            self.fold_lang = l;
            self.regions = None;
            self.folds.clear();
        }
    }

    /// The fold regions now (computed for this version of the text).
    pub fn regions_now(&mut self) -> Arc<Vec<Region>> {
        let v = self.buf.version();
        if let Some((rv, l, r)) = &self.regions
            && *rv == v
            && *l == self.fold_lang
        {
            return r.clone();
        }
        let r = Arc::new(fold::regions(self.fold_lang, &self.buf));
        self.regions = Some((v, self.fold_lang, r.clone()));
        self.folds.validate(&r);
        r
    }

    /// The regions for drawing: recomputed once the text has not changed
    /// for a moment (typing in a long file stays fast), else last ones
    /// moved with the edits.
    fn regions_lazy(&mut self) -> Arc<Vec<Region>> {
        match &self.regions {
            Some((v, l, r)) if *l == self.fold_lang && (*v == self.buf.version() || self.now - self.edit_time < 0.35) => r.clone(),
            _ => self.regions_now(),
        }
    }

    /// Carets in hidden lines go to their fold's header (after folding).
    fn carets_out_of_folds(&mut self) {
        let mut moved = false;
        for s in &mut self.cursors.sels {
            if self.folds.is_hidden(s.head.line) {
                let l = self.folds.line_of(self.folds.row_of(s.head.line));
                *s = Sel::caret(Pos::new(l, self.buf.line(l).len()));
                moved = true;
            }
        }
        if moved {
            self.cursors.normalize();
        }
    }

    /// Ctrl+Shift+[: fold the innermost region around the caret (not yet
    /// folded).
    pub fn fold_at_caret(&mut self) -> bool {
        let line = self.caret().line;
        let r = self.regions_now();
        let around = r
            .iter()
            .filter(|x| x.start <= line && line <= x.end && !self.folds.is_folded(x.start))
            .min_by_key(|x| x.end - x.start)
            .copied();
        match around {
            Some(x) => {
                self.folds.fold(x);
                self.carets_out_of_folds();
                true
            }
            None => false,
        }
    }

    /// Ctrl+Shift+]: unfold the fold on the caret's line (or around it).
    pub fn unfold_at_caret(&mut self) -> bool {
        let line = self.caret().line;
        if self.folds.unfold(line) {
            return true;
        }
        let around: Vec<usize> = self.folds.folded().iter().filter(|r| r.start <= line && line <= r.end).map(|r| r.start).collect();
        around.iter().fold(false, |a, s| self.folds.unfold(*s) || a)
    }

    /// Fold or unfold the region whose header is `line`.
    pub fn toggle_fold(&mut self, line: usize) -> bool {
        if self.folds.unfold(line) {
            return true;
        }
        let r = self.regions_now();
        match r.iter().find(|x| x.start == line).copied() {
            Some(x) => {
                self.folds.fold(x);
                self.carets_out_of_folds();
                true
            }
            None => false,
        }
    }

    /// Fold every region (the outermost ones show).
    pub fn fold_all(&mut self) {
        let r = self.regions_now();
        for x in r.iter() {
            self.folds.fold(*x);
        }
        self.carets_out_of_folds();
    }

    pub fn unfold_all(&mut self) {
        self.folds.clear();
    }

    /// Fold the regions with these header lines (a session's folds).
    pub fn restore_folds(&mut self, starts: &[usize]) {
        let r = self.regions_now();
        for s in starts {
            if let Some(x) = r.iter().find(|x| x.start == *s) {
                self.folds.fold(*x);
            }
        }
        self.carets_out_of_folds();
    }

    // ---- Several cursors (U7.2) ----

    /// Alt+click: a caret more (or, on a caret, one less).
    pub fn add_cursor(&mut self, p: Pos) {
        let p = self.buf.clamp(p);
        self.history.seal();
        if self.cursors.sels.len() > 1
            && let Some(i) = self.cursors.sels.iter().position(|s| s.is_empty() && s.head == p)
        {
            self.cursors.sels.remove(i);
            self.cursors.primary = self.cursors.sels.len() - 1;
            self.cursors.normalize();
            return;
        }
        self.cursors.add(Sel::caret(p));
    }

    /// The text Ctrl+D and Ctrl+Shift+L look for: the primary selection, or
    /// the word at the caret (selected first; true then).
    fn match_text(&mut self) -> Option<(String, bool)> {
        let s = self.cursors.primary();
        if s.is_empty() {
            let (a, b) = self.buf.word_at(s.head);
            let w = self.buf.slice(a, b);
            if w.is_empty() || !w.chars().all(buffer::is_word) {
                return None;
            }
            let i = self.cursors.primary.min(self.cursors.sels.len() - 1);
            self.cursors.sels[i] = Sel::new(a, b);
            self.cursors.normalize();
            self.next_word = Some(w.clone());
            return Some((w, true));
        }
        Some((self.buf.slice(s.start(), s.end()), false))
    }

    /// Where `needle` occurs (byte ranges; whole words when `word`).
    fn occurrences(&self, needle: &str, word: bool) -> Vec<(usize, usize)> {
        let text = self.buf.text();
        let mut v = Vec::new();
        if needle.is_empty() {
            return v;
        }
        let bytes = text.as_bytes();
        let is_w = |i: usize| text[i..].chars().next().is_some_and(buffer::is_word);
        let mut from = 0;
        while let Some(k) = text[from..].find(needle) {
            let a = from + k;
            let b = a + needle.len();
            let ok = !word || ((a == 0 || !is_w(buffer::prev_char(text, a))) && (b >= bytes.len() || !is_w(b)));
            if ok {
                v.push((a, b));
            }
            from = b.max(a + 1);
            while from < text.len() && !text.is_char_boundary(from) {
                from += 1;
            }
            if v.len() >= 10_000 {
                break;
            }
        }
        v
    }

    /// Ctrl+D: the word at the caret, then each next match of the
    /// selection as one more selection (wrapping at the end).
    pub fn add_next_match(&mut self) -> bool {
        let Some((needle, fresh)) = self.match_text() else { return false };
        self.history.seal();
        if fresh {
            self.reveal(false);
            return true;
        }
        let word = self.next_word.as_deref() == Some(needle.as_str());
        let occ = self.occurrences(&needle, word);
        let taken: Vec<(usize, usize)> = self.cursors.sels.iter().map(|s| (self.buf.offset(s.start()), self.buf.offset(s.end()))).collect();
        let after = self.buf.offset(self.cursors.primary().end());
        let next = occ.iter().filter(|m| m.0 >= after).chain(occ.iter().filter(|m| m.0 < after)).find(|m| !taken.contains(m));
        match next {
            Some(&(a, b)) => {
                let (a, b) = (self.buf.pos_at(a), self.buf.pos_at(b));
                self.cursors.add(Sel::new(a, b));
                self.reveal(false);
                true
            }
            None => false,
        }
    }

    /// Ctrl+Shift+L: a selection on every match of the selection (or the
    /// word at the caret).
    pub fn select_all_matches(&mut self) -> bool {
        let Some((needle, fresh)) = self.match_text() else { return false };
        let word = fresh || self.next_word.as_deref() == Some(needle.as_str());
        let occ = self.occurrences(&needle, word);
        if occ.is_empty() {
            return false;
        }
        let here = self.buf.offset(self.cursors.primary().start());
        let sels: Vec<Sel> = occ.iter().map(|&(a, b)| Sel::new(self.buf.pos_at(a), self.buf.pos_at(b))).collect();
        let primary = occ.iter().position(|m| m.0 == here).unwrap_or(0);
        self.cursors = Cursors { sels, primary };
        self.cursors.normalize();
        self.history.seal();
        true
    }

    /// A box from `(line, col)` to `(line2, col2)` (character columns,
    /// past a line's end too): a selection on each line shown between.
    pub fn column_select(&mut self, line: usize, col: usize, line2: usize, col2: usize) {
        let last = self.buf.line_count() - 1;
        let (a, b) = (line.min(line2).min(last), line.max(line2).min(last));
        let mut sels = Vec::new();
        let mut primary = 0;
        let mut l = a;
        loop {
            if !self.folds.is_hidden(l) {
                let s = Sel::new(Pos::new(l, self.buf.col_of_char(l, col)), Pos::new(l, self.buf.col_of_char(l, col2)));
                if l == line2.min(last) {
                    primary = sels.len();
                }
                sels.push(s);
            }
            if l >= b {
                break;
            }
            l += 1;
        }
        if sels.is_empty() {
            return;
        }
        self.cursors = Cursors { sels, primary };
        self.cursors.normalize();
    }

    /// Alt+Shift+Up / Down: a caret more on the line above the top one
    /// (below the bottom one), at the same column.
    pub fn add_cursor_vertical(&mut self, down: bool) -> bool {
        let s = if down { *self.cursors.sels.last().unwrap_or(&Sel::default()) } else { self.cursors.sels[0] };
        let goal = s.goal.unwrap_or_else(|| self.buf.char_col(s.head));
        let row = self.folds.row_of(s.head.line);
        let rows = self.folds.rows(self.buf.line_count());
        let target = if down {
            if row + 1 >= rows {
                return false;
            }
            row + 1
        } else {
            if row == 0 {
                return false;
            }
            row - 1
        };
        let line = self.folds.line_of(target);
        let p = Pos::new(line, self.buf.col_of_char(line, goal));
        self.cursors.add(Sel { anchor: p, head: p, goal: Some(goal) });
        self.history.seal();
        self.reveal(false);
        true
    }

    pub fn text(&self) -> &str {
        self.buf.text()
    }

    /// The primary caret.
    pub fn caret(&self) -> Pos {
        self.cursors.primary().head
    }

    pub fn caret_offset(&self) -> usize {
        self.buf.offset(self.caret())
    }

    /// The events since the last call (the view hands them to its
    /// provider; tests read them).
    pub fn take_events(&mut self) -> Vec<CodeEvent> {
        std::mem::take(&mut self.events)
    }

    /// Scroll the primary caret into view next frame.
    pub fn reveal(&mut self, center: bool) {
        self.reveal = Some(center || self.reveal == Some(true));
    }

    pub fn set_caret(&mut self, p: Pos) {
        self.cursors = Cursors::one(self.buf.clamp(p));
        self.history.seal();
    }

    pub fn select(&mut self, anchor: Pos, head: Pos) {
        self.cursors = Cursors::from_sel(Sel::new(self.buf.clamp(anchor), self.buf.clamp(head)));
        self.history.seal();
    }

    /// Select bytes `a..b` of the text.
    pub fn select_offsets(&mut self, a: usize, b: usize) {
        let (a, b) = (self.buf.pos_at(a), self.buf.pos_at(b));
        self.select(a, b);
    }

    /// One undoable change: non-overlapping replacements sorted by start.
    /// The carets go to the replacements' ends (or `after`).
    pub fn change(&mut self, changes: &[(Pos, Pos, String)], kind: Kind, now: f64, after: Option<Cursors>) {
        if changes.is_empty() {
            return;
        }
        let before = self.cursors.clone();
        let (edits, ends) = self.buf.apply(changes);
        self.cursors = match after {
            Some(c) => c,
            None => {
                let mut c = Cursors { sels: ends.iter().map(|p| Sel::caret(*p)).collect(), primary: before.primary.min(ends.len() - 1) };
                c.normalize();
                c
            }
        };
        let c = self.cursors.clone();
        for s in &mut self.cursors.sels {
            *s = Sel { anchor: self.buf.clamp(s.anchor), head: self.buf.clamp(s.head), goal: None };
        }
        self.history.record(Group { edits: edits.clone(), before, after: c, kind, time: now });
        self.changed(edits);
        self.reveal(false);
    }

    /// Replace the whole text (one undo step); the caret stays where it
    /// can.
    pub fn set_text(&mut self, text: &str, now: f64) {
        if self.buf.text() == text {
            return;
        }
        let keep = self.caret();
        let end = self.buf.end();
        self.change(&[(Pos::default(), end, text.to_string())], Kind::Other, now, None);
        let p = self.buf.clamp(keep);
        self.cursors = Cursors::one(p);
        self.history.seal();
    }

    /// Add text at the end (one undo step).
    pub fn append(&mut self, text: &str, now: f64) {
        let end = self.buf.end();
        let keep = self.cursors.clone();
        self.change(&[(end, end, text.to_string())], Kind::Other, now, Some(keep));
        self.history.seal();
    }

    pub fn undo(&mut self) -> bool {
        match self.history.undo(&mut self.buf) {
            Some((edits, c)) => {
                self.cursors = c;
                self.changed(edits);
                self.reveal(false);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.history.redo(&mut self.buf) {
            Some((edits, c)) => {
                self.cursors = c;
                self.changed(edits);
                self.reveal(false);
                true
            }
            None => false,
        }
    }

    /// Each selection replaced by `text`.
    fn replace_sels(&mut self, text: &str, kind: Kind, now: f64) {
        let changes: Vec<(Pos, Pos, String)> = self.cursors.sels.iter().map(|s| (s.start(), s.end(), text.to_string())).collect();
        self.change(&changes, kind, now, None);
    }

    /// Typed text (at every cursor).
    pub fn type_text(&mut self, text: &str, now: f64) {
        if text.is_empty() {
            return;
        }
        self.replace_sels(text, Kind::Typing, now);
        // A completion list follows the word typed.
        if self.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Completion) {
            if text.chars().all(buffer::is_word) {
                self.events.push(CodeEvent::CompletionRequested(self.caret()));
            } else {
                self.popup = None;
            }
        } else if self.popup.is_some() {
            self.popup = None;
        }
        // Signature help (U7.4): a call opened or its next argument; while
        // it is up every edit asks again (the parameter moves on, a `)`
        // closes it).
        if text.ends_with(['(', ',']) || self.signature.is_some() {
            self.events.push(CodeEvent::SignatureRequested(self.caret()));
        }
    }

    /// Enter: a new line with the indentation of this one.
    pub fn newline(&mut self, now: f64) {
        let changes: Vec<(Pos, Pos, String)> = self
            .cursors
            .sels
            .iter()
            .map(|s| {
                let indent = self.buf.indent_of(s.start().line);
                let indent = &indent[..indent.len().min(s.start().col)];
                (s.start(), s.end(), format!("\n{indent}"))
            })
            .collect();
        self.change(&changes, Kind::Typing, now, None);
        self.popup = None;
    }

    /// Backspace (`word`: Ctrl+Backspace).
    pub fn backspace(&mut self, word: bool, now: f64) {
        let changes: Vec<(Pos, Pos, String)> = self
            .cursors
            .sels
            .iter()
            .map(|s| {
                if !s.is_empty() {
                    (s.start(), s.end(), String::new())
                } else {
                    let a = if word { self.buf.word_left(s.head) } else { self.buf.left(s.head) };
                    (a, s.head, String::new())
                }
            })
            .collect();
        self.delete_ranges(changes, now);
    }

    /// Delete (`word`: Ctrl+Delete).
    pub fn delete(&mut self, word: bool, now: f64) {
        let changes: Vec<(Pos, Pos, String)> = self
            .cursors
            .sels
            .iter()
            .map(|s| {
                if !s.is_empty() {
                    (s.start(), s.end(), String::new())
                } else {
                    let b = if word { self.buf.word_right(s.head) } else { self.buf.right(s.head) };
                    (s.head, b, String::new())
                }
            })
            .collect();
        self.delete_ranges(changes, now);
    }

    fn delete_ranges(&mut self, mut changes: Vec<(Pos, Pos, String)>, now: f64) {
        changes.retain(|c| c.0 != c.1);
        changes.sort_by_key(|c| c.0);
        changes.dedup_by(|b, a| {
            // Overlapping deletions (two carets): one range.
            if b.0 <= a.1 {
                a.1 = a.1.max(b.1);
                true
            } else {
                false
            }
        });
        if changes.is_empty() {
            return;
        }
        self.change(&changes, Kind::Deleting, now, None);
        if self.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Completion) {
            self.events.push(CodeEvent::CompletionRequested(self.caret()));
        } else {
            self.popup = None;
        }
    }

    /// The lines the selections touch (a selection ending at a line's
    /// start leaves that line out).
    fn sel_lines(&self) -> Vec<usize> {
        let mut v = Vec::new();
        for s in &self.cursors.sels {
            let (a, b) = (s.start(), s.end());
            let last = if b.col == 0 && b.line > a.line { b.line - 1 } else { b.line };
            for l in a.line..=last {
                if v.last() != Some(&l) {
                    v.push(l);
                }
            }
        }
        v.dedup();
        v
    }

    /// Tab: indent the selected lines (or type an indent); Shift+Tab:
    /// outdent them.
    pub fn indent(&mut self, out: bool, now: f64) {
        let multi = self.cursors.sels.iter().any(|s| s.start().line != s.end().line);
        let unit = self.buf.indent_unit();
        if !out && !multi {
            self.replace_sels(unit, Kind::Other, now);
            self.history.seal();
            return;
        }
        let lines = self.sel_lines();
        let mut changes = Vec::new();
        for &l in &lines {
            let t = self.buf.line(l);
            if out {
                let n = if t.starts_with('\t') { 1 } else { t.len() - t.trim_start_matches(' ').len() };
                let n = n.min(if t.starts_with('\t') { 1 } else { 4 });
                if n > 0 {
                    changes.push((Pos::new(l, 0), Pos::new(l, n), String::new()));
                }
            } else if !t.is_empty() {
                changes.push((Pos::new(l, 0), Pos::new(l, 0), unit.to_string()));
            }
        }
        if changes.is_empty() {
            return;
        }
        // The selections move with their lines' text.
        let before = self.cursors.clone();
        let (edits, _) = self.buf.apply(&changes);
        let fix = |p: Pos| -> Pos {
            let mut col = p.col as isize;
            for (a, b, t) in &changes {
                if a.line == p.line {
                    if out {
                        col -= (b.col.min(p.col.max(a.col)) - a.col) as isize;
                    } else if p.col > 0 || multi {
                        col += t.len() as isize;
                    }
                }
            }
            Pos::new(p.line, col.max(0) as usize)
        };
        let mut after = before.clone();
        for s in &mut after.sels {
            *s = Sel::new(self.buf.clamp(fix(s.anchor)), self.buf.clamp(fix(s.head)));
        }
        self.cursors = after.clone();
        self.history.record(Group { edits: edits.clone(), before, after, kind: Kind::Other, time: now });
        self.history.seal();
        self.changed(edits);
    }

    pub fn select_all(&mut self) {
        self.cursors = Cursors::from_sel(Sel::new(Pos::default(), self.buf.end()));
        self.history.seal();
    }

    /// The text Copy takes: the selections (one a line), else the caret's
    /// whole lines.
    pub fn copy_text(&self) -> String {
        if self.cursors.sels.iter().all(Sel::is_empty) {
            let mut s = String::new();
            for s0 in &self.cursors.sels {
                s.push_str(self.buf.line(s0.head.line));
                s.push('\n');
            }
            return s;
        }
        let parts: Vec<String> = self.cursors.sels.iter().filter(|s| !s.is_empty()).map(|s| self.buf.slice(s.start(), s.end())).collect();
        parts.join("\n")
    }

    /// Cut: copies and deletes (the caret's line when nothing is
    /// selected).
    pub fn cut(&mut self, now: f64) -> String {
        let text = self.copy_text();
        let changes: Vec<(Pos, Pos, String)> = self
            .cursors
            .sels
            .iter()
            .map(|s| {
                if s.is_empty() {
                    let (a, b) = self.buf.line_range(s.head.line);
                    (a, b, String::new())
                } else {
                    (s.start(), s.end(), String::new())
                }
            })
            .collect();
        let mut changes = changes;
        changes.dedup();
        self.change(&changes, Kind::Other, now, None);
        self.history.seal();
        text
    }

    /// Paste: one line of the clipboard a cursor when the counts match.
    pub fn paste(&mut self, text: &str, now: f64) {
        let text = text.replace("\r\n", "\n");
        let n = self.cursors.sels.len();
        let parts: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
        let changes: Vec<(Pos, Pos, String)> = if n > 1 && parts.len() == n {
            self.cursors.sels.iter().zip(parts).map(|(s, p)| (s.start(), s.end(), p.to_string())).collect()
        } else {
            self.cursors.sels.iter().map(|s| (s.start(), s.end(), text.clone())).collect()
        };
        self.change(&changes, Kind::Other, now, None);
        self.history.seal();
    }

    /// Composed text (IME): shown while composing, typed on commit.
    pub fn ime(&mut self, e: &egui::ImeEvent, now: f64) {
        #[allow(deprecated)]
        match e {
            egui::ImeEvent::Preedit { text, .. } => {
                self.preedit = (!text.is_empty()).then(|| text.clone());
            }
            egui::ImeEvent::Commit(text) => {
                self.preedit = None;
                if !text.is_empty() {
                    self.type_text(text, now);
                }
            }
            egui::ImeEvent::DeleteSurrounding { before_chars, after_chars } => {
                let changes: Vec<(Pos, Pos, String)> = self
                    .cursors
                    .sels
                    .iter()
                    .map(|s| {
                        let mut a = s.start();
                        for _ in 0..*before_chars {
                            a = self.buf.left(a);
                        }
                        let mut b = s.end();
                        for _ in 0..*after_chars {
                            b = self.buf.right(b);
                        }
                        (a, b, String::new())
                    })
                    .collect();
                self.delete_ranges(changes, now);
            }
            _ => self.preedit = None,
        }
    }

    /// Move every caret (`extend`: keep the anchors, Shift).
    pub fn move_caret(&mut self, how: Move, extend: bool) {
        let rows = self.page_rows as isize;
        let b = &self.buf;
        for s in &mut self.cursors.sels {
            let collapse = !extend && !s.is_empty();
            let head = match how {
                Move::Left if collapse => s.start(),
                Move::Right if collapse => s.end(),
                Move::Left => b.left(s.head),
                Move::Right => b.right(s.head),
                Move::WordLeft => b.word_left(s.head),
                Move::WordRight => b.word_right(s.head),
                Move::Home => b.smart_home(s.head),
                Move::End => b.line_end(s.head),
                Move::DocStart => Pos::default(),
                Move::DocEnd => b.end(),
                // Word wrap (U7.4): Up/Down move by rows.
                Move::Up | Move::Down if self.wrap_cols.is_some() => {
                    let n = if matches!(how, Move::Up) { -1 } else { 1 };
                    let v = wrap::vertical_wrapped(b, &self.folds, s, n, self.wrap_cols.unwrap_or(80));
                    *s = if extend { v } else { Sel { anchor: v.head, head: v.head, goal: v.goal } };
                    continue;
                }
                Move::Up | Move::Down | Move::PageUp | Move::PageDown => {
                    let n = match how {
                        Move::Up => -1,
                        Move::Down => 1,
                        Move::PageUp => -rows,
                        _ => rows,
                    };
                    let v = if self.folds.is_empty() { b.vertical(s, n) } else { vertical_folded(b, &self.folds, s, n) };
                    *s = if extend { v } else { Sel { anchor: v.head, head: v.head, goal: v.goal } };
                    continue;
                }
            };
            // Over a fold, not into it.
            let head = if self.folds.is_hidden(head.line) {
                let header = self.folds.line_of(self.folds.row_of(head.line));
                if head < s.head {
                    Pos::new(header, b.line(header).len())
                } else {
                    let next = self.folds.line_of(self.folds.row_of(header) + 1);
                    if next > header { Pos::new(next, 0) } else { s.head }
                }
            } else {
                head
            };
            *s = if extend { Sel { anchor: s.anchor, head, goal: None } } else { Sel::caret(head) };
        }
        self.cursors.normalize();
        self.history.seal();
        if matches!(how, Move::PageUp | Move::PageDown) {
            self.reveal(true);
        } else {
            self.reveal(false);
        }
    }

    /// A key while the view has the keyboard; true when it acted.
    pub fn key(&mut self, key: Key, m: Modifiers, now: f64) -> bool {
        let word = if MAC { m.alt } else { m.ctrl };
        let cmd = m.command;
        let shift = m.shift;
        let mv = |s: &mut CodeState, how| {
            s.move_caret(how, shift);
            true
        };
        match key {
            Key::ArrowLeft if MAC && cmd => mv(self, Move::Home),
            Key::ArrowRight if MAC && cmd => mv(self, Move::End),
            Key::ArrowLeft if m.alt && !MAC => false,
            Key::ArrowRight if m.alt && !MAC => false,
            // U7.2: several cursors and folding.
            Key::ArrowUp if m.alt && shift => self.add_cursor_vertical(false) || true,
            Key::ArrowDown if m.alt && shift => self.add_cursor_vertical(true) || true,
            Key::D if cmd && !shift && !m.alt => self.add_next_match() || true,
            Key::L if cmd && shift => self.select_all_matches() || true,
            Key::OpenBracket | Key::OpenCurlyBracket if cmd && shift => self.fold_at_caret() || true,
            Key::CloseBracket | Key::CloseCurlyBracket if cmd && shift => self.unfold_at_caret() || true,
            Key::Minus if cmd && shift => {
                self.fold_all();
                true
            }
            Key::Plus | Key::Equals if cmd && shift => {
                self.unfold_all();
                true
            }
            Key::ArrowLeft => mv(self, if word { Move::WordLeft } else { Move::Left }),
            Key::ArrowRight => mv(self, if word { Move::WordRight } else { Move::Right }),
            Key::ArrowUp if MAC && cmd => mv(self, Move::DocStart),
            Key::ArrowDown if MAC && cmd => mv(self, Move::DocEnd),
            Key::ArrowUp => mv(self, Move::Up),
            Key::ArrowDown => mv(self, Move::Down),
            Key::Home if cmd => mv(self, Move::DocStart),
            Key::End if cmd => mv(self, Move::DocEnd),
            Key::Home => mv(self, Move::Home),
            Key::End => mv(self, Move::End),
            Key::PageUp => mv(self, Move::PageUp),
            Key::PageDown => mv(self, Move::PageDown),
            Key::Backspace => {
                self.backspace(word, now);
                true
            }
            Key::Delete => {
                self.delete(word, now);
                true
            }
            Key::Enter if !cmd && !m.alt => {
                self.newline(now);
                true
            }
            Key::Tab if !cmd && !m.alt => {
                self.indent(shift, now);
                true
            }
            Key::A if cmd && !shift => {
                self.select_all();
                true
            }
            Key::Z if cmd && shift => self.redo() || true,
            Key::Z if cmd => self.undo() || true,
            Key::Y if cmd && !MAC => self.redo() || true,
            Key::Space if m.ctrl && m.shift => {
                self.events.push(CodeEvent::SignatureRequested(self.caret()));
                true
            }
            Key::Space if m.ctrl => {
                self.events.push(CodeEvent::CompletionRequested(self.caret()));
                true
            }
            Key::Period if cmd && !shift => {
                self.events.push(CodeEvent::ActionsRequested(self.caret()));
                true
            }
            Key::Escape if self.signature.is_some() => {
                self.signature = None;
                true
            }
            Key::Escape if self.cursors.sels.len() > 1 => {
                self.cursors.collapse();
                true
            }
            _ => false,
        }
    }

    /// A key while a popup is up: true when the popup took it.
    pub fn popup_key(&mut self, key: Key, now: f64) -> bool {
        let Some(p) = &mut self.popup else { return false };
        match p.kind {
            PopupKind::Hover => {
                self.popup = None;
                key == Key::Escape
            }
            PopupKind::Signature => false,
            PopupKind::Completion => match key {
                Key::ArrowUp => {
                    p.selected = (p.selected + p.items.len() - 1) % p.items.len().max(1);
                    true
                }
                Key::ArrowDown => {
                    p.selected = (p.selected + 1) % p.items.len().max(1);
                    true
                }
                Key::Enter | Key::Tab => {
                    let i = p.selected;
                    self.accept(i, now);
                    true
                }
                Key::Escape => {
                    self.popup = None;
                    true
                }
                Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End | Key::PageUp | Key::PageDown => {
                    self.popup = None;
                    false
                }
                _ => false,
            },
        }
    }

    /// Insert completion item `i`.
    pub fn accept(&mut self, i: usize, now: f64) {
        let Some(p) = self.popup.take() else { return };
        let Some(item) = p.items.get(i) else { return };
        let caret = self.caret();
        let from = if p.from <= caret && p.from.line == caret.line { p.from } else { caret };
        self.change(&[(from, caret, item.insert.clone())], Kind::Other, now, None);
        self.history.seal();
    }

    /// A press in the text: `count` 1 places the caret (Shift: extends),
    /// 2 selects the word, 3 the line; a drag then extends by the same.
    pub fn click(&mut self, p: Pos, count: u32, extend: bool) {
        let p = self.buf.clamp(p);
        self.history.seal();
        if self.popup.as_ref().is_some_and(|x| x.kind == PopupKind::Completion) {
            self.popup = None;
        }
        match count {
            1 => {
                if extend {
                    let s = self.cursors.primary();
                    self.cursors = Cursors::from_sel(Sel::new(s.anchor, p));
                } else {
                    self.cursors = Cursors::one(p);
                }
                self.drag = Some(Drag::Char(self.cursors.primary().anchor));
            }
            2 => {
                let (a, b) = self.buf.word_at(p);
                self.cursors = Cursors::from_sel(Sel::new(a, b));
                self.drag = Some(Drag::Word(a, b));
            }
            _ => {
                let (a, b) = self.buf.line_range(p.line);
                self.cursors = Cursors::from_sel(Sel::new(a, b));
                self.drag = Some(Drag::Line(p.line));
            }
        }
    }

    /// The pointer moved to `p` while pressed.
    pub fn drag_to(&mut self, p: Pos) {
        let p = self.buf.clamp(p);
        let s = match self.drag {
            None | Some(Drag::Column(..)) => return,
            Some(Drag::Char(anchor)) => Sel::new(anchor, p),
            Some(Drag::Word(a, b)) => {
                let (wa, wb) = self.buf.word_at(p);
                if p < a { Sel::new(b, wa) } else { Sel::new(a, wb.max(b)) }
            }
            Some(Drag::Line(l)) => {
                let (la, lb) = self.buf.line_range(l);
                let (pa, pb) = self.buf.line_range(p.line);
                if p.line < l { Sel::new(lb, pa) } else { Sel::new(la, pb) }
            }
        };
        self.cursors = Cursors::from_sel(s);
    }

    pub fn release(&mut self) {
        self.drag = None;
        self.bar_drag = None;
        self.mini_drag = false;
    }

    /// Line `l` coloured by `hl` on its own (a language whose colouring
    /// needs no other line): only the lines on screen are coloured, also
    /// while typing.
    fn line_spans(&mut self, key: usize, hl: &dyn Fn(&str, FontId) -> LayoutJob, l: usize, font: &FontId) -> Arc<Vec<(u32, u32, Color32)>> {
        use std::hash::{Hash, Hasher};
        let t = shown(self.buf.line(l));
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (key, t).hash(&mut h);
        let h = h.finish();
        if let Some(s) = self.line_spans.get(&h) {
            return s.clone();
        }
        let job = hl(t, font.clone());
        let v: Vec<(u32, u32, Color32)> =
            job.sections.iter().map(|s| (s.byte_range.start.0 as u32, s.byte_range.end.0 as u32, s.format.color)).collect();
        if self.line_spans.len() > 20_000 {
            self.line_spans.clear();
        }
        let v = Arc::new(v);
        self.line_spans.insert(h, v.clone());
        self.stats.highlighted = true;
        v
    }

    /// The view's rows (U7.4): with word wrap at `cols`, cached while
    /// the text, width and folds stay.
    fn row_map(&mut self, cols: Option<usize>) -> wrap::RowMap {
        let wrap = cols.map(|c| {
            let w = match &self.wrap_rows {
                Some(w) if w.fits(&self.buf, &self.folds, c) => w.clone(),
                _ => Arc::new(wrap::WrapRows::new(&self.buf, &self.folds, c)),
            };
            self.wrap_rows = Some(w.clone());
            (w, c)
        });
        wrap::RowMap { folds: self.folds.clone(), wrap }
    }

    /// Line `l` coloured by a stateful line colouring (U7.4): the lines
    /// before it that changed are coloured first, from the first changed
    /// one until the states agree again. Typing in a 20,000-line C file
    /// colours one line, or a few; opening a comment colours on to the
    /// lines asked for (those on screen), the rest when they are shown.
    fn inc_spans(&mut self, key: usize, hl: &dyn Fn(u8, &str, FontId) -> (LayoutJob, u8), l: usize, font: &FontId) -> Arc<Vec<(u32, u32, Color32)>> {
        let n = self.buf.line_count();
        let fresh = match &self.inc {
            Some(c) => c.key != key || c.version != self.buf.version() || c.spans.len() != n,
            None => true,
        };
        if fresh {
            self.inc = Some(IncSpans::new(key, self.buf.version(), n));
        }
        let inc = self.inc.as_mut().unwrap();
        let l = l.min(n.saturating_sub(1));
        while inc.dirty <= l && inc.dirty < n {
            let d = inc.dirty;
            let (job, out) = hl(inc.states[d], shown(self.buf.line(d)), font.clone());
            let v: Vec<(u32, u32, Color32)> =
                job.sections.iter().map(|s| (s.byte_range.start.0 as u32, s.byte_range.end.0 as u32, s.format.color)).collect();
            inc.spans[d] = Some(Arc::new(v));
            self.stats.highlighted = true;
            self.stats.coloured += 1;
            if d + 1 >= n {
                inc.dirty = n;
            } else if inc.spans[d + 1].is_some() && inc.states[d + 1] == out {
                // The same state as before: the lines after are right up
                // to the next line an edit touched.
                inc.dirty = inc.spans[d + 1..].iter().position(Option::is_none).map_or(n, |i| d + 1 + i);
            } else {
                inc.states[d + 1] = out;
                inc.spans[d + 1] = None;
                inc.dirty = d + 1;
            }
        }
        inc.spans.get(l).cloned().flatten().unwrap_or_default()
    }

    /// The text coloured by `hl` (whole, once per version), split by line.
    fn spans(&mut self, key: usize, hl: &dyn Fn(&str, FontId) -> LayoutJob, font: &FontId) -> Arc<Spans> {
        if let Some((v, k, s)) = &self.spans
            && *v == self.buf.version()
            && *k == key
        {
            return s.clone();
        }
        self.stats.highlighted = true;
        let text = self.buf.text();
        let job = hl(text, font.clone());
        let mut out: Spans = vec![Vec::new(); self.buf.line_count()];
        if job.text.len() == text.len() {
            for sec in &job.sections {
                let (mut a, b) = (sec.byte_range.start.0, sec.byte_range.end.0);
                while a < b {
                    let p = self.buf.pos_at(a);
                    let line_end = self.buf.offset(Pos::new(p.line, usize::MAX));
                    let e = b.min(line_end);
                    if e > a {
                        out[p.line].push((p.col as u32, (p.col + e - a) as u32, sec.format.color));
                    }
                    a = if e == line_end { e + 1 } else { e };
                }
            }
        }
        let s = Arc::new(out);
        self.spans = Some((self.buf.version(), key, s.clone()));
        s
    }
}

// ---- The widget ----

/// What a frame of the view did.
#[allow(dead_code)] // (the owner reads what it needs)
pub struct CodeOutput {
    pub response: egui::Response,
    /// A line number was clicked (0-based).
    pub gutter_click: Option<usize>,
    /// The events of this frame (already given to the provider).
    pub events: Vec<CodeEvent>,
}

/// The colouring of a language: a key for the cache and the function.
pub type Highlighter<'a> = (usize, &'a dyn Fn(&str, FontId) -> LayoutJob);

/// The view of a [`CodeState`] (see the module's doc).
pub struct CodeView<'a> {
    id: egui::Id,
    state: &'a mut CodeState,
    highlight: Option<Highlighter<'a>>,
    stateful: Option<LineHighlighter<'a>>,
    marks: Option<&'a Marks>,
    find: &'a [(usize, usize)],
    find_current: Option<usize>,
    provider: Option<&'a mut dyn CodeProvider>,
    label: String,
    doc: u64,
    font: FontId,
    line_local: bool,
    fold_lang: FoldLang,
    minimap: bool,
    wrap: bool,
}

const PAD_X: f32 = 4.0;
const PAD_Y: f32 = 2.0;
const BAR: f32 = 10.0;
/// The fold markers' column (U7.2).
const FOLD_W: f32 = 12.0;
/// The minimap (U7.2): its width, a row's height and a character's width.
pub const MINI_W: f32 = 76.0;
const MINI_ROW: f32 = 3.0;
const MINI_CHAR: f32 = 1.0;

impl<'a> CodeView<'a> {
    pub fn new(id: egui::Id, state: &'a mut CodeState) -> Self {
        CodeView {
            id,
            state,
            highlight: None,
            stateful: None,
            marks: None,
            find: &[],
            find_current: None,
            provider: None,
            label: "Code".into(),
            doc: 0,
            font: FontId::monospace(13.0),
            line_local: false,
            fold_lang: FoldLang::None,
            minimap: false,
            wrap: false,
        }
    }

    /// Folding by these rules (U7.2): fold markers in the gutter, the fold
    /// keys.
    pub fn folding(mut self, l: FoldLang) -> Self {
        self.fold_lang = l;
        self
    }

    /// The minimap on the right (U7.2).
    pub fn minimap(mut self, on: bool) -> Self {
        self.minimap = on;
        self
    }

    /// Word wrap (U7.4): long lines go on over several rows.
    pub fn wrap(mut self, on: bool) -> Self {
        self.wrap = on;
        self
    }

    /// Colouring of the whole text (it may carry state from line to line:
    /// C comments, BASIC's ASM blocks), once per change.
    #[allow(dead_code)] // (U7.4: C and BASIC colour incrementally; tests compare)
    pub fn highlight(mut self, h: Highlighter<'a>) -> Self {
        self.highlight = Some(h);
        self
    }

    /// Colouring a line at a time (asm, plain text): only the lines on
    /// screen, so typing in a huge file stays fast.
    pub fn highlight_lines(mut self, h: Highlighter<'a>) -> Self {
        self.highlight = Some(h);
        self.line_local = true;
        self
    }

    /// Colouring a line at a time with a state carried from line to line
    /// (U7.4: C comments, BASIC's ASM blocks): an edit colours its lines
    /// and those after it until the state is as before, so typing in a
    /// huge C file stays fast.
    pub fn highlight_stateful(mut self, h: LineHighlighter<'a>) -> Self {
        self.stateful = Some(h);
        self.highlight = None;
        self
    }

    pub fn marks(mut self, m: &'a Marks) -> Self {
        self.marks = Some(m);
        self
    }

    /// Find matches (byte ranges, sorted) and the one shown.
    pub fn find(mut self, matches: &'a [(usize, usize)], current: Option<usize>) -> Self {
        self.find = matches;
        self.find_current = current;
        self
    }

    pub fn provider(mut self, p: &'a mut dyn CodeProvider, doc: u64) -> Self {
        self.provider = Some(p);
        self.doc = doc;
        self
    }

    /// What a screen reader calls it ("Editor: main.c").
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.label = l.into();
        self
    }

    #[allow(dead_code)] // (a host's own font size)
    pub fn font(mut self, f: FontId) -> Self {
        self.font = f;
        self
    }

    pub fn show(self, ui: &mut egui::Ui) -> CodeOutput {
        let CodeView { id, state: st, highlight, stateful, marks, find, find_current, mut provider, label, doc, font, line_local, fold_lang, minimap, wrap } =
            self;
        let now = ui.input(|i| i.time);
        st.now = now;
        st.set_fold_lang(fold_lang);
        let (row_h, char_w) = ui.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
        let avail = ui.available_size();
        let size = vec2(avail.x.max(60.0), avail.y.max(row_h * 4.0));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let resp = ui.interact(rect, id, Sense::click_and_drag());

        // ---- Folds: no caret stays hidden in one (an edit, a find match,
        // a jump there unfolds it), nor the line the debugger stopped on ----
        if !st.folds.is_empty() {
            let heads: Vec<usize> = st.cursors.sels.iter().map(|s| s.head.line).collect();
            for l in heads {
                st.folds.reveal(l);
            }
        }
        let stopped = marks.and_then(|m| m.stopped);
        if stopped != st.stopped_seen {
            st.stopped_seen = stopped;
            if let Some(l) = stopped {
                st.folds.reveal(l);
            }
        }
        let regions = if fold_lang == FoldLang::None { Arc::new(Vec::new()) } else { st.regions_lazy() };

        // ---- Geometry ----
        let lines = st.buf.line_count();
        let digits = lines.to_string().len().max(3);
        let cols = provider.as_ref().map(|p| p.gutter_columns(doc)).unwrap_or_default();
        let col_ws: Vec<f32> = cols.iter().map(|c| c.chars as f32 * char_w + 8.0).collect();
        let marker_w = 12.0;
        let num_w = digits as f32 * char_w + 6.0;
        let fold_w = if fold_lang == FoldLang::None { 0.0 } else { FOLD_W };
        let gutter_w = col_ws.iter().sum::<f32>() + marker_w + num_w + fold_w;
        // The lightbulb's line (U7.4) and the right of its column.
        let bulb = provider.as_ref().and_then(|p| p.lightbulb(doc)).filter(|l| *l < lines);
        let bulb_x1 = rect.left() + col_ws.iter().sum::<f32>() + 2.0 + marker_w;
        let mini_w = if minimap { MINI_W } else { 0.0 };
        // (Word wrap: no line is wider than the view.)
        let content_w = if wrap { 0.0 } else { (st.buf.widest_line() as f32 + 6.0) * char_w + PAD_X };
        let need_h = content_w > rect.width() - gutter_w - BAR - mini_w;
        let text_rect = Rect::from_min_max(
            pos2(rect.left() + gutter_w, rect.top()),
            pos2(rect.right() - BAR - mini_w, rect.bottom() - if need_h { BAR } else { 0.0 }),
        );
        let gutter_rect = Rect::from_min_max(rect.min, pos2(text_rect.left(), text_rect.bottom()));
        // The rows (U7.4: with word wrap, a long line has several).
        let wrap_cols = ((text_rect.width() - PAD_X - char_w) / char_w).floor().max(8.0) as usize;
        st.wrap_cols = wrap.then_some(wrap_cols);
        let rm = st.row_map(wrap.then_some(wrap_cols));
        let rows = rm.rows(lines).max(1);
        let mini_rect = Rect::from_min_max(pos2(text_rect.right(), rect.top()), pos2(rect.right() - BAR, text_rect.bottom()));
        let fold_x = gutter_rect.right() - fold_w;
        let content_h = rows as f32 * row_h + PAD_Y + row_h * 2.0;
        let max_scroll = vec2((content_w - text_rect.width()).max(0.0), (content_h - text_rect.height()).max(0.0));
        st.page_rows = ((text_rect.height() / row_h) as usize).saturating_sub(1).max(1);
        let vtrack = Rect::from_min_max(pos2(rect.right() - BAR, rect.top()), pos2(rect.right(), text_rect.bottom()));
        let htrack = Rect::from_min_max(pos2(text_rect.left(), text_rect.bottom()), pos2(text_rect.right(), rect.bottom()));
        let vthumb_h = (vtrack.height() * text_rect.height() / content_h.max(1.0)).clamp(20.0, vtrack.height());
        let hthumb_w = (htrack.width() * text_rect.width() / content_w.max(1.0)).clamp(20.0, htrack.width());
        // The minimap: a row of it per row of text while they fit, else a
        // window onto them that follows the scroll.
        let mini_fit = ((mini_rect.height() / MINI_ROW).floor() as usize).max(1);
        let mini_all = rows <= mini_fit;

        // A row of the view -> its line (rows skip folded lines).
        let row_at = |st: &CodeState, y: f32| -> usize {
            (((y - text_rect.top() - PAD_Y + st.scroll.y) / row_h).floor().max(0.0) as usize).min(rows - 1)
        };
        // Pointer -> text position (laying out only the line it is on).
        let pos_at = |ui: &egui::Ui, st: &CodeState, p: Pos2| -> Pos {
            let row = row_at(st, p.y);
            let line = rm.line_of(row).min(lines - 1);
            let x = p.x - text_rect.left() - PAD_X + st.scroll.x;
            let t = shown(st.buf.line(line));
            let brk = rm.breaks(t);
            if !brk.is_empty() {
                let k = row.saturating_sub(rm.row_of(line)).min(brk.len());
                let g = ui.fonts_mut(|f| f.layout_no_wrap(wrap::with_breaks(t, &brk), font.clone(), Color32::WHITE));
                let c2 = g.cursor_from_pos(vec2(x.max(0.0), k as f32 * row_h + row_h / 2.0)).index.0;
                return Pos::new(line, wrap::byte_of_wrapped(t, &brk, c2));
            }
            let g = ui.fonts_mut(|f| f.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE));
            let c = g.cursor_from_pos(vec2(x.max(0.0), row_h / 2.0)).index.0;
            Pos::new(line, t.char_indices().nth(c).map_or(t.len(), |(i, _)| i))
        };
        // The character column under the pointer (past a line's end too).
        let vcol_at = |st: &CodeState, x: f32| -> usize { ((x - text_rect.left() - PAD_X + st.scroll.x) / char_w).round().max(0.0) as usize };
        let mini_scroll = |st: &mut CodeState, y: f32| {
            if mini_all {
                let row = (y - mini_rect.top()) / MINI_ROW;
                st.scroll.y = row * row_h - text_rect.height() / 2.0;
            } else {
                let f = ((y - mini_rect.top()) / mini_rect.height().max(1.0)).clamp(0.0, 1.0);
                st.scroll.y = f * max_scroll.y;
            }
        };

        // ---- Input ----
        let mut gutter_click = None;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let (pressed, down) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
        // The modifiers of the press (Alt+click, Alt+Shift+drag).
        let mods = ui.input(|i| {
            let m = i.events.iter().find_map(|e| match e {
                Event::PointerButton { pressed: true, button: egui::PointerButton::Primary, modifiers, .. } => Some(*modifiers),
                _ => None,
            });
            let h = i.modifiers;
            m.map_or(h, |m| Modifiers { alt: m.alt || h.alt, shift: m.shift || h.shift, ctrl: m.ctrl || h.ctrl, ..h })
        });
        if pressed
            && resp.hovered()
            && let Some(p) = pointer
        {
            if vtrack.contains(p) && max_scroll.y > 0.0 {
                let top = vtrack.top() + (vtrack.height() - vthumb_h) * st.scroll.y / max_scroll.y;
                let grab = if (top..top + vthumb_h).contains(&p.y) { p.y - top } else { vthumb_h / 2.0 };
                st.bar_drag = Some((true, grab));
            } else if need_h && htrack.contains(p) {
                let left = htrack.left() + (htrack.width() - hthumb_w) * st.scroll.x / max_scroll.x.max(1.0);
                let grab = if (left..left + hthumb_w).contains(&p.x) { p.x - left } else { hthumb_w / 2.0 };
                st.bar_drag = Some((false, grab));
            } else if minimap && mini_rect.contains(p) {
                st.mini_drag = true;
                mini_scroll(st, p.y);
            } else if gutter_rect.contains(p) {
                let line = rm.line_of(row_at(st, p.y));
                if fold_w > 0.0 && p.x >= fold_x {
                    if line < lines {
                        st.toggle_fold(line);
                    }
                } else if line < lines && bulb == Some(line) && p.x < bulb_x1 {
                    st.events.push(CodeEvent::ActionsRequested(Pos::new(line, if st.caret().line == line { st.caret().col } else { 0 })));
                } else if line < lines {
                    gutter_click = Some(line);
                }
                resp.request_focus();
            } else if text_rect.contains(p) {
                let at = pos_at(ui, st, p);
                if mods.alt && mods.shift {
                    let c = vcol_at(st, p.x);
                    st.history.seal();
                    st.column_select(at.line, c, at.line, c);
                    st.drag = Some(Drag::Column(at.line, c));
                } else if mods.alt {
                    st.add_cursor(at);
                } else {
                    // A click past the end of a folded line opens it.
                    let t = shown(st.buf.line(at.line));
                    if st.folds.hides(at.line).is_some() && at.col >= t.len() && vcol_at(st, p.x) > t.chars().count() {
                        st.folds.unfold(at.line);
                    }
                    let count = if now - st.clicks.0 < 0.45 && st.clicks.1.line == at.line && st.clicks.2 < 3 { st.clicks.2 + 1 } else { 1 };
                    let count = if count > 1 && (st.buf.word_at(at) != st.buf.word_at(st.clicks.1)) && count == 2 { 1 } else { count };
                    st.clicks = (now, at, count);
                    st.click(at, count, mods.shift && count == 1);
                }
                st.reveal(false);
                resp.request_focus();
            }
        }
        if down && let Some(p) = pointer {
            if let Some((vertical, grab)) = st.bar_drag {
                if vertical {
                    let f = (p.y - grab - vtrack.top()) / (vtrack.height() - vthumb_h).max(1.0);
                    st.scroll.y = f * max_scroll.y;
                } else {
                    let f = (p.x - grab - htrack.left()) / (htrack.width() - hthumb_w).max(1.0);
                    st.scroll.x = f * max_scroll.x;
                }
            } else if st.mini_drag {
                mini_scroll(st, p.y);
            } else if st.drag.is_some() {
                // Past the edges: scroll (faster further out).
                let mut d = Vec2::ZERO;
                if p.y < text_rect.top() {
                    d.y = -(text_rect.top() - p.y).min(120.0) * 0.4 - 2.0;
                } else if p.y > text_rect.bottom() {
                    d.y = (p.y - text_rect.bottom()).min(120.0) * 0.4 + 2.0;
                }
                if p.x < text_rect.left() + PAD_X && st.scroll.x > 0.0 {
                    d.x = -(text_rect.left() + PAD_X - p.x).min(120.0) * 0.4 - 2.0;
                } else if p.x > text_rect.right() {
                    d.x = (p.x - text_rect.right()).min(120.0) * 0.4 + 2.0;
                }
                if d != Vec2::ZERO {
                    st.scroll += d;
                    st.scroll = st.scroll.clamp(Vec2::ZERO, max_scroll);
                    ui.ctx().request_repaint();
                }
                if let Some(Drag::Column(l0, c0)) = st.drag {
                    let line = rm.line_of(row_at(st, p.y)).min(lines - 1);
                    let c = vcol_at(st, p.x);
                    st.column_select(l0, c0, line, c);
                } else {
                    let at = pos_at(ui, st, p);
                    st.drag_to(at);
                }
            }
        }
        if !down {
            st.release();
        }
        // The wheel (Shift: sideways; egui turns it).
        if resp.contains_pointer() {
            let d = ui.input(|i| i.smooth_scroll_delta);
            if d != Vec2::ZERO {
                st.scroll -= d;
                ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            }
        }

        let focused = resp.has_focus();
        let mut escape_taken = false;
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: st.popup.is_some() || st.signature.is_some() || st.cursors.sels.len() > 1,
                    },
                )
            });
            let events = ui.input(|i| i.events.clone());
            for e in &events {
                match e {
                    Event::Text(t) => st.type_text(t, now),
                    Event::Key { key, pressed: true, modifiers, .. } => {
                        if st.popup_key(*key, now) {
                            escape_taken |= *key == Key::Escape;
                        } else if st.key(*key, *modifiers, now) {
                            escape_taken |= *key == Key::Escape;
                        }
                    }
                    Event::Copy => {
                        let t = st.copy_text();
                        if !t.is_empty() {
                            ui.ctx().copy_text(t);
                        }
                    }
                    Event::Cut => {
                        let t = st.cut(now);
                        ui.ctx().copy_text(t);
                    }
                    Event::Paste(s) => st.paste(s, now),
                    Event::Ime(ime) => st.ime(ime, now),
                    _ => {}
                }
            }
            if escape_taken {
                ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            }
        }

        // Hover: once the pointer rests on a place.
        let idle = !down && st.drag.is_none();
        match pointer.filter(|p| idle && resp.hovered() && text_rect.contains(*p)) {
            Some(p) => {
                let at = pos_at(ui, st, p);
                match st.hover {
                    Some((h, since, sent)) if h == at => {
                        if !sent && now - since >= 0.5 {
                            st.events.push(CodeEvent::Hovered(at));
                            st.hover = Some((h, since, true));
                        } else if !sent {
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(520));
                        }
                    }
                    _ => {
                        if st.popup.as_ref().is_some_and(|x| x.kind == PopupKind::Hover && st.buf.word_at(at).0 != x.at) {
                            st.popup = None;
                        }
                        st.hover = Some((at, now, false));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(520));
                    }
                }
            }
            None => st.hover = None,
        }
        let caret = st.caret();
        if caret != st.last_caret {
            st.last_caret = caret;
            st.events.push(CodeEvent::CursorMoved(caret));
        }
        // Signature help follows the caret's call: asked again after an
        // edit (Backspace, Delete, paste), closed on another line.
        if let Some(sig) = &st.signature {
            if sig.at.line != caret.line || st.cursors.sels.len() > 1 {
                st.signature = None;
            } else if st.events.iter().any(|e| matches!(e, CodeEvent::Changed(_))) && !st.events.iter().any(|e| matches!(e, CodeEvent::SignatureRequested(_))) {
                st.events.push(CodeEvent::SignatureRequested(caret));
            }
        }
        let events = st.take_events();
        if let Some(p) = provider.as_deref_mut() {
            for e in &events {
                if let Some(pop) = p.event(doc, &st.buf, e) {
                    let completion_up = st.popup.as_ref().is_some_and(|x| x.kind == PopupKind::Completion);
                    if pop.kind == PopupKind::Signature {
                        st.signature = Some(pop);
                    } else if !(completion_up && pop.kind == PopupKind::Hover) {
                        st.popup = Some(pop);
                    }
                } else if matches!(e, CodeEvent::CompletionRequested(_)) {
                    st.popup = None;
                }
            }
        }
        // A key this frame may have moved a caret into a fold (an edit
        // there, Ctrl+D onto a match in it): open it.
        if !st.folds.is_empty() {
            let heads: Vec<usize> = st.cursors.sels.iter().map(|s| s.head.line).collect();
            for l in heads {
                st.folds.reveal(l);
            }
        }
        let rm = st.row_map(wrap.then_some(wrap_cols));
        let rows = rm.rows(lines).max(1);
        let content_h = rows as f32 * row_h + PAD_Y + row_h * 2.0;
        let max_scroll = vec2(max_scroll.x, (content_h - text_rect.height()).max(0.0));

        // ---- Scroll: the caret into view, then within the content ----
        if let Some(center) = st.reveal.take() {
            let c = st.caret();
            let ck = rm.breaks(shown(st.buf.line(c.line))).partition_point(|b| *b <= c.col);
            let y = (rm.row_of(c.line) + ck) as f32 * row_h + PAD_Y;
            let h = text_rect.height();
            if center {
                st.scroll.y = y - h / 2.0;
            } else if y < st.scroll.y + row_h {
                st.scroll.y = y - row_h;
            } else if y + row_h * 2.0 > st.scroll.y + h {
                st.scroll.y = y + row_h * 2.0 - h;
            }
            let t = shown(st.buf.line(c.line));
            let g = ui.fonts_mut(|f| f.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE));
            let x = col_x(&g, t, c.col) + PAD_X;
            let w = text_rect.width();
            if x < st.scroll.x + char_w * 2.0 {
                st.scroll.x = (x - w / 3.0).max(0.0);
                if x < w - char_w * 4.0 {
                    st.scroll.x = 0.0;
                }
            } else if x > st.scroll.x + w - char_w * 3.0 {
                st.scroll.x = x - w + w / 3.0;
            }
        }
        st.scroll = st.scroll.clamp(Vec2::ZERO, max_scroll);
        st.scroll = vec2(st.scroll.x.round(), st.scroll.y.round());

        // ---- Lay out the lines on screen (rows: folded lines skipped) ----
        let first_row = ((st.scroll.y - PAD_Y) / row_h).floor().max(0.0) as usize;
        let last_row = ((((st.scroll.y + text_rect.height()) / row_h).ceil() as usize) + 1).min(rows);
        let mut vis: Vec<usize> = Vec::with_capacity(last_row.saturating_sub(first_row));
        {
            let mut l = rm.line_of(first_row);
            while l < lines && rm.row_of(l) < last_row {
                vis.push(l);
                l = next_shown(&st.folds, l);
            }
        }
        st.stats.highlighted = false;
        let spans = highlight.filter(|_| !line_local).map(|(k, h)| st.spans(k, h, &font));
        let mut brks: Vec<Vec<usize>> = Vec::with_capacity(vis.len());
        let galleys: Vec<Arc<Galley>> = vis
            .iter()
            .map(|&l| {
                let own = match (highlight, stateful) {
                    (Some((k, h)), _) if line_local => Some(st.line_spans(k, h, l, &font)),
                    (_, Some((k, h))) => Some(st.inc_spans(k, h, l, &font)),
                    _ => None,
                };
                let sp = match (&own, &spans) {
                    (Some(o), _) => o.as_slice(),
                    (None, Some(s)) => s.get(l).map_or(&[][..], Vec::as_slice),
                    _ => &[][..],
                };
                let t = shown(st.buf.line(l));
                let brk = rm.breaks(t);
                let job = if brk.is_empty() { line_job(t, sp, &font) } else { wrap::wrapped_job(t, sp, &brk, &font) };
                brks.push(brk);
                ui.fonts_mut(|f| f.layout_job(job))
            })
            .collect();
        st.stats.laid_out = galleys.len();
        // The minimap's blocks: the token colours of its rows.
        let mini_off = if mini_all { 0 } else { ((st.scroll.y / max_scroll.y.max(1.0)) * (rows - mini_fit) as f32).round() as usize };
        let mut mini_mesh = egui::Mesh::default();
        if minimap {
            let mut l = rm.line_of(mini_off);
            let end = (mini_off + mini_fit).min(rows);
            while l < lines && rm.row_of(l) < end {
                let own = match (highlight, stateful) {
                    (Some((k, h)), _) if line_local => Some(st.line_spans(k, h, l, &font)),
                    (_, Some((k, h))) => Some(st.inc_spans(k, h, l, &font)),
                    _ => None,
                };
                let sp = match (&own, &spans) {
                    (Some(o), _) => o.as_slice(),
                    (None, Some(s)) => s.get(l).map_or(&[][..], Vec::as_slice),
                    _ => &[][..],
                };
                // A row of the minimap per row of the text (U7.4: a wrapped
                // line's rows too).
                let t = shown(st.buf.line(l));
                let brk = rm.breaks(t);
                let r0 = rm.row_of(l);
                let mut a = 0;
                for (k, b) in brk.iter().copied().chain([t.len()]).enumerate() {
                    let r = r0 + k;
                    if (mini_off..end).contains(&r) {
                        let y = mini_rect.top() + 2.0 + (r - mini_off) as f32 * MINI_ROW;
                        let at = pos2(mini_rect.left() + 4.0, y);
                        if brk.is_empty() {
                            mini_line(&mut mini_mesh, t, sp, at, mini_rect.right() - 5.0);
                        } else {
                            let (a32, b32) = (a as u32, b as u32);
                            let sub: Vec<_> = sp.iter().filter(|s| s.1 > a32 && s.0 < b32).map(|s| (s.0.max(a32) - a32, s.1.min(b32) - a32, s.2)).collect();
                            mini_line(&mut mini_mesh, &t[a..b], &sub, at, mini_rect.right() - 5.0);
                        }
                    }
                    a = b;
                }
                l = next_shown(&st.folds, l);
            }
        }
        let folds = st.folds.clone();
        let first = vis.first().copied().unwrap_or(0);
        let last = vis.last().map_or(0, |l| l + 1);
        let ix = |l: usize| vis.binary_search(&l).ok();
        // The vis indices of lines a..=b.
        let span_ix = |a: usize, b: usize| vis.partition_point(|&x| x < a)..vis.partition_point(|&x| x <= b);
        let line_y = |l: usize| text_rect.top() + PAD_Y + rm.row_of(l) as f32 * row_h - st.scroll.y;
        let x0 = text_rect.left() + PAD_X - st.scroll.x;
        let gx = |l: usize, col: usize| -> f32 {
            let t = shown(st.buf.line(l));
            match ix(l) {
                Some(i) => x0 + col_x(&galleys[i], t, col),
                None => x0 + st.buf.char_col(Pos::new(l, col)) as f32 * char_w,
            }
        };
        let line_w = |l: usize| ix(l).map_or(0.0, |i| galleys[i].rect.width());
        // ---- U7.4: word wrap: a position's x and row in its line; a
        // line's rows; the rects of a span of a line ----
        // (A wrapped line's rows are where its galley has them.)
        let row_dy = |l: usize, k: usize| -> f32 {
            match ix(l) {
                Some(i) if k > 0 && !brks[i].is_empty() => {
                    let t = shown(st.buf.line(l));
                    galleys[i].pos_from_cursor(CCursor::new(wrap::row_end_index(t, &brks[i], k))).min.y
                }
                _ => 0.0,
            }
        };
        let gxy = |l: usize, col: usize| -> (f32, usize) {
            match ix(l) {
                Some(i) if !brks[i].is_empty() => {
                    let t = shown(st.buf.line(l));
                    let (c2, k) = wrap::wrapped_index(t, &brks[i], col);
                    (x0 + galleys[i].pos_from_cursor(CCursor::new(c2)).min.x, k)
                }
                _ => (gx(l, col), 0),
            }
        };
        let at_xy = |l: usize, col: usize| -> Pos2 {
            let (x, k) = gxy(l, col);
            pos2(x, line_y(l) + row_dy(l, k))
        };
        let nrows = |l: usize| ix(l).map_or(1, |i| brks[i].len() + 1);
        let row_end = |l: usize, k: usize| -> f32 {
            match ix(l) {
                Some(i) if !brks[i].is_empty() => {
                    let t = shown(st.buf.line(l));
                    x0 + galleys[i].pos_from_cursor(CCursor::new(wrap::row_end_index(t, &brks[i], k))).min.x
                }
                _ => x0 + line_w(l),
            }
        };
        // Line `l` from column `a` (none: its start) to `b` (none: its end,
        // and `tail` more).
        let span_rects = |l: usize, a: Option<usize>, b: Option<usize>, tail: f32| -> Vec<Rect> {
            let last = nrows(l) - 1;
            let (xa, ka) = a.map_or((x0, 0), |c| gxy(l, c));
            let (xb, kb) = b.map_or((row_end(l, last) + tail, last), |c| gxy(l, c));
            (ka..=kb.max(ka))
                .map(|k| {
                    let left = if k == ka { xa } else { x0 };
                    let right = if k == kb { xb } else { row_end(l, k) + tail.min(char_w * 0.5) };
                    let y = line_y(l) + row_dy(l, k);
                    Rect::from_min_max(pos2(left, y), pos2(right, y + row_h))
                })
                .collect()
        };

        // ---- Paint ----
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::BG_CODE);
        let tp = ui.painter_at(text_rect);
        let sel_any = st.cursors.sels.iter().any(|s| !s.is_empty());
        if focused || !sel_any {
            for s in &st.cursors.sels {
                let l = s.head.line;
                if ix(l).is_some() && s.is_empty() {
                    tp.rect_filled(Rect::from_min_size(pos2(text_rect.left(), line_y(l)), vec2(text_rect.width(), row_h * nrows(l) as f32)), 0.0, theme::CODE_LINE);
                }
            }
        }
        if let Some(l) = stopped.filter(|l| ix(*l).is_some()) {
            tp.rect_filled(Rect::from_min_size(pos2(text_rect.left(), line_y(l)), vec2(text_rect.width(), row_h * nrows(l) as f32)), 0.0, theme::CODE_STOPPED);
        }
        // Find matches.
        if !find.is_empty() && last > first {
            let a = st.buf.offset(Pos::new(first, 0));
            let b = st.buf.offset(Pos::new(last - 1, usize::MAX));
            let k0 = find.partition_point(|m| m.1 <= a);
            for (k, m) in find.iter().enumerate().skip(k0) {
                if m.0 > b {
                    break;
                }
                let (pa, pb) = (st.buf.pos_at(m.0), st.buf.pos_at(m.1));
                for i in span_ix(pa.line, pb.line) {
                    let l = vis[i];
                    for r in span_rects(l, (l == pa.line).then_some(pa.col), (l == pb.line).then_some(pb.col), char_w * 0.5) {
                    if Some(k) == find_current {
                        tp.rect_filled(r, 2.0, theme::CODE_FIND);
                        tp.rect_stroke(r, 2.0, Stroke::new(1.5, theme::CODE_FIND_CURRENT), egui::StrokeKind::Inside);
                    } else {
                        tp.rect_filled(r, 2.0, theme::CODE_FIND);
                    }
                    }
                }
            }
        }
        // Decorations: asked for each run of lines on screen (a fold
        // between two runs is not asked for).
        let mut decos = Vec::new();
        if let Some(p) = provider.as_deref_mut()
            && last > first
        {
            let mut i = 0;
            while i < vis.len() {
                let mut j = i;
                while j + 1 < vis.len() && vis[j + 1] == vis[j] + 1 {
                    j += 1;
                }
                p.decorations(doc, &st.buf, vis[i]..vis[j] + 1, &mut decos);
                i = j + 1;
            }
            // (One spanning a fold comes from both runs.)
            let mut seen: Vec<Decoration> = Vec::new();
            decos.retain(|d| {
                let new = !seen.contains(d);
                if new {
                    seen.push(d.clone());
                }
                new
            });
        }
        let deco_rects = |d: &Decoration| -> Vec<Rect> {
            let mut v = Vec::new();
            for i in span_ix(d.start.line, d.end.line) {
                let l = vis[i];
                for mut r in span_rects(l, (l == d.start.line).then_some(d.start.col), (l == d.end.line).then_some(d.end.col), 0.0) {
                    r.max.x = r.max.x.max(r.min.x + 2.0);
                    v.push(r);
                }
            }
            v
        };
        for d in decos.iter().filter(|d| d.style == DecoStyle::Background) {
            for r in deco_rects(d) {
                tp.rect_filled(r, 2.0, d.color.gamma_multiply(0.3));
            }
        }
        // Selections (every cursor's).
        for s in st.cursors.sels.iter().filter(|s| !s.is_empty()) {
            let (a, b) = (s.start(), s.end());
            for i in span_ix(a.line, b.line) {
                let l = vis[i];
                for r in span_rects(l, (l == a.line).then_some(a.col), (l == b.line).then_some(b.col), char_w * 0.6) {
                    tp.rect_filled(r, 0.0, theme::CODE_SELECTION);
                }
            }
        }
        // The text, and "… 12 lines" after a folded line.
        let small = FontId::monospace(font.size.min(12.0).max(theme::MIN_TEXT));
        for (i, g) in galleys.iter().enumerate() {
            let l = vis[i];
            tp.galley(pos2(x0, line_y(l)), g.clone(), theme::SYN_TEXT);
            if let Some(n) = folds.hides(l) {
                let err = marks.is_some_and(|m| m.errors.keys().any(|e| l < *e && *e <= l + n));
                let text = format!("… {n} line{}", if n == 1 { "" } else { "s" });
                let tg = ui.fonts_mut(|f| f.layout_no_wrap(text, small.clone(), if err { theme::ERROR } else { theme::CODE_GUTTER }));
                let last = brks[i].len();
                let r = Rect::from_min_size(pos2(row_end(l, last) + char_w, line_y(l) + row_dy(l, last) + 1.0), vec2(tg.size().x + 10.0, row_h - 2.0));
                tp.rect_filled(r, 3.0, theme::CODE_FOLD);
                tp.rect_stroke(r, 3.0, Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
                tp.galley(pos2(r.left() + 5.0, r.center().y - tg.size().y / 2.0), tg, theme::CODE_GUTTER);
            }
        }
        for d in decos.iter().filter(|d| d.style != DecoStyle::Background) {
            for r in deco_rects(d) {
                let y = r.bottom() - 1.5;
                if d.style == DecoStyle::Underline {
                    tp.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, d.color));
                } else {
                    let mut pts = Vec::new();
                    let mut x = r.left();
                    let mut up = true;
                    while x < r.right() {
                        pts.push(pos2(x, if up { y - 1.5 } else { y + 0.5 }));
                        x += 2.0;
                        up = !up;
                    }
                    pts.push(pos2(r.right(), if up { y - 1.5 } else { y + 0.5 }));
                    tp.add(egui::Shape::line(pts, Stroke::new(1.0, d.color)));
                }
            }
        }
        // Carets (every cursor's), and the text being composed (IME).
        let mut cursor_rect = Rect::NOTHING;
        if focused {
            for (k, s) in st.cursors.sels.iter().enumerate() {
                let l = s.head.line;
                if ix(l).is_none() {
                    continue;
                }
                let hp = at_xy(l, s.head.col);
                let x = hp.x;
                let r = Rect::from_min_size(pos2(x - 0.5, hp.y), vec2(if k == st.cursors.primary { 2.0 } else { 1.5 }, row_h));
                if k == st.cursors.primary {
                    cursor_rect = r;
                }
                if let Some(pre) = st.preedit.as_ref().filter(|_| k == st.cursors.primary) {
                    let g = ui.fonts_mut(|f| f.layout_no_wrap(pre.clone(), font.clone(), theme::TEXT_STRONG));
                    let pr = Rect::from_min_size(pos2(x, hp.y), vec2(g.size().x, row_h));
                    tp.rect_filled(pr, 0.0, theme::BG_WINDOW);
                    tp.galley(pr.min, g, theme::TEXT_STRONG);
                    tp.line_segment([pr.left_bottom() - vec2(0.0, 1.0), pr.right_bottom() - vec2(0.0, 1.0)], Stroke::new(1.0, theme::ACCENT_TEXT));
                    continue;
                }
                tp.rect_filled(r, 0.0, theme::CODE_CARET);
            }
        }

        // The gutter.
        let gp = ui.painter_at(gutter_rect);
        gp.rect_filled(gutter_rect, 0.0, theme::BG_CODE);
        gp.line_segment([gutter_rect.right_top(), gutter_rect.right_bottom()], Stroke::new(1.0, theme::LINE));
        let mut col_x0 = gutter_rect.left() + 2.0;
        let mut col_spans = Vec::new();
        for w in &col_ws {
            col_spans.push((col_x0, col_x0 + w - 6.0));
            col_x0 += w;
        }
        let marker_x = col_x0;
        let mut continue_marker;
        let mut cell_tips = Vec::new();
        let hover_fold = pointer.filter(|p| fold_w > 0.0 && rect.contains(*p) && p.x < text_rect.left()).is_some();
        for &l in &vis {
            let y = line_y(l);
            if bulb == Some(l) {
                // The lightbulb (U7.4): quick fixes here (a click, Ctrl+.).
                let c = pos2(marker_x + 6.0, y + row_h / 2.0 - 1.5);
                gp.circle_filled(c, 4.0, theme::WARN);
                gp.rect_filled(Rect::from_center_size(pos2(c.x, c.y + 5.0), vec2(4.0, 2.5)), 0.5, theme::WARN);
                continue_marker = true;
            } else {
                continue_marker = false;
            }
            let is_stopped = stopped == Some(l);
            if is_stopped {
                gp.rect_filled(Rect::from_min_size(pos2(gutter_rect.left(), y), vec2(gutter_rect.width(), row_h)), 0.0, theme::CODE_STOPPED);
            }
            if let Some(p) = provider.as_deref_mut() {
                for (c, &(xa, xb)) in col_spans.iter().enumerate() {
                    if let Some(cell) = p.gutter_cell(doc, &st.buf, c, l) {
                        gp.text(pos2(xb, y + (row_h - small.size) / 2.0), egui::Align2::RIGHT_TOP, &cell.text, small.clone(), cell.color.unwrap_or(theme::CODE_GUTTER));
                        if let Some(t) = cell.tooltip {
                            cell_tips.push((Rect::from_min_max(pos2(xa, y), pos2(xb, y + row_h)), t));
                        }
                    }
                }
            }
            let folded_n = folds.hides(l);
            let err = marks.is_some_and(|m| m.errors.contains_key(&l) || folded_n.is_some_and(|n| m.errors.keys().any(|e| l < *e && *e <= l + n)));
            if let Some(&(on, cond)) = marks.and_then(|m| m.breakpoints.get(&l)) {
                let c = pos2(marker_x + 6.0, y + row_h / 2.0);
                let color = if cond { theme::BREAKPOINT_COND } else { theme::BREAKPOINT };
                if on {
                    gp.circle_filled(c, 4.5, color);
                } else {
                    gp.circle_stroke(c, 4.5, Stroke::new(1.0, color));
                }
            } else if err && !continue_marker {
                gp.text(pos2(marker_x + 6.0, y + row_h / 2.0), egui::Align2::CENTER_CENTER, "✖", FontId::proportional(theme::MIN_TEXT), theme::ERROR);
            }
            let is_caret = st.cursors.sels.iter().any(|s| s.head.line == l);
            let color = if is_stopped {
                theme::CODE_STOPPED_TEXT
            } else if err {
                theme::ERROR
            } else if is_caret {
                theme::TEXT_BODY
            } else {
                theme::CODE_GUTTER
            };
            gp.text(pos2(fold_x - 4.0, y), egui::Align2::RIGHT_TOP, format!("{}", l + 1), font.clone(), color);
            // The fold marker: ▸ folded (always shown), ▾ a region's start
            // (brighter while the pointer is over the gutter).
            if fold_w > 0.0 {
                let c = pos2(fold_x + fold_w / 2.0 - 1.0, y + row_h / 2.0);
                if folded_n.is_some() {
                    let pts = vec![c + vec2(-2.5, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.5, 4.0)];
                    gp.add(egui::Shape::convex_polygon(pts, theme::ACCENT_TEXT, Stroke::NONE));
                } else if regions.binary_search_by_key(&l, |r| r.start).is_ok() {
                    let pts = vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)];
                    let color = if hover_fold { theme::TEXT_BODY } else { theme::CODE_GUTTER.gamma_multiply(0.7) };
                    gp.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
                }
            }
        }

        // The minimap: the token colours, the box of the lines on screen,
        // and marks at its right edge for errors, find matches and carets
        // (over the whole text).
        if minimap && mini_rect.width() > 8.0 {
            let mp = ui.painter_at(mini_rect);
            mp.rect_filled(mini_rect, 0.0, theme::CODE_MINIMAP);
            let top = mini_rect.top() + 2.0 + (st.scroll.y / row_h - mini_off as f32) * MINI_ROW;
            let view = Rect::from_min_size(pos2(mini_rect.left(), top), vec2(mini_rect.width(), (text_rect.height() / row_h) * MINI_ROW));
            mp.rect_filled(view, 0.0, theme::CODE_MINIMAP_VIEW);
            mp.rect_stroke(view, 0.0, Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
            mp.add(egui::Shape::mesh(mini_mesh));
            let mark_y = |row: usize| -> f32 {
                if mini_all {
                    mini_rect.top() + 2.0 + row as f32 * MINI_ROW
                } else {
                    mini_rect.top() + row as f32 / rows as f32 * mini_rect.height()
                }
            };
            let mut seen = std::collections::HashSet::new();
            let mut mark = |row: usize, color: Color32, kind: u8| {
                let y = mark_y(row).round();
                if seen.insert((y as i32, kind)) {
                    let x = mini_rect.right() - 4.0 + if kind == 2 { -4.0 } else { 0.0 };
                    mp.rect_filled(Rect::from_min_size(pos2(x, y), vec2(3.0, 2.0)), 0.0, color);
                }
            };
            if !find.is_empty() {
                for m in find.iter() {
                    mark(rm.row_of(st.buf.pos_at(m.0).line), theme::CODE_FIND_CURRENT, 1);
                }
            }
            if let Some(m) = marks {
                for l in m.errors.keys() {
                    mark(rm.row_of(*l), theme::ERROR, 0);
                }
                for l in m.breakpoints.keys() {
                    mark(rm.row_of(*l), theme::BREAKPOINT, 0);
                }
            }
            for s in &st.cursors.sels {
                mark(rm.row_of(s.head.line), theme::CODE_CARET, 2);
            }
            mp.line_segment([mini_rect.left_top(), mini_rect.left_bottom()], Stroke::new(1.0, theme::LINE));
        }

        // Scroll bars.
        if max_scroll.y > 0.0 {
            painter.rect_filled(vtrack, 0.0, theme::BG_STRIP);
            let top = vtrack.top() + (vtrack.height() - vthumb_h) * st.scroll.y / max_scroll.y;
            painter.rect_filled(Rect::from_min_size(pos2(vtrack.left() + 2.0, top), vec2(BAR - 4.0, vthumb_h)), 3.0, theme::BG_CONTROL_HOVER);
        }
        if need_h && max_scroll.x > 0.0 {
            painter.rect_filled(htrack, 0.0, theme::BG_STRIP);
            let left = htrack.left() + (htrack.width() - hthumb_w) * st.scroll.x / max_scroll.x;
            painter.rect_filled(Rect::from_min_size(pos2(left, htrack.top() + 2.0), vec2(hthumb_w, BAR - 4.0)), 3.0, theme::BG_CONTROL_HOVER);
        }

        // Tooltips: decorations, gutter cells, errors and breakpoints, the
        // fold markers.
        let mut resp = resp;
        if let Some(p) = pointer.filter(|_| resp.hovered() && idle) {
            let mut tip: Option<String> = None;
            let hover_up = st.popup.as_ref().is_some_and(|x| x.kind == PopupKind::Hover);
            if text_rect.contains(p) && !hover_up {
                tip = decos.iter().find(|d| d.tooltip.is_some() && deco_rects(d).iter().any(|r| r.contains(p))).and_then(|d| d.tooltip.clone());
            } else if gutter_rect.contains(p) {
                let l = rm.line_of(row_at(st, p.y));
                if bulb == Some(l) && p.x < bulb_x1 && !(fold_w > 0.0 && p.x >= fold_x) {
                    tip = Some("Quick fixes (Ctrl+.)".into());
                } else if fold_w > 0.0 && p.x >= fold_x {
                    if folds.hides(l).is_some() {
                        tip = Some("Click: unfold (Ctrl+Shift+])".into());
                    } else if regions.binary_search_by_key(&l, |r| r.start).is_ok() {
                        tip = Some("Click: fold (Ctrl+Shift+[; fold all: Ctrl+Shift+-)".into());
                    }
                } else {
                    tip = cell_tips.iter().find(|(r, _)| r.contains(p)).map(|(_, t)| t.clone());
                    if tip.is_none() {
                        let errs = marks.and_then(|m| m.errors.get(&l)).map(|e| e.iter().map(|m| format!("✖ {m}")).collect::<Vec<_>>().join("\n"));
                        tip = match (errs, marks.and_then(|m| m.click_hint.clone())) {
                            (Some(e), Some(h)) => Some(format!("{e}\n{h}")),
                            (e, h) => e.or(h),
                        };
                    }
                }
            }
            if let Some(t) = tip {
                resp = resp.on_hover_text_at_pointer(t);
            }
        }

        // The popup.
        let mut accept = None;
        if let Some(pop) = st.popup.clone() {
            let l = pop.at.line;
            if ix(l).is_some() {
                // Below the place, kept inside the view (a narrow dock too);
                // above it when there is more room there (the last lines of
                // a short dock). The height is last frame's.
                let width = 380.0f32.min(rect.width() - 16.0).max(120.0);
                let pp = at_xy(l, pop.at.col);
                let x = pp.x.max(text_rect.left()).min(rect.right() - width - 12.0).max(rect.left());
                let area_id = id.with("code-popup");
                let h = ui.ctx().memory(|m| m.area_rect(area_id)).map_or(120.0, |r| r.height());
                let below = pp.y + row_h + 2.0;
                let above = pp.y - 2.0;
                let up = below + h > rect.bottom() && above - rect.top() > rect.bottom() - below;
                let (anchor, pivot) = if up { (pos2(x, above), egui::Align2::LEFT_BOTTOM) } else { (pos2(x, below), egui::Align2::LEFT_TOP) };
                egui::Area::new(area_id).order(egui::Order::Foreground).pivot(pivot).fixed_pos(anchor).show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(width);
                        match pop.kind {
                            PopupKind::Hover => {
                                // The decorations there first (a diagnostic), then the text.
                                let here: Vec<&Decoration> = decos
                                    .iter()
                                    .filter(|d| d.tooltip.is_some() && d.start <= pop.at && pop.at < d.end.max(d.start))
                                    .collect();
                                for d in &here {
                                    ui.add(egui::Label::new(RichText::new(d.tooltip.as_deref().unwrap_or("")).color(d.color)).wrap());
                                }
                                // (An empty text: the diagnostics only, U7.3b.)
                                if !here.is_empty() && !pop.text.is_empty() {
                                    ui.separator();
                                }
                                if !pop.text.is_empty() {
                                    ui.add(egui::Label::new(RichText::new(&pop.text).color(theme::TEXT_BODY)).wrap());
                                }
                            }
                            PopupKind::Completion => {
                                for (i, it) in pop.items.iter().enumerate().take(12) {
                                    let text = RichText::new(format!("{:<8} {}", it.label, it.detail)).monospace();
                                    if ui.selectable_label(i == pop.selected, text).clicked() {
                                        accept = Some(i);
                                    }
                                }
                                ui.label(RichText::new("Enter or Tab inserts · Esc closes").small().color(theme::TEXT_WEAK));
                            }
                            PopupKind::Signature => {}
                        }
                    });
                });
            }
        }
        // Signature help (U7.4): above the caret's line, the parameter
        // being written stronger, the contract's lines below it.
        if let Some(sig) = st.signature.clone() {
            let l = st.caret().line;
            if ix(l).is_some() {
                let width = 460.0f32.min(rect.width() - 16.0).max(120.0);
                let sp = at_xy(l, sig.at.col.min(st.buf.line(l).len()));
                let x = sp.x.max(text_rect.left()).min(rect.right() - width - 12.0).max(rect.left());
                let area_id = id.with("code-signature");
                let h = ui.ctx().memory(|m| m.area_rect(area_id)).map_or(60.0, |r| r.height());
                let above = sp.y - 2.0;
                // Below the line when there is no room above (the first lines).
                let (anchor, pivot) = if above - h < rect.top() && st.popup.is_none() {
                    (pos2(x, sp.y + row_h + 2.0), egui::Align2::LEFT_TOP)
                } else {
                    (pos2(x, above), egui::Align2::LEFT_BOTTOM)
                };
                egui::Area::new(area_id).order(egui::Order::Foreground).pivot(pivot).fixed_pos(anchor).interactable(false).show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(width);
                        let (first, rest) = sig.text.split_once('\n').unwrap_or((&sig.text, ""));
                        let mono = FontId::monospace(font.size.min(13.0));
                        let mut job = LayoutJob::default();
                        let f = |c: Color32| TextFormat { font_id: mono.clone(), color: c, ..Default::default() };
                        match sig.emphasis.filter(|(a, b)| a < b && *b <= first.len() && first.is_char_boundary(*a) && first.is_char_boundary(*b)) {
                            Some((a, b)) => {
                                job.append(&first[..a], 0.0, f(theme::TEXT_BODY));
                                job.append(&first[a..b], 0.0, TextFormat { underline: Stroke::new(1.0, theme::SYN_LABEL), ..f(theme::SYN_LABEL) });
                                job.append(&first[b..], 0.0, f(theme::TEXT_BODY));
                            }
                            None => job.append(first, 0.0, f(theme::TEXT_BODY)),
                        }
                        job.wrap.max_width = width;
                        ui.add(egui::Label::new(job).wrap());
                        for line in rest.lines() {
                            ui.add(egui::Label::new(RichText::new(line).small().color(theme::TEXT_WEAK)).wrap());
                        }
                    });
                });
            }
        }

        if let Some(i) = accept {
            st.accept(i, now);
            resp.request_focus();
        }
        // The right-click menu.
        let has_regions = !regions.is_empty();
        if resp.secondary_clicked()
            && let Some(p) = resp.interact_pointer_pos()
            && text_rect.contains(p)
        {
            st.menu_at = Some(pos_at(ui, st, p));
        }
        resp.context_menu(|ui| {
            let sel = st.cursors.sels.iter().any(|s| !s.is_empty());
            if ui.add_enabled(sel, egui::Button::new("Cut")).clicked() {
                let t = st.cut(now);
                ui.ctx().copy_text(t);
                ui.close();
            }
            if ui.add_enabled(sel, egui::Button::new("Copy")).clicked() {
                ui.ctx().copy_text(st.copy_text());
                ui.close();
            }
            if ui.button("Select all").clicked() {
                st.select_all();
                ui.close();
            }
            ui.separator();
            if ui.add_enabled(st.history.can_undo(), egui::Button::new("↩ Undo")).clicked() {
                st.undo();
                ui.close();
            }
            if ui.add_enabled(st.history.can_redo(), egui::Button::new("↪ Redo")).clicked() {
                st.redo();
                ui.close();
            }
            ui.separator();
            if ui.button("Select every match (Ctrl+Shift+L)").clicked() {
                st.select_all_matches();
                ui.close();
            }
            if has_regions {
                if ui.button("Fold all (Ctrl+Shift+-)").clicked() {
                    st.fold_all();
                    ui.close();
                }
                if ui.add_enabled(!st.folds.is_empty(), egui::Button::new("Unfold all (Ctrl+Shift+=)")).clicked() {
                    st.unfold_all();
                    ui.close();
                }
            }
            if !st.menu_extra.is_empty() {
                ui.separator();
                for item in st.menu_extra.clone() {
                    if ui.button(&item).clicked() {
                        st.menu_chosen = Some((item, st.menu_at.unwrap_or(st.cursors.primary().head)));
                        ui.close();
                    }
                }
            }
        });

        // IME: where the caret is, so the system puts its window there.
        if focused && cursor_rect.is_positive() {
            ui.ctx().output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: Default::default(),
                    rect: text_rect,
                    cursor_rect,
                    should_interrupt_composition: false,
                })
            });
        }

        // Screen readers: a multi-line text field, its value the caret's
        // line, the description where the caret is and what is selected.
        let c = st.caret();
        let line_text = shown(st.buf.line(c.line)).to_string();
        let selected = st.cursors.sels.iter().filter(|s| !s.is_empty()).map(|s| st.buf.slice(s.start(), s.end())).collect::<Vec<_>>().join("\n");
        let desc = access_description(&st.buf, &st.cursors, &selected);
        resp.widget_info(|| egui::WidgetInfo::text_edit(true, "", &line_text, &label));
        ui.ctx().accesskit_node_builder(id, |n| {
            n.set_role(egui::accesskit::Role::MultilineTextInput);
            n.set_label(label.clone());
            n.set_value(line_text.clone());
            n.set_description(desc.clone());
        });

        CodeOutput { response: resp, gutter_click, events }
    }
}

/// The next line shown after `l` (over a fold).
fn next_shown(f: &Folds, l: usize) -> usize {
    if f.is_empty() { l + 1 } else { f.line_of(f.row_of(l) + 1) }
}

/// One line of the minimap: a block per run of characters of one colour.
fn mini_line(mesh: &mut egui::Mesh, t: &str, spans: &[(u32, u32, Color32)], at: Pos2, right: f32) {
    let mut si = 0;
    let mut run: Option<(usize, Color32)> = None;
    let mut ci = 0usize;
    let flush = |mesh: &mut egui::Mesh, run: &mut Option<(usize, Color32)>, ci: usize| {
        if let Some((a, c)) = run.take() {
            let x = at.x + a as f32 * MINI_CHAR;
            let w = ((ci - a) as f32 * MINI_CHAR).min(right - x);
            if w > 0.0 {
                mesh.add_colored_rect(Rect::from_min_size(pos2(x, at.y), vec2(w, MINI_ROW - 1.0)), c.gamma_multiply(0.75));
            }
        }
    };
    for (bi, ch) in t.char_indices() {
        if at.x + ci as f32 * MINI_CHAR > right {
            break;
        }
        while si < spans.len() && spans[si].1 as usize <= bi {
            si += 1;
        }
        let c = if si < spans.len() && spans[si].0 as usize <= bi { spans[si].2 } else { theme::SYN_TEXT };
        if ch.is_whitespace() {
            flush(mesh, &mut run, ci);
        } else if run.is_none_or(|r| r.1 != c) {
            flush(mesh, &mut run, ci);
            run = Some((ci, c));
        }
        ci += if ch == '\t' { 4 } else { 1 };
    }
    flush(mesh, &mut run, ci);
}

/// Up / Down by rows shown (over folds).
fn vertical_folded(b: &Buffer, f: &Folds, s: &Sel, n: isize) -> Sel {
    let goal = s.goal.unwrap_or_else(|| b.char_col(s.head));
    let last = f.rows(b.line_count()) as isize - 1;
    let target = f.row_of(s.head.line) as isize + n;
    let head = if target < 0 {
        Pos::new(0, 0)
    } else if target > last {
        b.end()
    } else {
        let line = f.line_of(target as usize);
        Pos::new(line, b.col_of_char(line, goal))
    };
    Sel { anchor: s.anchor, head, goal: Some(goal) }
}

/// "Line 12 of 340, column 5; 2 lines selected: …" for screen readers.
pub fn access_description(buf: &Buffer, c: &Cursors, selected: &str) -> String {
    let p = c.primary().head;
    let mut s = format!("Line {} of {}, column {}", p.line + 1, buf.line_count(), buf.char_col(p) + 1);
    if c.sels.len() > 1 {
        s.push_str(&format!("; {} cursors", c.sels.len()));
    }
    if !selected.is_empty() {
        let n = selected.lines().count().max(1);
        let short: String = selected.chars().take(200).collect();
        s.push_str(&format!(
            "; {} selected: {short}{}",
            if n == 1 { format!("{} characters", selected.chars().count()) } else { format!("{n} lines") },
            if selected.chars().count() > 200 { "…" } else { "" }
        ));
    }
    s
}

/// A line as drawn (without a `\r` at its end).
fn shown(l: &str) -> &str {
    l.strip_suffix('\r').unwrap_or(l)
}

/// The x of byte `col` of `t` in its galley.
fn col_x(g: &Galley, t: &str, col: usize) -> f32 {
    let col = col.min(t.len());
    let c = if t.is_ascii() { col } else { t[..col].chars().count() };
    g.pos_from_cursor(CCursor::new(c)).min.x
}

/// One line's layout: the colours of its spans.
fn line_job(t: &str, spans: &[(u32, u32, Color32)], font: &FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let fmt = |c: Color32| TextFormat { font_id: font.clone(), color: c, ..Default::default() };
    let mut at = 0;
    for &(a, b, c) in spans {
        let (a, b) = ((a as usize).min(t.len()).max(at), (b as usize).min(t.len()));
        if a > at && t.is_char_boundary(a) {
            job.append(&t[at..a], 0.0, fmt(theme::SYN_TEXT));
            at = a;
        }
        if b > at && t.is_char_boundary(b) {
            job.append(&t[at..b], 0.0, fmt(c));
            at = b;
        }
    }
    if at < t.len() || t.is_empty() {
        job.append(&t[at..], 0.0, fmt(theme::SYN_TEXT));
    }
    job
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests72;
#[cfg(test)]
mod tests74;
