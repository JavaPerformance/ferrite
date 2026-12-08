//! The C preprocessor: tokenising (line splicing, comments), directives
//! (#include, #define object- and function-like with # ## and
//! __VA_ARGS__, #undef, #if/#ifdef/#ifndef/#elif/#else/#endif, #error,
//! #warning, #pragma, #line) and macro expansion with hide sets (Prosser's
//! algorithm), so `#define f(x) f(x)` and friends terminate as the
//! standard says.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::Diagnostic;

/// A source position: file index (into the preprocessor's file table),
/// 1-based line and column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub file: u32,
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ident,
    Num,
    Char,
    Str,
    Punct,
    /// A placeholder produced by ## with an empty argument.
    Placemarker,
}

#[derive(Clone, Debug)]
pub struct PTok {
    pub kind: Kind,
    pub text: String,
    pub pos: Pos,
    /// Preceded by white space (for # stringification).
    pub space: bool,
    /// Macros that must not expand this token again.
    pub hide: Vec<u32>,
}

impl PTok {
    fn is(&self, s: &str) -> bool {
        self.kind == Kind::Punct && self.text == s
    }
}

const PUNCTS: [&str; 48] = [
    "...", "<<=", ">>=", "->", "++", "--", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "*=", "/=", "%=", "+=", "-=",
    "&=", "^=", "|=", "##", "[", "]", "(", ")", "{", "}", ".", "&", "*", "+", "-", "~", "!", "/", "%", "<", ">", "^",
    "|", "?", ":", ";", "=", ",", "#",
];

/// Tokenise a file into logical lines.
pub fn lex(text: &str, file: u32, errs: &mut Vec<Diagnostic>, path: &str) -> Vec<Vec<PTok>> {
    // Splice lines: keep the original position of every byte.
    let raw = text.as_bytes();
    let mut b: Vec<u8> = Vec::with_capacity(raw.len());
    let mut pos: Vec<(u32, u32)> = Vec::with_capacity(raw.len());
    let (mut line, mut col) = (1u32, 1u32);
    let mut i = 0;
    while i < raw.len() {
        let c = raw[i];
        if c == b'\\' {
            let mut j = i + 1;
            while j < raw.len() && (raw[j] == b' ' || raw[j] == b'\t') {
                j += 1;
            }
            if j < raw.len() && raw[j] == b'\r' {
                j += 1;
            }
            if j < raw.len() && raw[j] == b'\n' {
                i = j + 1;
                line += 1;
                col = 1;
                continue;
            }
        }
        if c == b'\r' {
            i += 1;
            continue;
        }
        b.push(c);
        pos.push((line, col));
        if c == b'\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
        i += 1;
    }
    let mut lines: Vec<Vec<PTok>> = Vec::new();
    let mut cur: Vec<PTok> = Vec::new();
    let mut space = false;
    let mut i = 0;
    let at = |k: usize| -> Pos {
        let (l, c) = pos.get(k).copied().unwrap_or((line, col));
        Pos { file, line: l, col: c }
    };
    let err = |errs: &mut Vec<Diagnostic>, p: Pos, m: &str| {
        errs.push(Diagnostic { file: path.to_string(), line: p.line, col: p.col, error: true, message: m.to_string() });
    };
    while i < b.len() {
        let c = b[i];
        match c {
            b'\n' => {
                lines.push(std::mem::take(&mut cur));
                // A newline separates tokens like any white space.
                space = true;
                i += 1;
            }
            b' ' | b'\t' | 0x0B | 0x0C => {
                space = true;
                i += 1;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                space = true;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let start = i;
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                if i + 1 >= b.len() {
                    err(errs, at(start), "unterminated comment");
                    i = b.len();
                } else {
                    i += 2;
                }
                space = true;
            }
            _ => {
                let start = i;
                let kind;
                if c.is_ascii_alphabetic() || c == b'_' {
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1;
                    }
                    let w = &b[start..i];
                    if matches!(w, b"L" | b"u" | b"U" | b"u8") && matches!(b.get(i), Some(b'\'' | b'"')) {
                        let q = b[i];
                        i = scan_quoted(&b, i, q);
                        kind = if q == b'"' { Kind::Str } else { Kind::Char };
                    } else {
                        kind = Kind::Ident;
                    }
                } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
                    i += 1;
                    while i < b.len() {
                        let d = b[i];
                        let exp_sign = matches!(d, b'+' | b'-') && matches!(b[i - 1], b'e' | b'E' | b'p' | b'P');
                        if !(exp_sign || d.is_ascii_alphanumeric() || d == b'_' || d == b'.') {
                            break;
                        }
                        i += 1;
                    }
                    kind = Kind::Num;
                } else if c == b'"' || c == b'\'' {
                    i = scan_quoted(&b, i, c);
                    if b.get(i - 1) != Some(&c) || i - start < 2 {
                        err(errs, at(start), if c == b'"' { "unterminated string" } else { "unterminated character constant" });
                    }
                    kind = if c == b'"' { Kind::Str } else { Kind::Char };
                } else if let Some(p) = PUNCTS.iter().find(|p| b[i..].starts_with(p.as_bytes())) {
                    i += p.len();
                    kind = Kind::Punct;
                } else {
                    err(errs, at(start), &format!("stray character '{}' in program", String::from_utf8_lossy(&b[i..i + 1])));
                    i += 1;
                    continue;
                }
                cur.push(PTok {
                    kind,
                    text: String::from_utf8_lossy(&b[start..i]).into_owned(),
                    pos: at(start),
                    space,
                    hide: Vec::new(),
                });
                space = false;
            }
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Index just past a quoted literal starting at `i` (stops at end of line).
fn scan_quoted(b: &[u8], mut i: usize, q: u8) -> usize {
    i += 1;
    while i < b.len() && b[i] != q && b[i] != b'\n' {
        if b[i] == b'\\' && i + 1 < b.len() && b[i + 1] != b'\n' {
            i += 1;
        }
        i += 1;
    }
    if i < b.len() && b[i] == q {
        i += 1;
    }
    i
}

#[derive(Clone, Debug)]
struct Macro {
    /// None: object-like.
    params: Option<Vec<String>>,
    variadic: bool,
    body: Vec<PTok>,
}

struct Cond {
    /// This branch is being compiled.
    active: bool,
    /// Some branch of this #if was already taken.
    taken: bool,
    /// The enclosing region is active.
    outer: bool,
    seen_else: bool,
}

pub struct Pp<'a> {
    macros: HashMap<String, Macro>,
    ids: HashMap<String, u32>,
    /// File table: paths and texts, in the order first read.
    pub files: Vec<(String, String)>,
    include: &'a dyn Fn(&str, bool) -> Option<String>,
    builtin: &'a dyn Fn(&str) -> Option<&'static str>,
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    once: HashSet<String>,
    depth: usize,
    pub out: Vec<PTok>,
    /// #line adjustments: (file, first physical line, offset).
    line_delta: Vec<(u32, u32, i64)>,
    /// What `#pragma zxc ...` lines (the generated bindings) say.
    pub hints: crate::Hints,
    /// kit.h or asm.h was included but not found (a lone file, not a
    /// project build): its error is the only one worth showing.
    pub missing_generated: bool,
}

