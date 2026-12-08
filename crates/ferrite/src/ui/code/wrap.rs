//! Word wrap (U7.4): a long line is drawn on several rows of the view
//! (soft rows: the text keeps its lines). The rows break after a space in
//! the row's second half, else at the view's width; a tab is four columns
//! (as drawn). With wrap off, a row is a line (folded lines skipped).

use std::sync::Arc;

use egui::FontId;
use egui::text::LayoutJob;

use super::{Buffer, Folds, Pos, Sel, next_shown, shown};

/// Where line `t` breaks into rows of at most `cols` columns: the byte
/// offset of each row after the first (none: one row).
pub fn wrap_breaks(t: &str, cols: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if t.len() <= cols && !t.contains('\t') {
        return out;
    }
    let cols = cols.max(8);
    let mut w = 0usize;
    let mut row_start = 0usize;
    // The byte after the row's last space, and the row's width up to it.
    let mut space: Option<(usize, usize)> = None;
    for (i, ch) in t.char_indices() {
        let cw = if ch == '\t' { 4 } else { 1 };
        if w + cw > cols && i > row_start {
            match space.filter(|&(b, sw)| sw * 2 >= cols && b > row_start) {
                Some((b, sw)) => {
                    out.push(b);
                    w -= sw;
                    row_start = b;
                }
                None => {
                    out.push(i);
                    w = 0;
                    row_start = i;
                }
            }
            space = None;
        }
        w += cw;
        if ch == ' ' || ch == '\t' {
            space = Some((i + ch.len_utf8(), w));
        }
    }
    out
}

/// The first row of each line for a width (and folds): a hidden line has
/// no rows of its own.
pub struct WrapRows {
    key: (u64, usize, Vec<(usize, usize)>),
    starts: Vec<u32>,
}

impl WrapRows {
    pub fn new(buf: &Buffer, folds: &Folds, cols: usize) -> WrapRows {
        let lines = buf.line_count();
        let hidden = folds.hidden();
        let mut starts = Vec::with_capacity(lines + 1);
        let mut row = 0u32;
        let mut h = 0;
        for l in 0..lines {
            starts.push(row);
            while h < hidden.len() && hidden[h].1 < l {
                h += 1;
            }
            if h < hidden.len() && hidden[h].0 <= l {
                continue;
            }
            row += wrap_breaks(shown(buf.line(l)), cols).len() as u32 + 1;
        }
        starts.push(row);
        WrapRows { key: (buf.version(), cols, hidden.to_vec()), starts }
    }

    /// Still right for this text, width and folds.
    pub fn fits(&self, buf: &Buffer, folds: &Folds, cols: usize) -> bool {
        self.key.0 == buf.version() && self.key.1 == cols && self.key.2 == folds.hidden()
    }
}

/// The view's rows: a line per row (folded lines skipped), or with word
/// wrap, as many rows as a line needs.
#[derive(Clone)]
pub struct RowMap {
    pub folds: Folds,
    pub wrap: Option<(Arc<WrapRows>, usize)>,
}

impl RowMap {
    pub fn rows(&self, lines: usize) -> usize {
        match &self.wrap {
            Some((w, _)) => *w.starts.last().unwrap_or(&0) as usize,
            None => self.folds.rows(lines),
        }
    }

    /// The first row of a line.
    pub fn row_of(&self, l: usize) -> usize {
        match &self.wrap {
            Some((w, _)) => w.starts[l.min(w.starts.len() - 1)] as usize,
            None => self.folds.row_of(l),
        }
    }

    /// The line drawn on a row.
    pub fn line_of(&self, row: usize) -> usize {
        match &self.wrap {
            Some((w, _)) => {
                let n = w.starts.len() - 1;
                w.starts[..n].partition_point(|s| *s as usize <= row).saturating_sub(1)
            }
            None => self.folds.line_of(row),
        }
    }

    /// Where a line breaks into rows (none: wrap is off, or it fits).
    pub fn breaks(&self, t: &str) -> Vec<usize> {
        match &self.wrap {
            Some((_, cols)) => wrap_breaks(t, *cols),
            None => Vec::new(),
        }
    }
}

/// `t` with a newline at each break.
pub fn with_breaks(t: &str, brk: &[usize]) -> String {
    let mut s = String::with_capacity(t.len() + brk.len());
    let mut at = 0;
    for &b in brk {
        s.push_str(&t[at..b]);
        s.push('\n');
        at = b;
    }
    s.push_str(&t[at..]);
    s
}

/// Byte `col` of `t` -> its character index in `with_breaks(t, brk)`,
/// and its row.
pub fn wrapped_index(t: &str, brk: &[usize], col: usize) -> (usize, usize) {
    let col = col.min(t.len());
    let k = brk.partition_point(|b| *b <= col);
    (t[..col].chars().count() + k, k)
}

/// The character index of the end of row `k` (before its newline) in
/// `with_breaks(t, brk)`.
pub fn row_end_index(t: &str, brk: &[usize], k: usize) -> usize {
    match brk.get(k) {
        Some(&b) => t[..b].chars().count() + k,
        None => t.chars().count() + brk.len(),
    }
}

/// A character index in `with_breaks(t, brk)` -> the byte of `t` (a
/// row's end: the next row's start).
pub fn byte_of_wrapped(t: &str, brk: &[usize], c2: usize) -> usize {
    let mut before = 0;
    for (j, &b) in brk.iter().enumerate() {
        let nl = t[..b].chars().count() + j;
        if nl < c2 {
            before += 1;
        }
    }
    let c = c2 - before.min(c2);
    t.char_indices().nth(c).map_or(t.len(), |(i, _)| i)
}

