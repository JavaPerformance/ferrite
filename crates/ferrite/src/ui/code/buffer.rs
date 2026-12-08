//! The text of a [`super::CodeView`]: a line buffer, positions, edits,
//! selections (several from the start) and grouped undo.
//!
//! * A [`Pos`] is a line (0-based) and a byte column in it (always on a
//!   character boundary).
//! * An [`Edit`] replaces `start..old_end` with `new_text`; it is what the
//!   "text changed" event carries (U7.3) and what undo stores.
//! * [`Cursors`] are one or more [`Sel`]ections, sorted and never
//!   overlapping; every edit acts on each of them at once.

use std::cell::{Cell, OnceCell};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub line: usize,
    /// A byte in the line.
    pub col: usize,
}

impl Pos {
    pub const fn new(line: usize, col: usize) -> Pos {
        Pos { line, col }
    }
}

/// One replacement: `start..old_end` (before) became `start..new_end`
/// (after). Several edits of one change are listed in the order they were
/// applied (the last selection first), so applying them one by one to the
/// old text gives the new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: Pos,
    pub old_end: Pos,
    pub new_end: Pos,
    pub old_text: String,
    pub new_text: String,
}

/// The lines of a text ("a\nb\n" is "a", "b" and "").
pub struct Buffer {
    lines: Vec<String>,
    version: u64,
    joined: OnceCell<String>,
    /// The byte where each line starts in [`Buffer::text`].
    starts: OnceCell<Vec<usize>>,
    /// The longest line in characters (for the horizontal scroll).
    widest: Cell<Option<usize>>,
}

impl Default for Buffer {
    fn default() -> Self {
        Buffer::new("")
    }
}

impl Clone for Buffer {
    fn clone(&self) -> Self {
        Buffer { lines: self.lines.clone(), version: self.version, joined: OnceCell::new(), starts: OnceCell::new(), widest: Cell::new(None) }
    }
}

impl std::fmt::Debug for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Buffer({} lines, v{})", self.lines.len(), self.version)
    }
}

impl Buffer {
    pub fn new(text: &str) -> Buffer {
        Buffer {
            lines: text.split('\n').map(String::from).collect(),
            version: 0,
            joined: OnceCell::new(),
            starts: OnceCell::new(),
            widest: Cell::new(None),
        }
    }

    /// Changes on every edit (caches key on it).
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Line `i` ("" past the end).
    pub fn line(&self, i: usize) -> &str {
        self.lines.get(i).map_or("", String::as_str)
    }

    #[allow(dead_code)] // (for U7.2 and U7.3)
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// The whole text (joined once per version).
    pub fn text(&self) -> &str {
        self.joined.get_or_init(|| self.lines.join("\n"))
    }

    /// The whole text's length in bytes.
    pub fn len(&self) -> usize {
        let s = self.line_starts();
        s.last().copied().unwrap_or(0) + self.lines.last().map_or(0, String::len)
    }

    #[allow(dead_code)] // (for U7.2 and U7.3)
    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    fn line_starts(&self) -> &[usize] {
        self.starts.get_or_init(|| {
            let mut at = 0;
            self.lines
                .iter()
                .map(|l| {
                    let s = at;
                    at += l.len() + 1;
                    s
                })
                .collect()
        })
    }

    /// The longest line, in characters.
    pub fn widest_line(&self) -> usize {
        if let Some(w) = self.widest.get() {
            return w;
        }
        let w = self.lines.iter().map(|l| if l.is_ascii() { l.len() } else { l.chars().count() }).max().unwrap_or(0);
        self.widest.set(Some(w));
        w
    }

    /// The end of the text.
    pub fn end(&self) -> Pos {
        let line = self.lines.len() - 1;
        Pos::new(line, self.lines[line].len())
    }