impl<'a> Pp<'a> {
    /// The names of the macros defined now (for "did you mean").
    pub fn macro_names(&self) -> Vec<String> {
        self.macros.keys().filter(|n| !n.starts_with("__")).cloned().collect()
    }

    pub fn new(include: &'a dyn Fn(&str, bool) -> Option<String>, builtin: &'a dyn Fn(&str) -> Option<&'static str>) -> Pp<'a> {
        let mut p = Pp {
            macros: HashMap::new(),
            ids: HashMap::new(),
            files: Vec::new(),
            include,
            builtin,
            errors: Vec::new(),
            warnings: Vec::new(),
            once: HashSet::new(),
            depth: 0,
            out: Vec::new(),
            line_delta: Vec::new(),
            hints: crate::Hints::default(),
            missing_generated: false,
        };
        for (n, v) in [("__ZXC__", "1"), ("__Z80__", "1"), ("__SIZEOF_INT__", "2"), ("__SIZEOF_LONG__", "4"), ("__SIZEOF_POINTER__", "2"), ("__STDC__", "1"), ("__STDC_VERSION__", "199901L"), ("__STDC_HOSTED__", "0"), ("__CHAR_BIT__", "8")] {
            p.define_text(n, v);
        }
        p
    }

    /// `-D name=value`.
    pub fn define_text(&mut self, name: &str, value: &str) {
        let mut e = Vec::new();
        let body = lex(value, u32::MAX, &mut e, "<command line>").into_iter().flatten().collect();
        self.macros.insert(name.to_string(), Macro { params: None, variadic: false, body });
    }

    fn file_name(&self, f: u32) -> String {
        self.files.get(f as usize).map_or_else(|| "<command line>".to_string(), |x| x.0.clone())
    }

    fn error(&mut self, p: Pos, m: impl Into<String>) {
        let file = self.file_name(p.file);
        self.errors.push(Diagnostic { file, line: p.line, col: p.col, error: true, message: m.into() });
    }

    fn warn(&mut self, p: Pos, m: impl Into<String>) {
        let file = self.file_name(p.file);
        self.warnings.push(Diagnostic { file, line: p.line, col: p.col, error: false, message: m.into() });
    }

    /// The line number after #line adjustments.
    fn logical_line(&self, p: Pos) -> u32 {
        match self.line_delta.iter().rev().find(|d| d.0 == p.file && p.line >= d.1) {
            Some(d) => (p.line as i64 + d.2).max(1) as u32,
            None => p.line,
        }
    }

    fn id(&mut self, name: &str) -> u32 {
        let n = self.ids.len() as u32;
        *self.ids.entry(name.to_string()).or_insert(n)
    }

    /// Preprocess a whole file; the tokens are appended to `out`.
    pub fn run_file(&mut self, path: &str, text: &str) {
        let fid = self.files.len() as u32;
        self.files.push((path.to_string(), text.to_string()));
        let mut lexerrs = Vec::new();
        let lines = lex(text, fid, &mut lexerrs, path);
        self.errors.extend(lexerrs);
        let mut conds: Vec<Cond> = Vec::new();
        let mut pending: Vec<PTok> = Vec::new();
        for line in lines {
            let active = conds.last().is_none_or(|c| c.active);
            if line.first().is_some_and(|t| t.is("#")) {
                if !pending.is_empty() {
                    let toks = std::mem::take(&mut pending);
                    let mut e = self.expand(toks);
                    self.out.append(&mut e);
                }
                self.directive(&line, &mut conds, active, path);
            } else if active {
                pending.extend(line);
            }
        }
        if !pending.is_empty() {
            let mut e = self.expand(pending);
            self.out.append(&mut e);
        }
        if let Some(_c) = conds.last() {
            self.error(Pos { file: fid, line: text.lines().count() as u32, col: 1 }, "unterminated #if (missing #endif)");
        }
        // Apply #line offsets (a later #line replaces an earlier one).
        let deltas: Vec<(u32, i64)> = self.line_delta.iter().filter(|d| d.0 == fid).map(|d| (d.1, d.2)).collect();
        if !deltas.is_empty() {
            for t in self.out.iter_mut().filter(|t| t.pos.file == fid) {
                if let Some(&(_, d)) = deltas.iter().rev().find(|(from, _)| t.pos.line >= *from) {
                    t.pos.line = (t.pos.line as i64 + d).max(1) as u32;
                }
            }
        }
    }

    fn directive(&mut self, line: &[PTok], conds: &mut Vec<Cond>, active: bool, path: &str) {
        let hash = &line[0];
        let Some(name_tok) = line.get(1) else { return }; // null directive
        let name = name_tok.text.as_str();
        let rest = &line[2..];
        match name {
            "if" | "ifdef" | "ifndef" => {
                if !active {
                    conds.push(Cond { active: false, taken: true, outer: false, seen_else: false });
                    return;
                }
                let v = match name {
                    "if" => self.eval_if(rest, hash.pos),
                    _ => {
                        let Some(t) = rest.first().filter(|t| t.kind == Kind::Ident) else {
                            self.error(name_tok.pos, format!("#{name} needs a macro name"));
                            conds.push(Cond { active: false, taken: true, outer: true, seen_else: false });
                            return;
                        };
                        self.macros.contains_key(&t.text) == (name == "ifdef")
                    }
                };
                conds.push(Cond { active: v, taken: v, outer: true, seen_else: false });
            }
            "elif" => {
                let Some(c) = conds.last() else {
                    self.error(name_tok.pos, "#elif without #if");
                    return;
                };
                if c.seen_else {
                    self.error(name_tok.pos, "#elif after #else");
                }
                let (outer, taken) = (c.outer, c.taken);
                let v = if outer && !taken { self.eval_if(rest, hash.pos) } else { false };
                let c = conds.last_mut().unwrap();
                c.active = v;
                c.taken |= v;
            }
            "else" => {
                let Some(c) = conds.last_mut() else {
                    self.error(name_tok.pos, "#else without #if");
                    return;
                };
                if c.seen_else {
                    let p = name_tok.pos;
                    self.error(p, "#else after #else");
                    return;
                }
                c.seen_else = true;
                c.active = c.outer && !c.taken;
                c.taken = true;
            }
            "endif" => {
                if conds.pop().is_none() {
                    self.error(name_tok.pos, "#endif without #if");
                }
            }
            _ if !active => {}
            "define" => self.define(rest, name_tok.pos),
            "undef" => {
                if let Some(t) = rest.first() {
                    self.macros.remove(&t.text);
                } else {
                    self.error(name_tok.pos, "#undef needs a macro name");
                }
            }
            "include" => self.include_directive(rest, name_tok.pos, path),
            "error" => {
                let msg = spell(rest);
                self.error(name_tok.pos, format!("#error {msg}"));
            }
            "warning" => {
                let msg = spell(rest);
                self.warn(name_tok.pos, format!("#warning {msg}"));
            }
            "pragma" => {
                let p = rest.first().map(|t| t.text.as_str()).unwrap_or("");
                if p == "once" {
                    self.once.insert(path.to_string());
                } else if p == "zxc" {
                    // `#pragma zxc internal|flags|readonly NAME...`: what the
                    // generated bindings know (for diagnostics).
                    let words: Vec<String> = rest[1..].iter().map(|t| t.text.clone()).collect();
                    self.hints.add(&words.join(" "));
                } else {
                    self.warn(name_tok.pos, format!("unknown #pragma '{}' ignored", spell(rest)));
                }
            }
            "line" => {
                let toks = self.expand(rest.to_vec());
                if let Some(n) = toks.first().and_then(|t| t.text.parse::<i64>().ok()) {
                    // The next line is line n.
                    let phys = name_tok.pos.line + 1;
                    self.line_delta.push((name_tok.pos.file, phys, n - phys as i64));
                } else {
                    self.error(name_tok.pos, "#line needs a line number");
                }
            }
            _ => {
                if name_tok.kind == Kind::Num {
                    return; // `# 12 "file"` line markers
                }
                self.error(name_tok.pos, format!("unknown directive #{name}"));
            }
        }
    }

    fn define(&mut self, rest: &[PTok], pos: Pos) {
        let Some(name) = rest.first().filter(|t| t.kind == Kind::Ident) else {
            self.error(pos, "#define needs a macro name");
            return;
        };
        if name.text == "defined" {
            self.error(name.pos, "'defined' cannot be a macro name");
            return;
        }
        let mut i = 1;
        let mut params = None;
        let mut variadic = false;
        // Function-like only if '(' follows the name without a space.
        if rest.get(1).is_some_and(|t| t.is("(") && !t.space) {
            i = 2;
            let mut ps = Vec::new();
            if rest.get(i).is_some_and(|t| t.is(")")) {
                i += 1;
            } else {
                loop {
                    match rest.get(i) {
                        Some(t) if t.kind == Kind::Ident => ps.push(t.text.clone()),
                        Some(t) if t.is("...") => {
                            variadic = true;
                            ps.push("__VA_ARGS__".into());
                        }
                        _ => {
                            self.error(name.pos, "bad macro parameter list");
                            return;
                        }
                    }
                    i += 1;
                    match rest.get(i) {
                        Some(t) if t.is(",") && !variadic => i += 1,
                        Some(t) if t.is(")") => {
                            i += 1;
                            break;
                        }
                        _ => {
                            self.error(name.pos, "bad macro parameter list");
                            return;
                        }
                    }
                }
            }
            params = Some(ps);
        }
        let body: Vec<PTok> = rest[i.min(rest.len())..].to_vec();
        if body.first().is_some_and(|t| t.is("##")) || (body.len() > 1 && body.last().is_some_and(|t| t.is("##"))) {
            self.error(name.pos, "'##' cannot be at either end of a macro");
            return;
        }
        let m = Macro { params, variadic, body };
        if let Some(old) = self.macros.get(&name.text)
            && (old.params != m.params || spell(&old.body) != spell(&m.body))
        {
            let n = name.text.clone();
            self.warn(name.pos, format!("'{n}' redefined"));
        }
        self.macros.insert(name.text.clone(), m);
    }

    fn include_directive(&mut self, rest: &[PTok], pos: Pos, path: &str) {
        let toks = if rest.first().is_some_and(|t| t.kind == Kind::Str || t.is("<")) { rest.to_vec() } else { self.expand(rest.to_vec()) };
        let (name, system) = match toks.first() {
            Some(t) if t.kind == Kind::Str && t.text.len() >= 2 && t.text.ends_with('"') => (t.text[1..t.text.len() - 1].to_string(), false),
            Some(t) if t.is("<") => {
                let mut s = String::new();
                let mut ok = false;
                for t in &toks[1..] {
                    if t.is(">") {
                        ok = true;
                        break;
                    }
                    if t.space && !s.is_empty() {
                        s.push(' ');
                    }
                    s.push_str(&t.text);
                }
                if !ok {
                    self.error(pos, "#include <...> without '>'");
                    return;
                }
                (s, true)
            }
            _ => {
                self.error(pos, "#include expects \"file\" or <file>");
                return;
            }
        };
        if self.depth >= 32 {
            self.error(pos, "#include nested too deeply");
            return;
        }
        let mut found: Option<(String, String)> = None;
        if !system {
            let dir = path.rfind('/').map_or("", |i| &path[..i]);
            let joined = normalise(&if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") });
            if let Some(t) = (self.include)(&joined, false) {
                found = Some((joined, t));
            }
        }
        if found.is_none() {
            if let Some(t) = (self.builtin)(&name) {
                found = Some((format!("<{name}>"), t.to_string()));
            } else if let Some(t) = (self.include)(&name, true) {
                found = Some((format!("<{name}>"), t));
            }
        }
        let Some((p, text)) = found else {
            if !system && matches!(name.as_str(), "kit.h" | "asm.h") {
                // A project build generates them: compiling one file
                // alone, everything after would be noise (F18).
                self.error(pos, format!("{name} is generated by the project build: run zxc build on the folder with ferrite-game.toml"));
                self.missing_generated = true;
                return;
            }
            self.error(pos, format!("cannot find include file '{name}'"));
            return;
        };
        if self.once.contains(&p) {
            return;
        }
        self.depth += 1;
        self.run_file(&p, &text);
        self.depth -= 1;
    }

    // ------------------------------------------------------------ #if

    fn eval_if(&mut self, rest: &[PTok], pos: Pos) -> bool {
        // `defined X` / `defined(X)` first, then expansion.
        let mut toks = Vec::new();
        let mut i = 0;
        while i < rest.len() {
            let t = &rest[i];
            if t.kind == Kind::Ident && t.text == "defined" {
                let (name, skip) = if rest.get(i + 1).is_some_and(|t| t.is("(")) {
                    (rest.get(i + 2), if rest.get(i + 3).is_some_and(|t| t.is(")")) { 4 } else { 0 })
                } else {
                    (rest.get(i + 1), 2)
                };
                match name {
                    Some(n) if n.kind == Kind::Ident && skip > 0 => {
                        let v = self.macros.contains_key(&n.text);
                        toks.push(PTok { kind: Kind::Num, text: (v as i32).to_string(), pos: t.pos, space: true, hide: vec![] });
                        i += skip;
                        continue;
                    }
                    _ => {
                        self.error(t.pos, "bad 'defined' in #if");
                        return false;
                    }
                }
            }
            toks.push(t.clone());
            i += 1;
        }
        let toks = self.expand(toks);
        if toks.is_empty() {
            self.error(pos, "#if with no expression");
            return false;
        }
        let mut e = IfEval { t: &toks, i: 0, err: None, depth: 0 };
        let v = e.cond();
        if e.err.is_none() && e.i < toks.len() {
            e.err = Some((toks[e.i].pos, format!("unexpected '{}' in #if", toks[e.i].text)));
        }
        if let Some((p, m)) = e.err {
            self.error(p, m);
            return false;
        }
        v.0 != 0
    }

    // ------------------------------------------------------------ expansion

    /// Expand macros in a token list (Prosser's algorithm with hide sets).
    pub fn expand(&mut self, input: Vec<PTok>) -> Vec<PTok> {
        let mut q: VecDeque<PTok> = input.into();
        let mut out = Vec::new();
        let mut guard = 0u32;
        while let Some(t) = q.pop_front() {
            guard += 1;
            if guard > 2_000_000 {
                self.error(t.pos, "macro expansion too large");
                break;
            }
            if t.kind != Kind::Ident {
                if t.kind != Kind::Placemarker {
                    out.push(t);
                }
                continue;
            }
            match t.text.as_str() {
                "__LINE__" => {
                    let line = self.logical_line(t.pos);
                    out.push(PTok { kind: Kind::Num, text: line.to_string(), ..t });
                    continue;
                }
                "__FILE__" => {
                    let f = self.file_name(t.pos.file);
                    out.push(PTok { kind: Kind::Str, text: format!("\"{}\"", f.replace('\\', "\\\\").replace('"', "\\\"")), ..t });
                    continue;
                }
                _ => {}
            }
            let Some(m) = self.macros.get(&t.text).cloned() else {
                out.push(t);
                continue;
            };
            let id = self.id(&t.text);
            if t.hide.contains(&id) {
                out.push(t);
                continue;
            }
            match &m.params {
                None => {
                    let mut hs = t.hide.clone();
                    hs.push(id);
                    let body = self.subst(&m, &[], &hs, &t);
                    for x in body.into_iter().rev() {
                        q.push_front(x);
                    }
                }
                Some(params) => {
                    if !q.front().is_some_and(|x| x.is("(")) {
                        out.push(t);
                        continue;
                    }
                    let Some((args, rp)) = self.collect_args(&mut q, &t, params.len(), m.variadic) else { continue };
                    let mut hs: Vec<u32> = t.hide.iter().copied().filter(|h| rp.hide.contains(h)).collect();
                    hs.push(id);
                    let body = self.subst(&m, &args, &hs, &t);
                    for x in body.into_iter().rev() {
                        q.push_front(x);
                    }
                }
            }
        }
        out
    }

    fn collect_args(&mut self, q: &mut VecDeque<PTok>, name: &PTok, n: usize, variadic: bool) -> Option<(Vec<Vec<PTok>>, PTok)> {
        q.pop_front(); // (
        let mut args: Vec<Vec<PTok>> = vec![Vec::new()];
        let mut depth = 0;
        loop {
            let Some(t) = q.pop_front() else {
                self.error(name.pos, format!("unterminated call of macro '{}'", name.text));
                return None;
            };
            if t.is("(") {
                depth += 1;
            } else if t.is(")") {
                if depth == 0 {
                    if n == 0 && args.len() == 1 && args[0].is_empty() {
                        args.clear();
                    }
                    if variadic && args.len() == n - 1 {
                        args.push(Vec::new());
                    }
                    if args.len() != n {
                        self.error(name.pos, format!("macro '{}' takes {n} argument(s), {} given", name.text, args.len()));
                        return None;
                    }
                    return Some((args, t));
                }
                depth -= 1;
            } else if t.is(",") && depth == 0 && !(variadic && args.len() == n) {
                args.push(Vec::new());
                continue;
            }
            args.last_mut().unwrap().push(t);
        }
    }

    fn subst(&mut self, m: &Macro, args: &[Vec<PTok>], hs: &[u32], call: &PTok) -> Vec<PTok> {
        let params: &[String] = m.params.as_deref().unwrap_or(&[]);
        let param = |t: &PTok| -> Option<usize> {
            if t.kind == Kind::Ident { params.iter().position(|p| *p == t.text) } else { None }
        };
        let body = &m.body;
        let mut out: Vec<PTok> = Vec::new();
        let mut i = 0;
        while i < body.len() {
            let t = &body[i];
            // # param
            if t.is("#") && m.params.is_some() {
                if let Some(k) = body.get(i + 1).and_then(param) {
                    let s = stringify(&args[k]);
                    out.push(PTok { kind: Kind::Str, text: s, pos: call.pos, space: t.space, hide: vec![] });
                    i += 2;
                    continue;
                }
                self.error(call.pos, "'#' is not followed by a macro parameter");
            }
            // x ## y
            if t.is("##") {
                let rhs: Vec<PTok> = match body.get(i + 1) {
                    Some(n) => match param(n) {
                        Some(k) => args[k].clone(),
                        None => vec![n.clone()],
                    },
                    None => vec![],
                };
                i += 2;
                let lhs = out.pop();
                let mut rhs = rhs.into_iter();
                let first = rhs.next();
                let pasted = match (lhs, first) {
                    (Some(l), Some(r)) if l.kind == Kind::Placemarker => Some(r),
                    (Some(l), Some(r)) if r.kind == Kind::Placemarker => Some(l),
                    (Some(l), Some(r)) => {
                        let text = format!("{}{}", l.text, r.text);
                        let mut e = Vec::new();
                        let toks: Vec<PTok> = lex(&text, call.pos.file, &mut e, "").into_iter().flatten().collect();
                        if toks.len() != 1 || !e.is_empty() {
                            self.error(call.pos, format!("pasting \"{}\" and \"{}\" does not give a valid token", l.text, r.text));
                            Some(l)
                        } else {
                            Some(PTok { pos: call.pos, space: l.space, hide: vec![], ..toks[0].clone() })
                        }
                    }
                    (Some(l), None) => Some(l),
                    (None, Some(r)) => Some(r),
                    (None, None) => None,
                };
                if let Some(p) = pasted {
                    out.push(p);
                }
                out.extend(rhs);
                continue;
            }
            if let Some(k) = param(t) {
                let next_is_paste = body.get(i + 1).is_some_and(|n| n.is("##"));
                let a = if next_is_paste {
                    if args[k].is_empty() {
                        vec![PTok { kind: Kind::Placemarker, text: String::new(), pos: call.pos, space: t.space, hide: vec![] }]
                    } else {
                        args[k].clone()
                    }
                } else {
                    self.expand(args[k].clone())
                };
                let mut first = true;
                for mut x in a {
                    if first {
                        x.space = t.space;
                        first = false;
                    }
                    out.push(x);
                }
                i += 1;
                continue;
            }
            out.push(PTok { pos: call.pos, ..t.clone() });
            i += 1;
        }
        if let Some(f) = out.first_mut() {
            f.space = call.space;
        }
        for t in &mut out {
            for &h in hs {
                if !t.hide.contains(&h) {
                    t.hide.push(h);
                }
            }
        }
        out
    }
}

/// The spelling of a token list (for #error and messages).
pub fn spell(t: &[PTok]) -> String {
    let mut s = String::new();
    for (i, x) in t.iter().enumerate() {
        if i > 0 && x.space {
            s.push(' ');
        }
        s.push_str(&x.text);
    }
    s
}

fn stringify(t: &[PTok]) -> String {
    let mut s = String::from("\"");
    for (i, x) in t.iter().enumerate() {
        if i > 0 && x.space {
            s.push(' ');
        }
        if x.kind == Kind::Str || x.kind == Kind::Char {
            for c in x.text.chars() {
                if c == '"' || c == '\\' {
                    s.push('\\');
                }
                s.push(c);
            }
        } else {
            s.push_str(&x.text);
        }
    }
    s.push('"');
    s
}

/// `a/./b/../c` -> `a/c`.
pub fn normalise(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            _ => parts.push(p),
        }
    }
    parts.join("/")
}

