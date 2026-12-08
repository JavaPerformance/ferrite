//! The Editor's navigation (U7.0): the project's files for quick open
//! (Ctrl+P), fuzzy matching, find in files (Ctrl+Shift+F) and the symbols
//! of one file (Ctrl+Shift+O). Pure functions: the Editor draws them.

use std::path::{Path, PathBuf};

use super::Lang;
use crate::ui::code::find::Matcher;

/// Scan at most this many entries (as the project's Files tree).
const MAX_ENTRIES: usize = 5000;
const MAX_DEPTH: usize = 8;
/// Find in files reads files up to this size.
const MAX_FILE: u64 = 2 << 20;

/// The project's text files (sources, notes, settings) under `root`,
/// sorted; hidden entries, links and build folders left out.
pub fn project_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut budget = MAX_ENTRIES;
    walk(root, 0, &mut budget, &mut out);
    out.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    out
}

fn walk(dir: &Path, depth: usize, budget: &mut usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if *budget == 0 {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "target" {
            continue;
        }
        // file_type() does not follow symbolic links: links are skipped.
        let Ok(ft) = e.file_type() else { continue };
        *budget -= 1;
        if ft.is_dir() {
            if depth < MAX_DEPTH {
                walk(&e.path(), depth + 1, budget, out);
            }
        } else if ft.is_file() && crate::ui::project_files::is_text(&name) {
            out.push(e.path());
        }
    }
}

/// A file Ctrl+P can open.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub path: PathBuf,
    /// As shown: relative to the project, else the whole path.
    pub shown: String,
    /// A recent file outside the project.
    pub recent: bool,
}

/// The candidates: the project's files, then the recent files that are
/// not in it.
pub fn candidates(root: Option<&Path>, files: &[PathBuf], recent: &[PathBuf]) -> Vec<Candidate> {
    let rel = |p: &Path| match root.and_then(|r| p.strip_prefix(r).ok()) {
        Some(r) => r.to_string_lossy().replace('\\', "/"),
        None => p.display().to_string(),
    };
    let mut v: Vec<Candidate> = files.iter().map(|p| Candidate { path: p.clone(), shown: rel(p), recent: false }).collect();
    for p in recent {
        if !v.iter().any(|c| super::same_file(&c.path, p)) {
            v.push(Candidate { path: p.clone(), shown: rel(p), recent: true });
        }
    }
    v
}

/// How well `query` matches a path: the palette's fuzzy score over the
/// whole path, with a bonus when the file's own name matches (so `mainc`
/// finds `main.c` before `kit/maths.c`).
pub fn path_score(query: &str, shown: &str) -> Option<i32> {
    let whole = crate::ui::palette::score(query, shown)?;
    let name = shown.rsplit('/').next().unwrap_or(shown);
    let bonus = crate::ui::palette::score(query, name).map_or(0, |s| 20 + s);
    let exact = name.to_lowercase().starts_with(&query.trim().to_lowercase()) as i32 * 30;
    Some(whole + bonus + exact)
}

/// Indices of the candidates matching `query`, best first (all of them,
/// in order, for an empty query).
pub fn quick_matches(cands: &[Candidate], query: &str) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..cands.len()).collect();
    }
    let mut v: Vec<(i32, usize)> =
        cands.iter().enumerate().filter_map(|(i, c)| path_score(query, &c.shown).map(|s| (s, i))).collect();
    v.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| cands[a.1].recent.cmp(&cands[b.1].recent))
            .then_with(|| cands[a.1].shown.len().cmp(&cands[b.1].shown.len()))
    });
    v.into_iter().map(|(_, i)| i).collect()
}

/// One match of find in files.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    /// 1-based.
    pub line: usize,
    /// The match: bytes in the line.
    pub start: usize,
    pub end: usize,
    /// The line (trimmed, shortened).
    pub text: String,
}

/// The matches of `m` in one text (by line).
pub fn find_in_text_with(path: &Path, text: &str, m: &Matcher, max: usize, out: &mut Vec<Hit>) {
    if matches!(m, Matcher::None) {
        return;
    }
    for (i, line) in text.lines().enumerate() {
        for (a, b) in m.find(line, max.saturating_sub(out.len()).max(1)) {
            if out.len() >= max {
                return;
            }
            let lead = line.len() - line.trim_start().len();
            let mut shown: String = line.trim().chars().take(160).collect();
            if line.trim().chars().count() > 160 {
                shown.push('…');
            }
            out.push(Hit {
                path: path.to_path_buf(),
                line: i + 1,
                start: a.saturating_sub(lead),
                end: b.saturating_sub(lead),
                text: shown,
            });
        }
    }
}

