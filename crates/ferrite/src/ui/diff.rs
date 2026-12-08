//! Line diffs for proposals (UX.md §12.12): what an AI change does to a
//! text file, as a unified diff with a few lines of context. Lines carry a
//! `+` or `-` as well as their colour (never colour alone).

/// One line of a diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Same(String),
    Added(String),
    Removed(String),
    /// Unchanged lines left out (how many).
    Skipped(usize),
}

/// The diff of two texts, and its counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diff {
    pub lines: Vec<Line>,
    pub added: usize,
    pub removed: usize,
    /// Too big to compare line by line: everything is shown as replaced.
    pub whole: bool,
}

/// The most cells of the comparison table (lines before × lines after).
const MAX_CELLS: usize = 4_000_000;

/// A unified diff of `before` and `after` with `context` unchanged lines
/// around each change.
pub fn diff(before: &str, after: &str, context: usize) -> Diff {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    // Common head and tail first (most edits are small).
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (am, bm) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut ops: Vec<Line> = a[..head].iter().map(|l| Line::Same(l.to_string())).collect();
    let whole = am.len().saturating_mul(bm.len()) > MAX_CELLS;
    if whole {
        ops.extend(am.iter().map(|l| Line::Removed(l.to_string())));
        ops.extend(bm.iter().map(|l| Line::Added(l.to_string())));
    } else {
        // Longest common subsequence, from the end.
        let (n, m) = (am.len(), bm.len());
        let mut t = vec![0u32; (n + 1) * (m + 1)];
        let at = |i: usize, j: usize| i * (m + 1) + j;
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                t[at(i, j)] = if am[i] == bm[j] { t[at(i + 1, j + 1)] + 1 } else { t[at(i + 1, j)].max(t[at(i, j + 1)]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && am[i] == bm[j] {
                ops.push(Line::Same(am[i].to_string()));
                i += 1;
                j += 1;
            } else if i < n && (j == m || t[at(i + 1, j)] >= t[at(i, j + 1)]) {
                // Removed lines before the added ones that replace them.
                ops.push(Line::Removed(am[i].to_string()));
                i += 1;
            } else {
                ops.push(Line::Added(bm[j].to_string()));
                j += 1;
            }
        }
    }
    ops.extend(a[a.len() - tail..].iter().map(|l| Line::Same(l.to_string())));
    let added = ops.iter().filter(|l| matches!(l, Line::Added(_))).count();
    let removed = ops.iter().filter(|l| matches!(l, Line::Removed(_))).count();
    // Keep `context` lines around the changes (and a lone line between:
    // "1 unchanged line" would take as much room as the line).
    let mut keep = vec![false; ops.len()];
    for (i, l) in ops.iter().enumerate() {
        if !matches!(l, Line::Same(_)) {
            keep[i.saturating_sub(context)..(i + context + 1).min(ops.len())].fill(true);
        }
    }
    for i in 0..keep.len() {
        let alone = !keep[i] && (i == 0 || keep[i - 1]) && (i + 1 == keep.len() || keep[i + 1]);
        if alone && keep.len() > 1 {
            keep[i] = true;
        }
    }
    let mut lines = Vec::new();
    let mut skipped = 0;
    for (i, l) in ops.into_iter().enumerate() {
        if !keep[i] {
            skipped += 1;
            continue;
        }
        if skipped > 0 {
            lines.push(Line::Skipped(skipped));
            skipped = 0;
        }
        lines.push(l);
    }
    if skipped > 0 {
        lines.push(Line::Skipped(skipped));
    }
    Diff { lines, added, removed, whole }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_edit_with_context() {
        let before = "a\nb\nc\nd\ne\nf\ng\n";
        let after = "a\nb\nc\nD\ne\nf\ng\nh\n";
        // (a lone unchanged line between two changes is shown, f)
        let d = diff(before, after, 1);
        assert_eq!((d.added, d.removed, d.whole), (2, 1, false));
        assert_eq!(
            d.lines,
            vec![
                Line::Skipped(2),
                Line::Same("c".into()),
                Line::Removed("d".into()),
                Line::Added("D".into()),
                Line::Same("e".into()),
                Line::Same("f".into()),
                Line::Same("g".into()),
                Line::Added("h".into()),
            ]
        );
    }

    #[test]
    fn new_file_is_all_added() {
        let d = diff("", "x\ny\n", 3);
        assert_eq!((d.added, d.removed), (2, 0));
        assert_eq!(diff("same\n", "same\n", 3).lines, vec![Line::Skipped(1)]);
    }
}