/// Value of an integer pp-number or character constant in #if (value,
/// unsigned).
pub fn int_value(text: &str) -> Option<(i64, bool)> {
    let t = text.trim_end_matches(['u', 'U', 'l', 'L']);
    let uns = text[t.len()..].contains(['u', 'U']);
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()?
    } else if let Some(b) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        u64::from_str_radix(b, 2).ok()?
    } else if t.len() > 1 && t.starts_with('0') {
        u64::from_str_radix(&t[1..], 8).ok()?
    } else {
        t.parse::<u64>().ok()?
    };
    Some((v as i64, uns))
}

/// Value of a character constant (`'a'`, `'\n'`, `'\x41'`); multi-char
/// constants combine big-endian.
pub fn char_value(text: &str) -> Option<i64> {
    let inner = text.strip_prefix('\'')?.strip_suffix('\'')?;
    let bytes = unescape(inner)?;
    if bytes.is_empty() {
        return None;
    }
    Some(bytes.iter().fold(0i64, |a, &b| (a << 8) | b as i64))
}

/// C escape sequences.
pub fn unescape(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        i += 1;
        let c = *b.get(i)?;
        i += 1;
        match c {
            b'n' => out.push(10),
            b't' => out.push(9),
            b'r' => out.push(13),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'v' => out.push(11),
            b'e' => out.push(27),
            b'\\' | b'\'' | b'"' | b'?' => out.push(c),
            b'x' => {
                let s = i;
                while i < b.len() && b[i].is_ascii_hexdigit() {
                    i += 1;
                }
                if s == i {
                    return None;
                }
                let v = u32::from_str_radix(std::str::from_utf8(&b[s..i]).ok()?, 16).ok()?;
                out.push(v as u8);
            }
            b'0'..=b'7' => {
                let s = i - 1;
                while i < b.len() && i - s < 3 && (b'0'..=b'7').contains(&b[i]) {
                    i += 1;
                }
                let v = u32::from_str_radix(std::str::from_utf8(&b[s..i]).ok()?, 8).ok()?;
                out.push(v as u8);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// #if expression evaluator (intmax_t = 64 bits; values carry signedness).
struct IfEval<'t> {
    t: &'t [PTok],
    i: usize,
    err: Option<(Pos, String)>,
    depth: u32,
}

type V = (i64, bool);

impl IfEval<'_> {
    fn peek(&self) -> Option<&PTok> {
        self.t.get(self.i)
    }
    fn is(&self, s: &str) -> bool {
        self.peek().is_some_and(|t| t.is(s))
    }
    fn fail(&mut self, m: &str) -> V {
        if self.err.is_none() {
            let p = self.peek().or(self.t.last()).map(|t| t.pos).unwrap_or_default();
            self.err = Some((p, m.to_string()));
        }
        (0, false)
    }
    fn cond(&mut self) -> V {
        let c = self.binary(0);
        if self.is("?") {
            self.i += 1;
            let a = self.cond();
            if !self.is(":") {
                return self.fail("expected ':' in #if");
            }
            self.i += 1;
            let b = self.cond();
            let u = a.1 || b.1;
            return if c.0 != 0 { (a.0, u) } else { (b.0, u) };
        }
        c
    }
    fn prec(op: &str) -> Option<u8> {
        Some(match op {
            "||" => 1,
            "&&" => 2,
            "|" => 3,
            "^" => 4,
            "&" => 5,
            "==" | "!=" => 6,
            "<" | ">" | "<=" | ">=" => 7,
            "<<" | ">>" => 8,
            "+" | "-" => 9,
            "*" | "/" | "%" => 10,
            _ => return None,
        })
    }
    fn binary(&mut self, min: u8) -> V {
        let mut l = self.unary();
        while let Some(t) = self.peek() {
            if t.kind != Kind::Punct {
                break;
            }
            let op = t.text.clone();
            let Some(p) = Self::prec(&op) else { break };
            if p <= min {
                break;
            }
            self.i += 1;
            let r = self.binary(p);
            let u = l.1 || r.1;
            let (a, b) = (l.0, r.0);
            l = match op.as_str() {
                "||" => ((a != 0 || b != 0) as i64, false),
                "&&" => ((a != 0 && b != 0) as i64, false),
                "|" => (a | b, u),
                "^" => (a ^ b, u),
                "&" => (a & b, u),
                "==" => ((a == b) as i64, false),
                "!=" => ((a != b) as i64, false),
                "<" => ((if u { (a as u64) < b as u64 } else { a < b }) as i64, false),
                ">" => ((if u { a as u64 > b as u64 } else { a > b }) as i64, false),
                "<=" => ((if u { a as u64 <= b as u64 } else { a <= b }) as i64, false),
                ">=" => ((if u { a as u64 >= b as u64 } else { a >= b }) as i64, false),
                "<<" => (a.wrapping_shl(b as u32), l.1),
                ">>" => (if l.1 { ((a as u64) >> (b as u32 & 63)) as i64 } else { a >> (b as u32 & 63) }, l.1),
                "+" => (a.wrapping_add(b), u),
                "-" => (a.wrapping_sub(b), u),
                "*" => (a.wrapping_mul(b), u),
                "/" | "%" => {
                    if b == 0 {
                        return self.fail("division by zero in #if");
                    }
                    let v = if u {
                        if op == "/" { (a as u64 / b as u64) as i64 } else { (a as u64 % b as u64) as i64 }
                    } else if op == "/" {
                        a.wrapping_div(b)
                    } else {
                        a.wrapping_rem(b)
                    };
                    (v, u)
                }
                _ => unreachable!(),
            };
        }
        l
    }
    fn unary(&mut self) -> V {
        if self.depth > 256 {
            return self.fail("#if expression nested too deeply");
        }
        self.depth += 1;
        let v = self.unary_inner();
        self.depth -= 1;
        v
    }
    fn unary_inner(&mut self) -> V {
        let Some(t) = self.peek().cloned() else { return self.fail("missing operand in #if") };
        self.i += 1;
        match t.kind {
            Kind::Punct => match t.text.as_str() {
                "+" => self.unary(),
                "-" => {
                    let v = self.unary();
                    (v.0.wrapping_neg(), v.1)
                }
                "~" => {
                    let v = self.unary();
                    (!v.0, v.1)
                }
                "!" => {
                    let v = self.unary();
                    ((v.0 == 0) as i64, false)
                }
                "(" => {
                    let v = self.cond();
                    if !self.is(")") {
                        return self.fail("expected ')' in #if");
                    }
                    self.i += 1;
                    v
                }
                _ => {
                    self.i -= 1;
                    self.fail(&format!("unexpected '{}' in #if", t.text))
                }
            },
            Kind::Num => match int_value(&t.text) {
                Some(v) => v,
                None => {
                    self.i -= 1;
                    self.fail("bad number in #if")
                }
            },
            Kind::Char => match char_value(&t.text) {
                Some(v) => (v, false),
                None => self.fail("bad character constant"),
            },
            // Identifiers left after expansion are 0.
            Kind::Ident => (0, false),
            _ => self.fail("bad token in #if"),
        }
    }
}