/// The text of a file: the open tab's (unsaved) text, else the file's
/// (not too large).
fn text_of(p: &Path, open: &dyn Fn(&Path) -> Option<String>) -> Option<String> {
    match open(p) {
        Some(t) => Some(t),
        None => {
            if std::fs::metadata(p).map(|m| m.len()).unwrap_or(u64::MAX) > MAX_FILE {
                return None;
            }
            std::fs::read_to_string(p).ok()
        }
    }
}

/// Find `needle` in `files`; `open` gives the text of a file open in the
/// Editor (its unsaved text), else the file is read. True when stopped at
/// `max` matches.
#[cfg(test)]
pub fn find_in_files(
    files: &[PathBuf],
    open: &dyn Fn(&Path) -> Option<String>,
    needle: &str,
    max: usize,
) -> (Vec<Hit>, bool) {
    match Matcher::new(needle, crate::ui::code::find::FindOpts::default()) {
        Ok(m) => find_in_files_with(files, open, &m, max),
        Err(_) => (Vec::new(), false),
    }
}

/// [`find_in_files`] with the find bar's options.
pub fn find_in_files_with(files: &[PathBuf], open: &dyn Fn(&Path) -> Option<String>, m: &Matcher, max: usize) -> (Vec<Hit>, bool) {
    let mut out = Vec::new();
    for p in files {
        let Some(text) = text_of(p, open) else { continue };
        find_in_text_with(p, &text, m, max, &mut out);
        if out.len() >= max {
            return (out, true);
        }
    }
    (out, false)
}

/// One replacement of replace in files: where, the line before and after,
/// and whether it is to be made.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// 1-based.
    pub line: usize,
    /// The match: bytes in the whole text.
    pub start: usize,
    pub end: usize,
    /// The match in the line (bytes) and the text it becomes.
    pub col: usize,
    pub old: String,
    pub new: String,
    /// The whole line.
    pub text: String,
    pub on: bool,
}

/// A file's replacements.
#[derive(Clone, Debug, PartialEq)]
pub struct FileChanges {
    pub path: PathBuf,
    pub changes: Vec<Change>,
}

impl FileChanges {
    pub fn on(&self) -> usize {
        self.changes.iter().filter(|c| c.on).count()
    }
}

/// What replacing `m` with `with` in `files` would change (the preview of
/// replace in files), every change on. True when stopped at `max`.
pub fn replace_preview(
    files: &[PathBuf],
    open: &dyn Fn(&Path) -> Option<String>,
    m: &Matcher,
    with: &str,
    max: usize,
) -> (Vec<FileChanges>, bool) {
    let mut out = Vec::new();
    let mut n = 0;
    for p in files {
        let Some(text) = text_of(p, open) else { continue };
        let found = m.find(&text, max - n);
        if found.is_empty() {
            continue;
        }
        let mut changes = Vec::with_capacity(found.len());
        for (a, b) in found {
            let ls = text[..a].rfind('\n').map_or(0, |i| i + 1);
            let le = text[b..].find('\n').map_or(text.len(), |i| b + i);
            changes.push(Change {
                line: text[..a].matches('\n').count() + 1,
                start: a,
                end: b,
                col: a - ls,
                old: text[a..b].to_string(),
                new: m.replacement(&text, a, b, with),
                text: text[ls..le].to_string(),
                on: true,
            });
        }
        n += changes.len();
        out.push(FileChanges { path: p.clone(), changes });
        if n >= max {
            return (out, true);
        }
    }
    (out, false)
}

/// A place Ctrl+Shift+O goes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    /// "label", "local", "constant", "function", "struct", "macro",
    /// "sub", "line".
    pub kind: &'static str,
    /// 1-based.
    pub line: usize,
}

/// The symbols of a text in `lang`.
pub fn symbols(text: &str, lang: Lang) -> Vec<Symbol> {
    match lang {
        Lang::Asm => asm_symbols(text),
        Lang::C => c_symbols(text),
        Lang::Basic => basic_symbols(text),
        Lang::Text => text_symbols(text),
    }
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'@' | b'$')
}