    /// `p` inside the text, on a character boundary (down).
    pub fn clamp(&self, p: Pos) -> Pos {
        if p.line >= self.lines.len() {
            return self.end();
        }
        let l = &self.lines[p.line];
        let mut c = p.col.min(l.len());
        while !l.is_char_boundary(c) {
            c -= 1;
        }
        Pos::new(p.line, c)
    }

    /// The byte offset of `p` in [`Buffer::text`].
    pub fn offset(&self, p: Pos) -> usize {
        let p = self.clamp(p);
        self.line_starts()[p.line] + p.col
    }

    /// The position of a byte offset (clamped, on a boundary).
    pub fn pos_at(&self, off: usize) -> Pos {
        let s = self.line_starts();
        let line = s.partition_point(|&x| x <= off).saturating_sub(1);
        self.clamp(Pos::new(line, off - s[line]))
    }

    /// The text from `a` to `b`.
    pub fn slice(&self, a: Pos, b: Pos) -> String {
        let (a, b) = order(self.clamp(a), self.clamp(b));
        if a.line == b.line {
            return self.lines[a.line][a.col..b.col].to_string();
        }
        let mut s = self.lines[a.line][a.col..].to_string();
        for l in &self.lines[a.line + 1..b.line] {
            s.push('\n');
            s.push_str(l);
        }
        s.push('\n');
        s.push_str(&self.lines[b.line][..b.col]);
        s
    }

    fn touch(&mut self) {
        self.version += 1;
        self.joined = OnceCell::new();
        self.starts = OnceCell::new();
        self.widest.set(None);
    }

    /// Replace `a..b` with `text`.
    pub fn replace(&mut self, a: Pos, b: Pos, text: &str) -> Edit {
        let (a, b) = order(self.clamp(a), self.clamp(b));
        let old_text = self.slice(a, b);
        let tail = self.lines[b.line][b.col..].to_string();
        let mut new: Vec<String> = text.split('\n').map(String::from).collect();
        let n = new.len();
        let last_len = new[n - 1].len();
        new[0].insert_str(0, &self.lines[a.line][..a.col]);
        let new_end = if n == 1 { Pos::new(a.line, a.col + last_len) } else { Pos::new(a.line + n - 1, last_len) };
        new[n - 1].push_str(&tail);
        if n == 1 && a.line == b.line {
            self.lines[a.line] = new.pop().unwrap_or_default();
        } else {
            self.lines.splice(a.line..=b.line, new);
        }
        self.touch();
        Edit { start: a, old_end: b, new_end, old_text, new_text: text.to_string() }
    }

    /// Replace the whole text.
    #[allow(dead_code)] // (for U7.2 and U7.3)
    pub fn set_text(&mut self, text: &str) -> Edit {
        self.replace(Pos::default(), self.end(), text)
    }

    /// Apply non-overlapping replacements (sorted by start) as one change:
    /// the edits in the order applied and where each replacement now ends.
    pub fn apply(&mut self, changes: &[(Pos, Pos, String)]) -> (Vec<Edit>, Vec<Pos>) {
        let mut ends = vec![Pos::default(); changes.len()];
        let mut edits = Vec::with_capacity(changes.len());
        for i in (0..changes.len()).rev() {
            let (a, b, t) = &changes[i];
            let e = self.replace(*a, *b, t);
            for end in &mut ends[i + 1..] {
                *end = shift(*end, &e);
            }
            ends[i] = e.new_end;
            edits.push(e);
        }
        (edits, ends)
    }
}

/// `p` (at or after `e.old_end`, before `e`) after the edit `e`.
pub fn shift(p: Pos, e: &Edit) -> Pos {
    if p.line == e.old_end.line && p.col >= e.old_end.col {
        Pos::new(e.new_end.line, p.col - e.old_end.col + e.new_end.col)
    } else if p.line > e.old_end.line {
        Pos::new(p.line + e.new_end.line - e.old_end.line, p.col)
    } else {
        p
    }
}

pub fn order(a: Pos, b: Pos) -> (Pos, Pos) {
    if a <= b { (a, b) } else { (b, a) }
}

