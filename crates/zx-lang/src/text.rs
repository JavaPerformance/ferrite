//! Positions: the editor's (line, column in characters) and byte offsets.

use crate::{Pos, Span};

/// Where each line starts in a text (byte offsets).
#[derive(Clone, Debug, Default)]
pub struct Lines {
    starts: Vec<usize>,
    len: usize,
}

impl Lines {
    pub fn new(text: &str) -> Lines {
        let mut starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        Lines { starts, len: text.len() }
    }

    pub fn count(&self) -> usize {
        self.starts.len()
    }

    /// Line `line` (0-based) without its newline.
    pub fn line<'a>(&self, text: &'a str, line: usize) -> &'a str {
        let Some(&s) = self.starts.get(line) else { return "" };
        let e = self.starts.get(line + 1).map_or(self.len, |e| e - 1);
        text.get(s..e.max(s)).unwrap_or("").trim_end_matches('\r')
    }

    /// The byte offset of (line, byte column), clamped to the text.
    pub fn offset(&self, line: usize, bcol: usize) -> usize {
        let s = self.starts.get(line).copied().unwrap_or(self.len);
        (s + bcol).min(self.len)
    }

    /// The byte offset of an editor position (column in characters).
    pub fn offset_of(&self, text: &str, p: Pos) -> usize {
        let l = self.line(text, p.line as usize);
        let s = self.starts.get(p.line as usize).copied().unwrap_or(self.len);
        let b = l.char_indices().nth(p.col as usize).map_or(l.len(), |(i, _)| i);
        (s + b).min(self.len)
    }

    /// The editor position (line, column in characters) of a byte offset.
    pub fn pos_of(&self, text: &str, off: usize) -> Pos {
        let off = off.min(self.len);
        let line = match self.starts.binary_search(&off) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let s = self.starts[line];
        let col = text.get(s..off).map_or(0, |t| t.chars().count());
        Pos { line: line as u32, col: col as u32 }
    }

    /// A span of `len` bytes at (line, byte column).
    pub fn span(&self, text: &str, line: usize, bcol: usize, len: usize) -> Span {
        let a = self.offset(line, bcol);
        let b = (a + len).min(self.len);
        Span { start: self.pos_of(text, a), end: self.pos_of(text, b), start_offset: a, end_offset: b }
    }
}

/// A fast hash of a text (cache keys).
pub fn hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The identifier around byte offset `off` (C/BASIC rules; `extra`
/// bytes also count, e.g. `.` for asm, `$` for BASIC): (start, end).
pub fn word_at(text: &str, off: usize, extra: &[u8]) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    let ok = |c: u8| is_ident_byte(c) || extra.contains(&c);
    let mut s = off.min(b.len());
    while s > 0 && ok(b[s - 1]) {
        s -= 1;
    }
    let mut e = off.min(b.len());
    while e < b.len() && ok(b[e]) {
        e += 1;
    }
    (e > s).then_some((s, e))
}

/// The comment block right above line `line` (0-based): `//` or `/* */`
/// (C), `;` (asm), `'` or REM (BASIC), without the markers; `;@` contract
/// lines left out.
pub fn doc_above(text: &str, lines: &Lines, line: usize) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut l = line;
    let mut in_block = false;
    while l > 0 {
        l -= 1;
        let t = lines.line(text, l).trim();
        if in_block {
            let s = t.trim_start_matches("/*").trim_start_matches('*').trim();
            if !s.is_empty() {
                out.push(s.to_string());
            }
            if t.starts_with("/*") {
                in_block = false;
            }
            continue;
        }
        if t.ends_with("*/") {
            let inner = t.trim_end_matches("*/");
            if let Some(i) = inner.find("/*") {
                out.push(inner[i + 2..].trim().to_string());
                if i > 0 {
                    break;
                }
                continue;
            }
            let s = inner.trim_start_matches('*').trim();
            if !s.is_empty() {
                out.push(s.to_string());
            }
            in_block = true;
            continue;
        }
        if let Some(c) = t.strip_prefix("//") {
            out.push(c.trim().to_string());
        } else if let Some(c) = t.strip_prefix(';') {
            if c.starts_with('@') {
                continue;
            }
            let c = c.trim_start_matches(';').trim();
            if c.chars().all(|ch| ch == '-' || ch == '=' || ch == '*') {
                if out.is_empty() {
                    continue;
                }
                break;
            }
            out.push(c.to_string());
        } else if let Some(c) = t.strip_prefix('\'') {
            out.push(c.trim().to_string());
        } else if t.len() >= 3 && t[..3].eq_ignore_ascii_case("rem") {
            out.push(t[3..].trim().to_string());
        } else {
            break;
        }
    }
    out.reverse();
    while out.first().is_some_and(|s| s.is_empty()) {
        out.remove(0);
    }
    let s = out.join("\n").trim().to_string();
    (!s.is_empty()).then_some(s)
}
