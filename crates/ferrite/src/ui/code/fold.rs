//! Folding (U7.2): the regions a text can fold, by language, and the
//! folds of a view (which lines are hidden, and the row each line is on).
//!
//! * **asm:** `;region` / `;endregion` (also `; #region`), and a global
//!   label's block: from the label to the last line of code before the
//!   next global label (the comment lines above the next label are its
//!   own).
//! * **C:** braces that span lines (the closing line stays visible), block
//!   comments, and `#if` / `#ifdef` / `#ifndef` … `#endif`.
//! * **BASIC:** `SUB` / `FUNCTION` … `END`, a block `IF … THEN` … `END IF`,
//!   `FOR` … `NEXT`, `DO` … `LOOP`, `WHILE` … `WEND` (the closing line stays
//!   visible).
//!
//! A [`Region`] is a header line and the last line it hides; folds are
//! anchored to lines and move with the edits ([`Folds::edited`]).

use super::buffer::{Buffer, Edit};

/// The language's folding rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FoldLang {
    /// No regions.
    #[default]
    None,
    Asm,
    C,
    Basic,
}

/// A foldable block: the header line stays, `start + 1 ..= end` hide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Region {
    pub start: usize,
    pub end: usize,
}

/// The regions of a text, sorted by start (the largest first when several
/// start on one line), each hiding at least one line.
pub fn regions(lang: FoldLang, buf: &Buffer) -> Vec<Region> {
    let mut v = match lang {
        FoldLang::None => Vec::new(),
        FoldLang::Asm => asm_regions(buf),
        FoldLang::C => c_regions(buf),
        FoldLang::Basic => basic_regions(buf),
    };
    v.retain(|r| r.end > r.start);
    v.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    v.dedup();
    v
}

fn asm_region_mark(t: &str) -> Option<bool> {
    let c = t.trim_start().strip_prefix(';')?;
    let c = c.trim_start().trim_start_matches('#').to_ascii_lowercase();
    if c.starts_with("endregion") {
        Some(false)
    } else if c.starts_with("region") {
        Some(true)
    } else {
        None
    }
}

/// A global label at the line's start (`name:` or `name` before an
/// instruction), not a local (`.x`), not a constant (`x equ 1`).
fn asm_global_label(t: &str) -> bool {
    let first = t.chars().next();
    if !first.is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
        return false;
    }
    let end = t.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')).unwrap_or(t.len());
    let name = &t[..end];
    if name.contains('.') {
        return false;
    }
    let rest = t[end..].trim_start();
    let rest = rest.strip_prefix(':').unwrap_or(rest).trim_start().to_ascii_lowercase();
    !(rest.starts_with("equ") || rest.starts_with('=') || rest.starts_with("defl"))
        && (t[end..].starts_with(':') || rest.is_empty() || rest.starts_with(';'))
}

fn asm_regions(buf: &Buffer) -> Vec<Region> {
    let mut out = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut label: Option<usize> = None;
    // The last line of the label's block: code, not a comment or blank.
    let mut last_code = 0;
    let n = buf.line_count();
    for l in 0..n {
        let t = buf.line(l);
        match asm_region_mark(t) {
            Some(true) => stack.push(l),
            Some(false) => {
                if let Some(s) = stack.pop() {
                    out.push(Region { start: s, end: l });
                }
            }
            None => {}
        }
        if asm_global_label(t) {
            if let Some(s) = label {
                out.push(Region { start: s, end: last_code });
            }
            label = Some(l);
            last_code = l;
        } else {
            let s = t.trim();
            if !s.is_empty() && !s.starts_with(';') {
                last_code = l;
            }
        }
    }
    if let Some(s) = label {
        out.push(Region { start: s, end: last_code });
    }
    out
}