/// One selection: `anchor` stays, `head` (the caret) moves. `goal` is the
/// column (in characters) up and down keep to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sel {
    pub anchor: Pos,
    pub head: Pos,
    pub goal: Option<usize>,
}

impl Sel {
    pub fn caret(p: Pos) -> Sel {
        Sel { anchor: p, head: p, goal: None }
    }

    pub fn new(anchor: Pos, head: Pos) -> Sel {
        Sel { anchor, head, goal: None }
    }

    pub fn start(&self) -> Pos {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> Pos {
        self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    fn same_place(&self, o: &Sel) -> bool {
        self.anchor == o.anchor && self.head == o.head
    }
}

/// The selections (one or more; U7.2 adds the ways to make more): sorted,
/// never overlapping; `primary` is the one the view follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cursors {
    pub sels: Vec<Sel>,
    pub primary: usize,
}

impl Default for Cursors {
    fn default() -> Self {
        Cursors::one(Pos::default())
    }
}

impl Cursors {
    pub fn one(p: Pos) -> Cursors {
        Cursors { sels: vec![Sel::caret(p)], primary: 0 }
    }

    pub fn from_sel(s: Sel) -> Cursors {
        Cursors { sels: vec![s], primary: 0 }
    }

    pub fn primary(&self) -> Sel {
        self.sels[self.primary.min(self.sels.len() - 1)]
    }

    /// Add a selection (it becomes the primary one).
    #[allow(dead_code)] // (for U7.2 and U7.3)
    pub fn add(&mut self, s: Sel) {
        self.sels.push(s);
        self.primary = self.sels.len() - 1;
        self.normalize();
    }

    /// Keep only the primary selection.
    pub fn collapse(&mut self) {
        let p = self.primary();
        *self = Cursors::from_sel(p);
    }

    /// Sort, and merge selections that overlap or touch at a caret.
    pub fn normalize(&mut self) {
        if self.sels.is_empty() {
            self.sels.push(Sel::default());
        }
        let primary = self.primary();
        let mut v: Vec<(Sel, bool)> = self.sels.iter().map(|s| (*s, s.same_place(&primary))).collect();
        v.sort_by_key(|(s, _)| (s.start(), s.end()));
        let mut out: Vec<(Sel, bool)> = Vec::with_capacity(v.len());
        for (s, p) in v {
            if let Some((last, lp)) = out.last_mut()
                && (s.start() < last.end() || s.start() == last.start() || (s.is_empty() && s.start() == last.end()))
            {
                let (a, b) = (last.start().min(s.start()), last.end().max(s.end()));
                let fwd = last.head >= last.anchor;
                *last = if fwd { Sel::new(a, b) } else { Sel::new(b, a) };
                *lp |= p;
                continue;
            }
            out.push((s, p));
        }
        self.primary = out.iter().position(|x| x.1).unwrap_or(0);
        self.sels = out.into_iter().map(|x| x.0).collect();
    }

    fn same_place(&self, o: &Cursors) -> bool {
        self.sels.len() == o.sels.len() && self.sels.iter().zip(&o.sels).all(|(a, b)| a.same_place(b))
    }
}

/// What kind of change, for grouping undo steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Typed characters: merged while typing on.
    Typing,
    /// Backspace or Delete: merged while deleting on.
    Deleting,
    /// Everything else (paste, cut, indent, replace, a whole new text):
    /// a step of its own.
    Other,
}

/// One undo step.
#[derive(Clone, Debug)]
pub struct Group {
    pub edits: Vec<Edit>,
    pub before: Cursors,
    pub after: Cursors,
    pub kind: Kind,
    pub time: f64,
}

/// Typing merges into one step until a pause this long.
pub const MERGE_SECS: f64 = 1.0;
const MAX_UNDO: usize = 1000;

/// Undo and redo, grouped.
#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<Group>,
    redo: Vec<Group>,
    /// The next change starts a step of its own.
    sealed: bool,
}

