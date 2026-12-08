//! Positions and URIs. zx-lang counts columns in characters; LSP in the
//! negotiated encoding: UTF-32 (characters, when the client offers it)
//! or UTF-16 (the default). Paths become `file://` URIs and back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use zx_lang::text::Lines;
use zx_lang::{Pos, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enc {
    Utf16,
    Utf32,
}

impl Enc {
    pub fn name(self) -> &'static str {
        match self {
            Enc::Utf16 => "utf-16",
            Enc::Utf32 => "utf-32",
        }
    }

    fn units(self, c: char) -> u32 {
        match self {
            Enc::Utf16 => c.len_utf16() as u32,
            Enc::Utf32 => 1,
        }
    }
}

/// A character column of `line` in the client's units.
pub fn to_client_col(line: &str, ccol: u32, enc: Enc) -> u32 {
    if enc == Enc::Utf32 || line.is_ascii() {
        return ccol;
    }
    line.chars().take(ccol as usize).map(|c| enc.units(c)).sum()
}

/// A client column of `line` as a character column (clamped to the line).
pub fn from_client_col(line: &str, col: u32, enc: Enc) -> u32 {
    if line.is_ascii() {
        return col.min(line.len() as u32);
    }
    let (mut units, mut chars) = (0u32, 0u32);
    for c in line.chars() {
        if units >= col {
            break;
        }
        units += enc.units(c);
        chars += 1;
    }
    chars
}

/// The byte offset of a client position in `text` (incremental
/// `didChange`): past the end of a line is its end, past the last line the
/// text's end.
pub fn offset(text: &str, line: u32, col: u32, enc: Enc) -> usize {
    let b = text.as_bytes();
    let mut start = 0;
    for _ in 0..line {
        match b[start..].iter().position(|&c| c == b'\n') {
            Some(i) => start += i + 1,
            None => return text.len(),
        }
    }
    let end = b[start..].iter().position(|&c| c == b'\n').map_or(text.len(), |i| start + i);
    let lt = text[start..end].trim_end_matches('\r');
    let mut units = 0u32;
    for (i, ch) in lt.char_indices() {
        if units >= col {
            return start + i;
        }
        units += enc.units(ch);
    }
    start + lt.len()
}

/// Reads a project file's text.
type TextOf<'a> = Box<dyn Fn(&str) -> Option<String> + 'a>;

/// The texts of a response's files, with their line tables, for turning
/// zx-lang spans into LSP ranges.
pub struct Views<'a> {
    pub enc: Enc,
    text_of: TextOf<'a>,
    map: HashMap<String, (String, Lines)>,
}

impl<'a> Views<'a> {
    pub fn new(enc: Enc, text_of: impl Fn(&str) -> Option<String> + 'a) -> Views<'a> {
        Views { enc, text_of: Box::new(text_of), map: HashMap::new() }
    }

    fn view(&mut self, path: &str) -> &(String, Lines) {
        if !self.map.contains_key(path) {
            let t = (self.text_of)(path).unwrap_or_default();
            let l = Lines::new(&t);
            self.map.insert(path.to_string(), (t, l));
        }
        &self.map[path]
    }

    pub fn line(&mut self, path: &str, line: u32) -> String {
        let (t, l) = self.view(path);
        l.line(t, line as usize).to_string()
    }

    pub fn line_count(&mut self, path: &str) -> u32 {
        let (_, l) = self.view(path);
        l.count() as u32
    }

    pub fn pos(&mut self, path: &str, p: Pos) -> Value {
        let enc = self.enc;
        let (t, l) = self.view(path);
        json!({ "line": p.line, "character": to_client_col(l.line(t, p.line as usize), p.col, enc) })
    }

    pub fn range(&mut self, path: &str, s: &Span) -> Value {
        json!({ "start": self.pos(path, s.start), "end": self.pos(path, s.end) })
    }

    /// An LSP position (`{line, character}`) as a zx-lang position.
    pub fn zpos(&mut self, path: &str, v: &Value) -> Pos {
        let line = v.get("line").and_then(Value::as_u64).unwrap_or(0) as u32;
        let col = v.get("character").and_then(Value::as_u64).unwrap_or(0) as u32;
        let enc = self.enc;
        let (t, l) = self.view(path);
        Pos { line, col: from_client_col(l.line(t, line as usize), col, enc) }
    }

    /// A byte offset of the text as a client column count (signature
    /// labels' parameter ranges).
    pub fn str_units(s: &str, enc: Enc) -> u32 {
        s.chars().map(|c| enc.units(c)).sum()
    }
}

// ------------------------------------------------------------ URIs

pub fn path_to_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        out.push('/');
    }
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A `file:` URI's path (`None` for other schemes: `untitled:`, ...).
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let mut bytes = Vec::with_capacity(rest.len());
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            bytes.push(v);
            i += 3;
            continue;
        }
        bytes.push(b[i]);
        i += 1;
    }
    let s = String::from_utf8_lossy(&bytes).into_owned();
    // `file:///C:/x` on Windows.
    let s = if s.len() > 2 && s.as_bytes()[0] == b'/' && s.as_bytes()[2] == b':' && cfg!(windows) { s[1..].to_string() } else { s };
    Some(PathBuf::from(s))
}