fn c_regions(buf: &Buffer) -> Vec<Region> {
    let mut out = Vec::new();
    let mut braces: Vec<usize> = Vec::new();
    let mut ifs: Vec<usize> = Vec::new();
    let mut comment: Option<usize> = None;
    for l in 0..buf.line_count() {
        let t = buf.line(l).as_bytes();
        let mut i = 0;
        // A preprocessor line (outside a comment).
        if comment.is_none() {
            let s = buf.line(l).trim_start();
            if let Some(d) = s.strip_prefix('#') {
                let d = d.trim_start();
                if d.starts_with("if") {
                    ifs.push(l);
                } else if d.starts_with("endif") {
                    if let Some(s) = ifs.pop()
                        && l > s + 1
                    {
                        out.push(Region { start: s, end: l - 1 });
                    }
                }
                continue;
            }
        }
        while i < t.len() {
            if let Some(s) = comment {
                if t[i] == b'*' && t.get(i + 1) == Some(&b'/') {
                    comment = None;
                    if l > s {
                        out.push(Region { start: s, end: l });
                    }
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            match t[i] {
                b'/' if t.get(i + 1) == Some(&b'/') => break,
                b'/' if t.get(i + 1) == Some(&b'*') => {
                    comment = Some(l);
                    i += 2;
                    continue;
                }
                q @ (b'"' | b'\'') => {
                    i += 1;
                    while i < t.len() && t[i] != q {
                        i += if t[i] == b'\\' { 2 } else { 1 };
                    }
                }
                b'{' => braces.push(l),
                b'}' => {
                    if let Some(s) = braces.pop() {
                        // The closing brace's line stays visible.
                        if l > s + 1 {
                            out.push(Region { start: s, end: l - 1 });
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    out
}

/// The statements of a BASIC line (split at `:` outside strings and
/// comments), each upper-cased, without a line number.
fn basic_statements(t: &str) -> Vec<String> {
    let t = t.trim_start();
    let t = t.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote = false;
    for c in t.chars() {
        if quote {
            quote = c != '"';
            continue;
        }
        match c {
            '"' => quote = true,
            '\'' => break,
            ':' => out.push(std::mem::take(&mut cur)),
            c => cur.push(c.to_ascii_uppercase()),
        }
    }
    out.push(cur);
    out.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && !s.starts_with("REM")).collect()
}

fn word(s: &str, w: &str) -> bool {
    s == w || (s.starts_with(w) && !s[w.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$'))
}

fn basic_regions(buf: &Buffer) -> Vec<Region> {
    #[derive(PartialEq, Clone, Copy)]
    enum B {
        Sub,
        If,
        For,
        Do,
        While,
    }
    let mut out = Vec::new();
    let mut stack: Vec<(B, usize)> = Vec::new();
    let close = |stack: &mut Vec<(B, usize)>, k: B, l: usize, out: &mut Vec<Region>| {
        if let Some(i) = stack.iter().rposition(|x| x.0 == k) {
            let (_, s) = stack[i];
            stack.truncate(i);
            if l > s + 1 {
                out.push(Region { start: s, end: l - 1 });
            }
        }
    };
    for l in 0..buf.line_count() {
        let stmts = basic_statements(buf.line(l));
        let n = stmts.len();
        for (k, s) in stmts.iter().enumerate() {
            let s = s.strip_prefix("PRIVATE ").or_else(|| s.strip_prefix("PUBLIC ")).unwrap_or(s);
            if word(s, "END") {
                let rest = s[3..].trim_start();
                if word(rest, "SUB") || word(rest, "FUNCTION") {
                    close(&mut stack, B::Sub, l, &mut out);
                } else if word(rest, "IF") {
                    close(&mut stack, B::If, l, &mut out);
                } else if word(rest, "WHILE") {
                    close(&mut stack, B::While, l, &mut out);
                }
            } else if word(s, "ENDIF") {
                close(&mut stack, B::If, l, &mut out);
            } else if word(s, "SUB") || word(s, "FUNCTION") {
                stack.push((B::Sub, l));
            } else if word(s, "IF") {
                // A block IF: THEN ends the line.
                if k + 1 == n && s.ends_with("THEN") {
                    stack.push((B::If, l));
                }
            } else if word(s, "FOR") {
                stack.push((B::For, l));
            } else if word(s, "NEXT") {
                close(&mut stack, B::For, l, &mut out);
            } else if word(s, "DO") {
                stack.push((B::Do, l));
            } else if word(s, "LOOP") {
                close(&mut stack, B::Do, l, &mut out);
            } else if word(s, "WHILE") {
                stack.push((B::While, l));
            } else if word(s, "WEND") {
                close(&mut stack, B::While, l, &mut out);
            }
        }
    }
    out
}

/// A view's folds: the folded regions (sorted by start), and the hidden
/// lines they make (merged ranges, inclusive).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folds {
    folded: Vec<Region>,
    hidden: Vec<(usize, usize)>,
    /// Hidden lines before each range of `hidden`.
    before: Vec<usize>,
}

impl Folds {
    pub fn is_empty(&self) -> bool {
        self.folded.is_empty()
    }

    pub fn folded(&self) -> &[Region] {
        &self.folded
    }

    /// The folds' header lines (the session keeps these).
    pub fn starts(&self) -> Vec<usize> {
        self.folded.iter().map(|r| r.start).collect()
    }

    fn rebuild(&mut self) {
        self.folded.sort();
        self.folded.dedup_by_key(|r| r.start);
        self.hidden.clear();
        for r in &self.folded {
            let (a, b) = (r.start + 1, r.end);
            match self.hidden.last_mut() {
                Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
                _ => self.hidden.push((a, b)),
            }
        }
        self.before.clear();
        let mut n = 0;
        for &(a, b) in &self.hidden {
            self.before.push(n);
            n += b - a + 1;
        }
    }

    pub fn is_folded(&self, start: usize) -> bool {
        self.folded.iter().any(|r| r.start == start)
    }

    pub fn fold(&mut self, r: Region) {
        if r.end > r.start && !self.is_folded(r.start) {
            self.folded.push(r);
            self.rebuild();
        }
    }

    /// Unfold the fold with this header; true if there was one.
    pub fn unfold(&mut self, start: usize) -> bool {
        let n = self.folded.len();
        self.folded.retain(|r| r.start != start);
        let changed = self.folded.len() != n;
        if changed {
            self.rebuild();
        }
        changed
    }

    pub fn clear(&mut self) {
        self.folded.clear();
        self.rebuild();
    }

    /// The hidden range a line is in.
    fn range_of(&self, line: usize) -> Option<usize> {
        let i = self.hidden.partition_point(|r| r.1 < line);
        self.hidden.get(i).filter(|r| r.0 <= line).map(|_| i)
    }

    pub fn is_hidden(&self, line: usize) -> bool {
        self.range_of(line).is_some()
    }

    /// Unfold every fold hiding `line`; true if any.
    pub fn reveal(&mut self, line: usize) -> bool {
        if !self.is_hidden(line) {
            return false;
        }
        self.folded.retain(|r| !(r.start < line && line <= r.end));
        self.rebuild();
        true
    }

    /// The ranges of hidden lines (in order, merged).
    pub fn hidden(&self) -> &[(usize, usize)] {
        &self.hidden
    }

    /// The rows shown for `lines` lines.
    pub fn rows(&self, lines: usize) -> usize {
        let hidden: usize = self.hidden.iter().filter(|r| r.0 < lines).map(|r| r.1.min(lines - 1) - r.0 + 1).sum();
        lines - hidden
    }

    /// The row a line is drawn on (a hidden line: its fold's header row).
    pub fn row_of(&self, line: usize) -> usize {
        let i = self.hidden.partition_point(|r| r.0 <= line);
        if i == 0 {
            return line;
        }
        let (a, b) = self.hidden[i - 1];
        let before = self.before[i - 1];
        if line <= b { a - 1 - before } else { line - before - (b - a + 1) }
    }

    /// The line drawn on a row.
    pub fn line_of(&self, row: usize) -> usize {
        // The last hidden range starting at or before the line.
        let mut line = row;
        for (i, &(a, b)) in self.hidden.iter().enumerate() {
            if a <= row + self.before[i] {
                line = row + self.before[i] + (b - a + 1);
            } else {
                break;
            }
        }
        line
    }

    /// The fold whose header is `line`, if folded: how many lines it hides.
    pub fn hides(&self, line: usize) -> Option<usize> {
        self.folded.iter().find(|r| r.start == line).map(|r| r.end - r.start)
    }

    /// The folds after an edit (in the order applied): a fold whose hidden
    /// lines it touches, or that it splits at its header line, unfolds;
    /// the others move with their lines. True when one unfolded.
    pub fn edited(&mut self, e: &Edit) -> bool {
        if self.folded.is_empty() {
            return false;
        }
        let (a, b) = (e.start.line, e.old_end.line);
        let multi = e.new_end.line != a || b != a;
        let delta = e.new_end.line as isize - b as isize;
        let n = self.folded.len();
        self.folded.retain(|r| {
            let touches = a <= r.end && b >= r.start;
            !(touches && (multi || a > r.start))
        });
        let unfolded = self.folded.len() != n;
        for r in &mut self.folded {
            if r.start > b {
                r.start = (r.start as isize + delta).max(0) as usize;
                r.end = (r.end as isize + delta).max(0) as usize;
            }
        }
        self.rebuild();
        unfolded
    }

    /// Keep the folds that still head a region (their ends follow it).
    pub fn validate(&mut self, regions: &[Region]) {
        if self.folded.is_empty() {
            return;
        }
        self.folded = self
            .folded
            .iter()
            .filter_map(|f| regions.iter().find(|r| r.start == f.start).copied())
            .collect();
        self.rebuild();
    }
}