impl History {
    pub fn record(&mut self, g: Group) {
        self.redo.clear();
        let typed_line = g.kind == Kind::Typing && g.edits.iter().any(|e| e.new_text.contains('\n'));
        if !self.sealed
            && let Some(last) = self.undo.last_mut()
            && last.kind == g.kind
            && g.kind != Kind::Other
            && g.time - last.time < MERGE_SECS
            && last.after.same_place(&g.before)
        {
            last.edits.extend(g.edits);
            last.after = g.after;
            last.time = g.time;
        } else {
            self.undo.push(g);
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        // A new line ends the step (one undo takes back one line typed).
        self.sealed = typed_line;
    }

    /// The next change starts a new step (the cursor moved, a click).
    pub fn seal(&mut self) {
        self.sealed = true;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    #[cfg(test)]
    pub fn steps(&self) -> usize {
        self.undo.len()
    }

    /// Take back the last step: the edits that did it and the cursors.
    pub fn undo(&mut self, buf: &mut Buffer) -> Option<(Vec<Edit>, Cursors)> {
        let g = self.undo.pop()?;
        let mut done = Vec::with_capacity(g.edits.len());
        for e in g.edits.iter().rev() {
            done.push(buf.replace(e.start, e.new_end, &e.old_text));
        }
        let c = g.before.clone();
        self.redo.push(g);
        self.sealed = true;
        Some((done, c))
    }

    pub fn redo(&mut self, buf: &mut Buffer) -> Option<(Vec<Edit>, Cursors)> {
        let g = self.redo.pop()?;
        let mut done = Vec::with_capacity(g.edits.len());
        for e in &g.edits {
            done.push(buf.replace(e.start, e.old_end, &e.new_text));
        }
        let c = g.after.clone();
        self.undo.push(g);
        self.sealed = true;
        Some((done, c))
    }
}

// ---- Words and moves ----

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

/// A word character (letters, digits, `_`).
pub fn is_word(c: char) -> bool {
    class(c) == Class::Word
}

/// The previous character boundary in `s` before `i` (0 at the start).
pub fn prev_char(s: &str, i: usize) -> usize {
    s[..i].char_indices().next_back().map_or(0, |(j, _)| j)
}

pub fn next_char(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(i, |c| i + c.len_utf8())
}

impl Buffer {
    /// One character left (to the end of the line above at a line start).
    pub fn left(&self, p: Pos) -> Pos {
        if p.col > 0 {
            Pos::new(p.line, prev_char(self.line(p.line), p.col))
        } else if p.line > 0 {
            Pos::new(p.line - 1, self.line(p.line - 1).len())
        } else {
            p
        }
    }

    pub fn right(&self, p: Pos) -> Pos {
        let l = self.line(p.line);
        if p.col < l.len() {
            Pos::new(p.line, next_char(l, p.col))
        } else if p.line + 1 < self.lines.len() {
            Pos::new(p.line + 1, 0)
        } else {
            p
        }
    }

    /// Ctrl+Left: to the start of this or the previous word.
    pub fn word_left(&self, p: Pos) -> Pos {
        if p.col == 0 {
            return self.left(p);
        }
        let l = self.line(p.line);
        let chars: Vec<(usize, char)> = l[..p.col].char_indices().collect();
        let mut i = chars.len();
        while i > 0 && class(chars[i - 1].1) == Class::Space {
            i -= 1;
        }
        if i == 0 {
            return Pos::new(p.line, 0);
        }
        let k = class(chars[i - 1].1);
        while i > 0 && class(chars[i - 1].1) == k {
            i -= 1;
        }
        Pos::new(p.line, chars.get(i).map_or(0, |c| c.0))
    }

    /// Ctrl+Right: to the end of this or the next word.
    pub fn word_right(&self, p: Pos) -> Pos {
        let l = self.line(p.line);
        if p.col >= l.len() {
            return self.right(p);
        }
        let mut it = l[p.col..].char_indices().map(|(i, c)| (p.col + i, c)).peekable();
        while it.peek().is_some_and(|x| class(x.1) == Class::Space) {
            it.next();
        }
        let Some(&(_, c0)) = it.peek() else { return Pos::new(p.line, l.len()) };
        let k = class(c0);
        while it.peek().is_some_and(|x| class(x.1) == k) {
            it.next();
        }
        Pos::new(p.line, it.peek().map_or(l.len(), |x| x.0))
    }

    /// The word (or run of spaces or punctuation) at `p`: a double click.
    pub fn word_at(&self, p: Pos) -> (Pos, Pos) {
        let p = self.clamp(p);
        let l = self.line(p.line);
        if l.is_empty() {
            return (p, p);
        }
        // The character under the pointer, else the one before it.
        let at = if p.col < l.len() { p.col } else { prev_char(l, p.col) };
        let k = class(l[at..].chars().next().unwrap_or(' '));
        let mut a = at;
        while a > 0 {
            let b = prev_char(l, a);
            if class(l[b..].chars().next().unwrap_or(' ')) != k {
                break;
            }
            a = b;
        }
        let mut e = at;
        while e < l.len() && class(l[e..].chars().next().unwrap_or(' ')) == k {
            e = next_char(l, e);
        }
        (Pos::new(p.line, a), Pos::new(p.line, e))
    }

    /// The whole line with its newline: a triple click.
    pub fn line_range(&self, line: usize) -> (Pos, Pos) {
        let line = line.min(self.lines.len() - 1);
        let end = if line + 1 < self.lines.len() { Pos::new(line + 1, 0) } else { Pos::new(line, self.lines[line].len()) };
        (Pos::new(line, 0), end)
    }

    /// Home: the first non-blank of the line, or its start when already
    /// there.
    pub fn smart_home(&self, p: Pos) -> Pos {
        let l = self.line(p.line);
        let first = l.len() - l.trim_start().len();
        if p.col == first { Pos::new(p.line, 0) } else { Pos::new(p.line, first) }
    }

    /// End: the end of the line (before a `\r`).
    pub fn line_end(&self, p: Pos) -> Pos {
        let l = self.line(p.line);
        Pos::new(p.line, l.strip_suffix('\r').unwrap_or(l).len())
    }

    /// The character column (for up and down).
    pub fn char_col(&self, p: Pos) -> usize {
        let l = self.line(p.line);
        l[..p.col.min(l.len())].chars().count()
    }

    /// The byte of character column `c` in `line` (its end when shorter).
    pub fn col_of_char(&self, line: usize, c: usize) -> usize {
        let l = self.line(line);
        l.char_indices().nth(c).map_or(l.len(), |x| x.0)
    }

    /// `n` lines up (negative) or down, keeping the column.
    pub fn vertical(&self, s: &Sel, n: isize) -> Sel {
        let goal = s.goal.unwrap_or_else(|| self.char_col(s.head));
        let last = self.lines.len() as isize - 1;
        let target = s.head.line as isize + n;
        let head = if target < 0 {
            Pos::new(0, 0)
        } else if target > last {
            self.end()
        } else {
            let line = target as usize;
            Pos::new(line, self.col_of_char(line, goal))
        };
        Sel { anchor: s.anchor, head, goal: Some(goal) }
    }

    /// The indentation a new line after `line` gets.
    pub fn indent_of(&self, line: usize) -> &str {
        let l = self.line(line);
        &l[..l.len() - l.trim_start_matches([' ', '\t']).len()]
    }

    /// One level of indentation for this text: a tab when its lines are
    /// mostly indented with tabs, else four spaces.
    pub fn indent_unit(&self) -> &'static str {
        let (mut tabs, mut spaces) = (0, 0);
        for l in self.lines.iter().take(2000) {
            if l.starts_with('\t') {
                tabs += 1;
            } else if l.starts_with("  ") {
                spaces += 1;
            }
        }
        if tabs >= spaces { "\t" } else { "    " }
    }
}