/// Labels (a name followed by `:`, or any name in column 0 that is not an
/// instruction or directive), locals (`.name`, as `parent.name`) and
/// constants (`NAME EQU ...`).
fn asm_symbols(text: &str) -> Vec<Symbol> {
    let mut out = Vec::new();
    let mut parent = String::new();
    for (i, line) in text.lines().enumerate() {
        let b = line.as_bytes();
        let lead = b.iter().take_while(|c| c.is_ascii_whitespace()).count();
        let mut j = lead;
        while j < b.len() && is_ident(b[j]) {
            j += 1;
        }
        if j == lead || b[lead].is_ascii_digit() {
            continue;
        }
        let word = &line[lead..j];
        let upper = word.to_ascii_uppercase();
        let colon = b.get(j) == Some(&b':');
        let keyword = super::MNEMONICS.contains(&upper.as_str()) || super::DIRECTIVES.contains(&upper.trim_start_matches('.'));
        if !(colon || (lead == 0 && !keyword)) {
            continue;
        }
        let rest = line[j + colon as usize..].trim_start().to_ascii_uppercase();
        let equ = rest.starts_with("EQU") || rest.starts_with("DEFL") || rest.starts_with('=');
        if let Some(local) = word.strip_prefix('.') {
            let name = if parent.is_empty() { word.to_string() } else { format!("{parent}.{local}") };
            out.push(Symbol { name, kind: "local", line: i + 1 });
        } else {
            if !equ {
                parent = word.to_string();
            }
            out.push(Symbol { name: word.to_string(), kind: if equ { "constant" } else { "label" }, line: i + 1 });
        }
    }
    out
}

/// Top-level functions (a name and `(` before a `{` at file level),
/// structs, unions and enums with a name, and `#define`s.
fn c_symbols(text: &str) -> Vec<Symbol> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let line_at = |i: usize| text[..i].matches('\n').count() + 1;
    let mut depth = 0usize;
    // Where the current file-level declaration started.
    let mut head = 0usize;
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        let c = b[i];
        if line_start && depth == 0 {
            let t = text[i..].trim_start_matches([' ', '\t']);
            if let Some(d) = t.strip_prefix('#') {
                let d = d.trim_start();
                if let Some(rest) = d.strip_prefix("define") {
                    let name: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if !name.is_empty() {
                        out.push(Symbol { name, kind: "macro", line: line_at(i) });
                    }
                }
                // Skip the directive (with its continuation lines).
                while i < b.len() && !(b[i] == b'\n' && (i == 0 || b[i - 1] != b'\\')) {
                    i += 1;
                }
                head = i;
                continue;
            }
        }
        line_start = c == b'\n';
        match c {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let blank = text[head.min(i)..i].trim().is_empty();
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                if depth == 0 && blank {
                    // A comment before a declaration is not part of it.
                    head = i;
                }
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let blank = text[head.min(i)..i].trim().is_empty();
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
                if depth == 0 && blank {
                    head = i;
                }
                continue;
            }
            b'"' | b'\'' => {
                let q = c;
                i += 1;
                while i < b.len() && b[i] != q && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
                continue;
            }
            b'{' => {
                if depth == 0 {
                    c_head(&text[head..i], head, &mut out, &line_at);
                }
                depth += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    head = i + 1;
                }
            }
            b';' if depth == 0 => head = i + 1,
            _ => {}
        }
        i += 1;
    }
    out
}

/// A file-level declaration before `{`: a function definition, or a
/// named struct / union / enum.
fn c_head(h: &str, at: usize, out: &mut Vec<Symbol>, line_at: &dyn Fn(usize) -> usize) {
    // Without comments' text: a comment before the head is skipped by the
    // scanner, so `h` starts after it at worst with blanks.
    let words: Vec<(usize, &str)> = h
        .char_indices()
        .filter(|(i, c)| (c.is_ascii_alphanumeric() || *c == '_') && (*i == 0 || !is_c_ident(h.as_bytes()[i - 1])))
        .map(|(i, _)| {
            let end = h[i..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(h.len(), |e| i + e);
            (i, &h[i..end])
        })
        .collect();
    if words.iter().any(|(_, w)| *w == "typedef") || h.contains('=') {
        return;
    }
    if let Some(p) = h.find('(') {
        // The name just before the first parenthesis.
        let before = h[..p].trim_end();
        let start = before.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |s| s + 1);
        let name = &before[start..];
        if !name.is_empty() && !name.as_bytes()[0].is_ascii_digit() && !matches!(name, "if" | "while" | "for" | "switch") {
            out.push(Symbol { name: name.to_string(), kind: "function", line: line_at(at + start) });
        }
        return;
    }
    for (k, (_, w)) in words.iter().enumerate() {
        if matches!(*w, "struct" | "union" | "enum")
            && let Some((i, name)) = words.get(k + 1)
        {
            out.push(Symbol { name: format!("{w} {name}"), kind: "struct", line: line_at(at + i) });
            return;
        }
    }
}