/// `path` relative to `root`, with `..` for a sibling folder (the Kit),
/// as the studio's Editor names it (`ui/code/lang.rs`).
pub fn relative(root: &Path, path: &Path) -> Option<String> {
    let clean = |p: &Path| -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for c in p.components() {
            match c {
                std::path::Component::ParentDir => {
                    v.pop();
                }
                std::path::Component::CurDir => {}
                std::path::Component::Normal(s) => v.push(s.to_string_lossy().into_owned()),
                std::path::Component::RootDir | std::path::Component::Prefix(_) => v.push(String::from("/")),
            }
        }
        v
    };
    let (r, p) = (clean(root), clean(path));
    let common = r.iter().zip(&p).take_while(|(a, b)| a == b).count();
    if common == 0 && !r.is_empty() {
        return None;
    }
    let mut out: Vec<String> = std::iter::repeat_n("..".to_string(), r.len() - common).collect();
    out.extend(p[common..].iter().cloned());
    Some(out.join("/"))
}

/// A project path back to a file path.
pub fn absolute(root: &Path, rel: &str) -> PathBuf {
    let mut out = root.to_path_buf();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_in_both_encodings() {
        let l = "ld a,'é' ; 😀 x";
        // 😀 is one char, two UTF-16 units.
        let x = l.chars().position(|c| c == 'x').unwrap() as u32;
        assert_eq!(to_client_col(l, x, Enc::Utf32), x);
        assert_eq!(to_client_col(l, x, Enc::Utf16), x + 1);
        assert_eq!(from_client_col(l, x + 1, Enc::Utf16), x);
        assert_eq!(from_client_col(l, x, Enc::Utf32), x);
        let text = format!("a\r\n{l}\nlast");
        let off = offset(&text, 1, x + 1, Enc::Utf16);
        assert_eq!(&text[off..off + 1], "x");
        assert_eq!(offset(&text, 0, 99, Enc::Utf16), 1);
        assert_eq!(offset(&text, 9, 0, Enc::Utf16), text.len());
    }

    #[test]
    fn uris() {
        let p = Path::new("/tmp/a b/c#d.asm");
        let u = path_to_uri(p);
        assert_eq!(u, "file:///tmp/a%20b/c%23d.asm");
        assert_eq!(uri_to_path(&u).unwrap(), p);
        assert_eq!(uri_to_path("untitled:Untitled-1"), None);
        assert_eq!(relative(Path::new("/g/glimmerwood2"), Path::new("/g/kit/sprites.asm")).as_deref(), Some("../kit/sprites.asm"));
        assert_eq!(absolute(Path::new("/g/glimmerwood2"), "../kit/sprites.asm"), PathBuf::from("/g/kit/sprites.asm"));
    }
}