/// A wrapped line's layout: its colours, a newline at each break.
pub fn wrapped_job(t: &str, spans: &[(u32, u32, egui::Color32)], brk: &[usize], font: &FontId) -> LayoutJob {
    let shift = |o: u32, end: bool| -> u32 { o + brk.iter().filter(|b| if end { (**b as u32) < o } else { **b as u32 <= o }).count() as u32 };
    let sp: Vec<(u32, u32, egui::Color32)> = spans.iter().map(|&(a, b, c)| (shift(a, false), shift(b, true), c)).collect();
    super::line_job(&with_breaks(t, brk), &sp, font)
}

/// Up (`n` -1) or Down (1) a row with word wrap at `cols`: within a
/// wrapped line, else to the next or previous shown line's nearest row;
/// the goal is the column within the row.
pub fn vertical_wrapped(b: &Buffer, f: &Folds, s: &Sel, n: isize, cols: usize) -> Sel {
    let rows_of = |l: usize| -> (Vec<usize>, &str) {
        let t = shown(b.line(l));
        (wrap_breaks(t, cols), t)
    };
    let (brk, t) = rows_of(s.head.line);
    let k = brk.partition_point(|x| *x <= s.head.col);
    let start = if k == 0 { 0 } else { brk[k - 1] };
    let goal = s.goal.unwrap_or_else(|| t[start..s.head.col.min(t.len()).max(start)].chars().count());
    // The target line and row.
    let lines = b.line_count();
    let (line, row) = if n > 0 {
        if k < brk.len() {
            (s.head.line, k + 1)
        } else {
            let next = next_shown(f, s.head.line);
            if next >= lines {
                return Sel { anchor: s.anchor, head: b.end(), goal: Some(goal) };
            }
            (next, 0)
        }
    } else if k > 0 {
        (s.head.line, k - 1)
    } else if s.head.line == 0 {
        return Sel { anchor: s.anchor, head: Pos::new(0, 0), goal: Some(goal) };
    } else {
        // The line before (a fold's header when it is hidden): its last row.
        let prev = f.line_of(f.row_of(s.head.line - 1));
        (prev, rows_of(prev).0.len())
    };
    let (brk, t) = rows_of(line);
    let a = if row == 0 { 0 } else { brk[row - 1] };
    let z = brk.get(row).copied().unwrap_or(t.len());
    // The caret's places on the row: each character's start, and on a
    // line's last row its end (a wrapped row's end is the next row's start).
    let mut at: Vec<usize> = t[a..z].char_indices().map(|(i, _)| a + i).collect();
    if row == brk.len() {
        at.push(z);
    }
    let col = at[goal.min(at.len() - 1)];
    Sel { anchor: s.anchor, head: Pos::new(line, col), goal: Some(goal) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaks_after_spaces_else_at_the_width() {
        assert!(wrap_breaks("short", 20).is_empty());
        let t = "aaaa bbbb cccc dddd eeee";
        let b = wrap_breaks(t, 12);
        assert_eq!(b, vec![10, 20], "after the spaces: {b:?}");
        let rows: Vec<&str> = [0].iter().chain(&b).zip(b.iter().chain([&t.len()])).map(|(a, z)| &t[*a..*z]).collect();
        assert_eq!(rows, vec!["aaaa bbbb ", "cccc dddd ", "eeee"]);
        // No space: at the width.
        assert_eq!(wrap_breaks(&"x".repeat(25), 10), vec![10, 20]);
        // Tabs are four columns.
        assert_eq!(wrap_breaks("\t\t\tabcd", 10).len(), 1);
        // Up and Down by rows.
        let text = "first\naaaa bbbb cccc dddd eeee\nlast";
        let b = Buffer::new(text);
        let f = Folds::default();
        let sel = |p: Pos| Sel { anchor: p, head: p, goal: None };
        let down = |s: &Sel| vertical_wrapped(&b, &f, s, 1, 12);
        let up = |s: &Sel| vertical_wrapped(&b, &f, s, -1, 12);
        let s1 = down(&sel(Pos::new(0, 2)));
        assert_eq!(s1.head, Pos::new(1, 2), "row 0 of the wrapped line");
        let s2 = down(&s1);
        assert_eq!(s2.head, Pos::new(1, 12), "its row 1 (\"cccc dddd \"), column 2");
        let s3 = down(&s2);
        assert_eq!(s3.head, Pos::new(1, 22), "its row 2 (\"eeee\")");
        let s4 = down(&s3);
        assert_eq!(s4.head, Pos::new(2, 2), "the next line");
        assert_eq!(up(&s4).head, Pos::new(1, 22));
        assert_eq!(up(&up(&s4)).head, Pos::new(1, 12));
        // A long goal: a wrapped row's last character, the last row's end.
        let far = Sel { goal: Some(11), ..sel(Pos::new(0, 5)) };
        assert_eq!(down(&far).head, Pos::new(1, 9), "row 0's last character");
        let far3 = Sel { goal: Some(11), ..sel(Pos::new(1, 15)) };
        assert_eq!(down(&far3).head, Pos::new(1, 24), "the line's end");
        // Index mapping both ways.
        let t = "héllo wörld again";
        let brk = wrap_breaks(t, 8);
        assert!(!brk.is_empty());
        for col in t.char_indices().map(|(i, _)| i).chain([t.len()]) {
            let (c2, _) = wrapped_index(t, &brk, col);
            assert_eq!(byte_of_wrapped(t, &brk, c2), col, "col {col}");
        }
    }
}