fn is_c_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Labels (`name:` at the start of a line), SUB and FUNCTION, and the
/// numbered lines that a GO TO or GO SUB goes to.
fn basic_symbols(text: &str) -> Vec<Symbol> {
    let mut out = Vec::new();
    let upper = text.to_ascii_uppercase();
    // Line numbers jumped to.
    let mut targets = std::collections::HashSet::new();
    for kw in ["GOTO", "GO TO", "GOSUB", "GO SUB"] {
        let mut at = 0;
        while let Some(i) = upper[at..].find(kw) {
            let rest = upper[at + i + kw.len()..].trim_start();
            let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = n.parse::<u32>() {
                targets.insert(n);
            }
            at += i + kw.len();
        }
    }
    for (i, line) in text.lines().enumerate() {
        let t = line.trim_start();
        let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
        let t = t[digits.len()..].trim_start();
        if let Ok(n) = digits.parse::<u32>()
            && targets.contains(&n)
        {
            out.push(Symbol { name: format!("line {n}"), kind: "line", line: i + 1 });
        }
        let u = t.to_ascii_uppercase();
        let word = |s: &str| -> String { s.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$').collect() };
        let mut proc = None;
        for (kw, kind) in [("SUB ", "sub"), ("FUNCTION ", "function")] {
            let u2 = u.trim_start_matches("FASTCALL ").trim_start_matches("STDCALL ");
            let off = u.len() - u2.len();
            if u2.starts_with(kw) && !u.starts_with("END") && !u.starts_with("DECLARE") && !u.starts_with("EXIT") {
                let rest = &t[off + kw.len()..];
                let rest = rest.trim_start();
                let rest = rest.strip_prefix("FASTCALL ").or(rest.strip_prefix("fastcall ")).unwrap_or(rest);
                proc = Some((word(rest), kind));
            }
        }
        if let Some((name, kind)) = proc {
            if !name.is_empty() {
                out.push(Symbol { name, kind, line: i + 1 });
            }
            continue;
        }
        let name = word(t);
        if !name.is_empty()
            && !name.as_bytes()[0].is_ascii_digit()
            && t[name.len()..].starts_with(':')
            && zxc::zxc_basic::lex::keyword(name.trim_end_matches('$')).is_none()
        {
            out.push(Symbol { name, kind: "label", line: i + 1 });
        }
    }
    out
}

/// Markdown headings (notes, READMEs).
fn text_symbols(text: &str) -> Vec<Symbol> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.starts_with('#') || l.starts_with('['))
        .map(|(i, l)| Symbol { name: l.trim().to_string(), kind: "heading", line: i + 1 })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asm_symbol_list() {
        let s = symbols(super::super::EXAMPLE, Lang::Asm);
        let names: Vec<(&str, &str)> = s.iter().map(|s| (s.name.as_str(), s.kind)).collect();
        assert_eq!(
            names,
            [("start", "label"), ("start.print", "local"), ("start.border", "local"), ("start.cycle", "local"), ("message", "label")]
        );
        assert_eq!(s[0].line, 7);
        let s = symbols("SCREEN EQU $4000\nmain\n    ld a,1\nloop: jr loop\n  nop\n", Lang::Asm);
        let names: Vec<(&str, &str, usize)> = s.iter().map(|s| (s.name.as_str(), s.kind, s.line)).collect();
        assert_eq!(names, [("SCREEN", "constant", 1), ("main", "label", 2), ("loop", "label", 4)]);
    }

    #[test]
    fn c_symbol_list() {
        let src = "#include \"kit.h\"\n#define SPEED 3\n/* a { brace */\nstruct ship { int x; };\n\
                   static int score = 0;\nint add(int a, int b);\nvoid draw(void)\n{\n    if (x) { y(); }\n}\n\
                   // void fake(void) {\nint main(void) {\n    char *s = \"}{\";\n    return add(1, 2);\n}\n";
        let s = symbols(src, Lang::C);
        let names: Vec<(&str, &str, usize)> = s.iter().map(|s| (s.name.as_str(), s.kind, s.line)).collect();
        assert_eq!(names, [("SPEED", "macro", 2), ("struct ship", "struct", 4), ("draw", "function", 7), ("main", "function", 12)]);
    }

    #[test]
    fn basic_symbol_list() {
        let src = "10 GO SUB 100\n20 GOTO 10\n100 PRINT \"x\": RETURN\nstart: PRINT 1\nSUB FASTCALL plot(x AS UByte)\nEND SUB\n\
                   FUNCTION add(a AS UByte) AS UByte\n  RETURN a\nEND FUNCTION\nDECLARE FUNCTION later() AS UByte\n";
        let s = symbols(src, Lang::Basic);
        let names: Vec<(&str, &str, usize)> = s.iter().map(|s| (s.name.as_str(), s.kind, s.line)).collect();
        assert_eq!(
            names,
            [("line 10", "line", 1), ("line 100", "line", 3), ("start", "label", 4), ("plot", "sub", 5), ("add", "function", 7)]
        );
    }

    #[test]
    fn quick_open_matching() {
        let root = Path::new("/p");
        let files: Vec<PathBuf> =
            ["/p/kit/maths.c", "/p/main.c", "/p/kit/kit.h", "/p/gen/sprites.asm", "/p/README.md"].iter().map(PathBuf::from).collect();
        let recent = vec![PathBuf::from("/elsewhere/notes.txt"), PathBuf::from("/p/main.c")];
        let c = candidates(Some(root), &files, &recent);
        assert_eq!(c.len(), 6, "a recent file in the project is listed once");
        assert_eq!(c[5].shown, "/elsewhere/notes.txt");
        assert!(c[5].recent);
        let shown = |q: &str| quick_matches(&c, q).into_iter().map(|i| c[i].shown.clone()).collect::<Vec<_>>();
        assert_eq!(shown("main")[0], "main.c");
        assert_eq!(shown("mainc")[0], "main.c");
        assert_eq!(shown("mat")[0], "kit/maths.c");
        assert_eq!(shown("spr")[0], "gen/sprites.asm");
        assert_eq!(shown("notes")[0], "/elsewhere/notes.txt");
        assert!(shown("zzz").is_empty());
        assert_eq!(shown("").len(), 6, "everything, in order, for no query");
        assert_eq!(shown("")[0], "kit/maths.c");
    }

    #[test]
    fn find_in_files_uses_open_text() {
        let d = std::env::temp_dir().join(format!("ferrite-fif-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("kit")).unwrap();
        std::fs::write(d.join("main.asm"), "  call Draw\n  ret\n").unwrap();
        std::fs::write(d.join("kit/draw.asm"), "draw:\n  ret ; DRAW it\n").unwrap();
        std::fs::write(d.join("tile.png"), "draw").unwrap();
        std::fs::create_dir_all(d.join(".ferrite")).unwrap();
        std::fs::write(d.join(".ferrite/x.asm"), "draw").unwrap();
        let files = project_files(&d);
        assert_eq!(files, [d.join("kit/draw.asm"), d.join("main.asm")], "text files only, hidden left out");
        // main.asm is open with unsaved text: that is what is searched.
        let open = |p: &Path| (p.ends_with("main.asm")).then(|| "draw\ndraw\n".to_string());
        let (hits, more) = find_in_files(&files, &open, "draw", 100);
        assert!(!more);
        let at: Vec<(String, usize, usize)> = hits
            .iter()
            .map(|h| (h.path.file_name().unwrap().to_string_lossy().into_owned(), h.line, h.start))
            .collect();
        assert_eq!(at, [("draw.asm".into(), 1, 0), ("draw.asm".into(), 2, 6), ("main.asm".into(), 1, 0), ("main.asm".into(), 2, 0)]);
        assert_eq!(hits[1].text, "ret ; DRAW it");
        let (hits, more) = find_in_files(&files, &|_| None, "draw", 2);
        assert!(more && hits.len() == 2, "stops at the limit");
        let (hits, _) = find_in_files(&files, &|_| None, "call draw", 100);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].start, hits[0].end), (0, 9), "the match within the trimmed line");
        let _ = std::fs::remove_dir_all(&d);
    }
}
