//! C: the real preprocessor and parser (`zxc_c::compile_indexed`, the
//! parser's name index) for symbols and diagnostics; macros from the
//! preprocessor's own tokenizer; completion from the typed AST.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use zx_pack::include::normalise;
use zxc_c::TuIndex;
use zxc_c::parse::NameKind;
use zxc_c::pp::{Kind as TK, lex};
use zxc_c::types::{CType, K, name as type_name};

use crate::project::{BuildFacts, GENERATED, Project};
use crate::text::{Lines, hash, word_at};
use crate::*;

pub(crate) const KEYWORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for", "goto",
    "if", "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct", "switch",
    "typedef", "union", "unsigned", "void", "volatile", "while", "_Bool", "bool", "true", "false", "__contract", "__attribute__",
    "__at", "__bank", "__noinline", "uint8_t", "int8_t", "uint16_t", "int16_t", "uint32_t", "int32_t",
];

/// What completion and hover need from a translation unit.
pub(crate) struct CInfo {
    pub ix: TuIndex,
    /// File index -> project path.
    pub paths: Vec<String>,
    /// Macro definitions: name -> (file path, 0-based line, the text after the name).
    pub macros: HashMap<String, (String, u32, String)>,
    /// Line starts of each file.
    pub lines: Vec<Lines>,
}

/// The project path of a file the preprocessor read (`kit.h` is the
/// generated `build/include/kit.h`).
fn map_path(p: &str) -> String {
    let base = p.trim_start_matches('<').trim_end_matches('>');
    let b = base.rsplit('/').next().unwrap_or(base);
    for g in GENERATED {
        if g.ends_with(&format!("/{b}")) && (base == b || base.starts_with("build/include/")) {
            return g.to_string();
        }
    }
    if p.starts_with('<') { p.to_string() } else { normalise(p) }
}

pub(crate) fn include_fn<'a>(p: &'a Project) -> impl Fn(&str, bool) -> Option<String> + 'a {
    move |name: &str, system: bool| {
        if system && let Some(h) = zxc_rt::header(name) {
            return Some(h.to_string());
        }
        let base = name.strip_prefix("build/include/").unwrap_or(name);
        for g in GENERATED {
            if g.rsplit('/').next() == Some(base)
                && let Some(t) = p.generated.get(g)
            {
                return Some(t.clone());
            }
        }
        if system {
            return None;
        }
        p.text(name)
    }
}

fn fn_text(name: &str, ft: &zxc_c::types::FnType, ix: &TuIndex, params: Option<Vec<String>>) -> String {
    let s = &ix.tu.structs;
    let e = &ix.tu.enums;
    let ps: Vec<String> = ft
        .params
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let n = params.as_ref().and_then(|p| p.get(i).cloned()).unwrap_or_default();
            if n.is_empty() { type_name(t, s, e) } else { format!("{} {n}", type_name(t, s, e)) }
        })
        .collect();
    let ps = if ps.is_empty() && ft.proto { "void".to_string() } else { ps.join(", ") };
    format!("{} {name}({ps}{})", type_name(&ft.ret, s, e), if ft.variadic { ", ..." } else { "" })
}

/// A struct's name across translation units: its tag, else the typedef
/// that names it (`typedef struct { ... } ent_t;`).
fn struct_ident(ix: &TuIndex, id: u32) -> String {
    let d = &ix.tu.structs[id as usize];
    if !d.name.is_empty() {
        return d.name.clone();
    }
    ix.names
        .iter()
        .find_map(|e| match &e.kind {
            NameKind::Typedef(_, Some(s)) if *s == id && e.def => Some(e.name.clone()),
            _ => None,
        })
        .unwrap_or_else(|| format!("#{id}@{}", ix.path))
}

/// The routine a binding's `__contract("name(...) ...")` names.
fn contract_routine(c: &str) -> Option<String> {
    let n: String = c.trim().chars().take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_').collect();
    (!n.is_empty()).then_some(n)
}

pub(crate) fn analyse(p: &Project, path: &str) -> Unit {
    let mut u = Unit::default();
    let Some(text) = p.text(path) else { return u };
    let inc = include_fn(p);
    let copts = zxc_c::Options { signed_char: p.options.signed_char, defines: p.options.defines.clone(), debug: p.options.profile == zxc::Profile::Debug };
    let (res, mut ixs) = zxc_c::compile_indexed(&[zxc_c::Source { path, text: &text }], &inc, &copts);
    let ds = match res {
        Ok(o) => o.warnings,
        Err(ds) => ds,
    };
    for d in ds {
        let f = map_path(&d.file);
        let sev = if d.error { Severity::Error } else { Severity::Warning };
        u.diags.push(p.diag_at(&f, d.line, d.col, sev, d.message.clone(), None, "c"));
    }
    u.deps.push((path.to_string(), hash(&text)));
    let Some(ix) = ixs.pop() else { return u };
    let paths: Vec<String> = ix.files.iter().map(|(f, _)| map_path(f)).collect();
    for (i, (_, t)) in ix.files.iter().enumerate() {
        if i > 0 && !paths[i].starts_with('<') {
            u.deps.push((paths[i].clone(), hash(t)));
        }
    }
    let line_cache: Vec<Lines> = ix.files.iter().map(|(_, t)| Lines::new(t)).collect();
    let written = |file: u32, line: u32, col: u32, name: &str| -> bool {
        let Some((_, t)) = ix.files.get(file as usize) else { return false };
        let off = line_cache[file as usize].offset(line as usize - 1, col as usize - 1);
        t.get(off..off + name.len()) == Some(name) && !t.as_bytes().get(off + name.len()).is_some_and(|b| crate::text::is_ident_byte(*b))
    };
    let funcs: HashMap<&str, &zxc_c::ast::FuncDef> = ix.tu.funcs.iter().map(|f| (f.name.as_str(), f)).collect();
    let fdecl: HashMap<&str, &zxc_c::ast::FDecl> = ix.tu.fdecls.iter().map(|f| (f.name.as_str(), f)).collect();
    let globals: HashMap<&str, &zxc_c::ast::GVar> = ix.tu.globals.iter().map(|g| (g.name.as_str(), g)).collect();
    let (ss, es) = (&ix.tu.structs, &ix.tu.enums);
    // Typedefs: the type each names (from the declaration's text).
    for ev in &ix.names {
        if ev.pos.line == 0 || !written(ev.pos.file, ev.pos.line, ev.pos.col, &ev.name) {
            continue;
        }
        let path_f = paths[ev.pos.file as usize].clone();
        let (line, col, len) = (ev.pos.line - 1, ev.pos.col - 1, ev.name.len() as u32);
        let in_func = ev.func.clone();
        let (key, kind, detail, decl, container) = match &ev.kind {
            NameKind::Local(i) => {
                let f = in_func.as_deref().and_then(|f| funcs.get(f));
                let l = f.and_then(|f| f.locals.get(*i as usize));
                let ty = l.map(|l| type_name(&l.ty, ss, es)).unwrap_or_default();
                let kind = if l.is_some_and(|l| l.param.is_some()) { SymbolKind::Parameter } else { SymbolKind::Variable };
                (format!("c:{path}:{}:{i}", in_func.clone().unwrap_or_default()), kind, format!("{ty} {}", ev.name), false, in_func.clone())
            }
            NameKind::Global(n) => {
                let g = globals.get(n.as_str());
                let ty = g.map(|g| type_name(&g.ty, ss, es)).unwrap_or_default();
                let internal = g.is_some_and(|g| g.internal);
                let key = if internal { format!("c:{path}:{n}") } else { format!("g:{n}") };
                let decl = g.is_some_and(|g| g.kind == zxc_c::ast::GKind::Extern) || path_f.starts_with("build/");
                let cont = if n.contains('.') { in_func.clone() } else { None };
                (key, SymbolKind::Variable, format!("{}{ty} {}", if internal && cont.is_none() { "static " } else { "" }, ev.name), decl, cont)
            }
            NameKind::Func(n) => {
                let fd = fdecl.get(n.as_str());
                let routine = fd.and_then(|d| d.contract.as_deref()).and_then(contract_routine);
                let key = match &routine {
                    Some(r) => format!("g:{r}"),
                    None => format!("g:{n}"),
                };
                let def = funcs.get(n.as_str()).is_some_and(|f| f.pos == ev.pos);
                let params: Option<Vec<String>> = funcs.get(n.as_str()).map(|f| f.params.iter().map(|i| f.locals[*i as usize].name.clone()).collect());
                let ft = funcs.get(n.as_str()).map(|f| f.ty.clone()).or_else(|| fd.map(|d| d.ty.clone()));
                let mut detail = ft.map(|ft| fn_text(n, &ft, &ix, params)).unwrap_or_else(|| format!("{n}()"));
                if params_from_header(&path_f) {
                    // A binding: its prototype as written (parameter names).
                    if let Some(l) = ix.files.get(ev.pos.file as usize).map(|(_, t)| line_cache[ev.pos.file as usize].line(t, line as usize).to_string()) {
                        detail = l.trim().trim_end_matches(';').to_string();
                    }
                }
                (key, SymbolKind::Function, detail, !def, None)
            }
            NameKind::Typedef(ty, sid) => {
                let size = sid.map(|id| format!(" ({} bytes)", ss[id as usize].size)).unwrap_or_default();
                let ty = match sid {
                    Some(id) if ss[*id as usize].name.is_empty() => format!("struct {{ {} fields }}", ss[*id as usize].members.len()),
                    _ => ty.clone(),
                };
                (format!("td:{}", ev.name), SymbolKind::Typedef, format!("typedef {ty} {}{size}", ev.name), false, None)
            }
            NameKind::EnumConst(v) => (format!("e:{}", ev.name), SymbolKind::EnumConst, format!("{} = {v}", ev.name), false, None),
            NameKind::Struct(id) => {
                let d = &ss[*id as usize];
                (format!("t:{}", struct_ident(&ix, *id)), SymbolKind::Struct, format!("{} {} ({} bytes)", if d.union { "union" } else { "struct" }, ev.name, d.size), !d.complete, None)
            }
            NameKind::Enum(id) => (format!("t:enum {}", es[*id as usize].name), SymbolKind::Struct, format!("enum {}", ev.name), false, None),
            NameKind::Field(id) => {
                let d = &ss[*id as usize];
                let m = d.members.iter().find(|m| m.name == ev.name);
                let ty = m.map(|m| type_name(&m.ty, ss, es)).unwrap_or_default();
                let off = m.map(|m| m.offset).unwrap_or(0);
                let sname = struct_ident(&ix, *id);
                (
                    format!("f:{}:{}", struct_ident(&ix, *id), ev.name),
                    SymbolKind::Field,
                    format!("{ty} {} (offset {off})", ev.name),
                    false,
                    Some(format!("{} {sname}", if d.union { "union" } else { "struct" })),
                )
            }
        };
        if ev.def {
            u.add_def(Def { key, name: ev.name.clone(), kind, path: path_f, line, col, len, detail, decl, container });
        } else {
            u.add_ref(key, &path_f, line, col, len);
        }
    }
    // Typedef names: the type they stand for, from the struct a
    // `typedef struct x x;` names.
    // Macros: `#define NAME` and every use, from the preprocessor's own
    // tokenizer.
    let mut macros: HashMap<String, (String, u32, String)> = HashMap::new();
    let mut toks_all = Vec::new();
    for (i, (_, t)) in ix.files.iter().enumerate() {
        if paths[i].starts_with('<') {
            continue;
        }
        let mut errs = Vec::new();
        let lines = lex(t, i as u32, &mut errs, &paths[i]);
        for l in &lines {
            if l.len() >= 3 && l[0].text == "#" && l[1].text == "include" && l[2].kind == TK::Str {
                // `#include "x"`: the file it reads (the preprocessor's
                // path for it, when it was read).
                let name = l[2].text.trim_matches('"');
                let dir = paths[i].rsplit_once('/').map_or(String::new(), |(d, _)| format!("{d}/"));
                let want = normalise(&format!("{dir}{name}"));
                let target = paths.iter().find(|x| **x == want || x.rsplit('/').next() == Some(name)).cloned().unwrap_or(want);
                u.add_ref(format!("file:{target}"), &paths[i], l[2].pos.line - 1, l[2].pos.col, name.len() as u32);
            }
            if l.len() >= 3 && l[0].text == "#" && l[1].text == "define" && l[2].kind == TK::Ident {
                let n = &l[2];
                let rest = zxc_c::pp::spell(&l[3..]);
                macros.entry(n.text.clone()).or_insert((paths[i].clone(), n.pos.line - 1, rest.clone()));
                let detail = format!("#define {} {}", n.text, rest);
                u.add_def(Def { key: format!("m:{}", n.text), name: n.text.clone(), kind: SymbolKind::Macro, path: paths[i].clone(), line: n.pos.line - 1, col: n.pos.col - 1, len: n.text.len() as u32, detail, decl: false, container: None });
            }
        }
        toks_all.push((i, lines));
    }
    let defined: HashSet<&str> = macros.keys().map(String::as_str).collect();
    for (i, lines) in &toks_all {
        for l in lines {
            let skip = if l.len() >= 3 && l[0].text == "#" && l[1].text == "define" { 3 } else { 0 };
            for t in l.iter().skip(skip) {
                if t.kind == TK::Ident && defined.contains(t.text.as_str()) {
                    u.add_ref(format!("m:{}", t.text), &paths[*i], t.pos.line - 1, t.pos.col - 1, t.text.len() as u32);
                }
            }
        }
    }
    u.c = Some(CInfo { ix, paths, macros, lines: line_cache });
    u
}

fn params_from_header(path: &str) -> bool {
    path.starts_with("build/include/")
}

/// The function whose body holds 1-based line `line` of the TU's file 0.
fn func_at(ix: &TuIndex, line: u32) -> Option<&zxc_c::ast::FuncDef> {
    ix.tu.funcs.iter().find(|f| f.pos.file == 0 && f.pos.line <= line && line <= f.end.line)
}

/// The type of a name at a line: a local of the function there, else a
/// global.
fn type_of_name(ix: &TuIndex, name: &str, line: u32) -> Option<CType> {
    if let Some(f) = func_at(ix, line)
        && let Some(l) = f.locals.iter().rev().find(|l| l.name == name && l.pos.line <= line)
    {
        return Some(l.ty.clone());
    }
    ix.tu.globals.iter().find(|g| g.name == name).map(|g| g.ty.clone())
}

fn pointee(t: &CType) -> Option<CType> {
    match &t.k {
        K::Ptr(p) => Some((**p).clone()),
        K::Array(e, _) => Some((**e).clone()),
        _ => None,
    }
}

/// `a[i].b->` before `off`: the names of the chain (`a`, `b`) and the
/// last operator.
fn member_chain(text: &str, mut i: usize) -> Option<Vec<String>> {
    let b = text.as_bytes();
    let mut names = Vec::new();
    loop {
        // Skip spaces, then `]...[` groups and `)...(` calls.
        while i > 0 && b[i - 1] == b' ' {
            i -= 1;
        }
        while i > 0 && (b[i - 1] == b']' || b[i - 1] == b')') {
            let (open, close) = if b[i - 1] == b']' { (b'[', b']') } else { (b'(', b')') };
            let mut depth = 0;
            while i > 0 {
                i -= 1;
                if b[i] == close {
                    depth += 1;
                } else if b[i] == open {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
        }
        let e = i;
        while i > 0 && crate::text::is_ident_byte(b[i - 1]) {
            i -= 1;
        }
        if i == e {
            return None;
        }
        names.push(text[i..e].to_string());
        // Another link?
        let mut j = i;
        while j > 0 && b[j - 1] == b' ' {
            j -= 1;
        }
        if j >= 2 && &text[j - 2..j] == "->" {
            i = j - 2;
        } else if j >= 1 && b[j - 1] == b'.' {
            i = j - 1;
        } else {
            break;
        }
    }
    names.reverse();
    Some(names)
}

fn members_of(_ix: &TuIndex, t: &CType) -> Option<u32> {
    let mut t = t.clone();
    for _ in 0..3 {
        if let K::Struct(id) = t.k {
            return Some(id);
        }
        t = pointee(&t)?;
    }
    None
}

pub(crate) fn complete(p: &mut Project, path: &str, text: &str, lines: &Lines, off: usize) -> Completions {
    let (ws, we) = word_at(text, off, b"").unwrap_or((off, off));
    let ws = ws.min(off);
    let prefix = text[ws..off].to_string();
    let pos = lines.pos_of(text, ws);
    let ls = lines.offset(pos.line as usize, 0);
    let replace = lines.span(text, pos.line as usize, ws - ls, we - ws);
    let line_text = lines.line(text, pos.line as usize);
    let mut items: Vec<Completion> = Vec::new();
    let item = |label: &str, insert: &str, detail: String, kind: CompletionKind, rank: u32| Completion { label: label.to_string(), insert: insert.to_string(), detail, kind, rank };
    let t = line_text.trim_start();
    if t.starts_with('#') {
        if t.starts_with("#pragma") {
            for (w, d) in [("zxc internal", "names internal to the Kit (diagnostics)"), ("zxc flags", "flag results"), ("zxc readonly", "read-only variables"), ("once", "include once")] {
                items.push(item(w, w, d.to_string(), CompletionKind::Pragma, 0));
            }
        } else {
            for w in ["include", "define", "undef", "if", "ifdef", "ifndef", "elif", "else", "endif", "pragma", "error", "warning", "line"] {
                items.push(item(w, w, "preprocessor directive".into(), CompletionKind::Keyword, 0));
            }
        }
        sort_items(&mut items, &prefix);
        return Completions { replace, items };
    }
    let Some(key) = p.cached_unit(path) else { return Completions { replace, items } };
    let Some(u) = p.unit(&key) else { return Completions { replace, items } };
    let Some(ci) = &u.c else { return Completions { replace, items } };
    let ix = &ci.ix;
    let (ss, es) = (&ix.tu.structs, &ix.tu.enums);
    let line1 = pos.line + 1;
    // After `.` or `->`: the members of the struct before it.
    let b = text.as_bytes();
    let mut j = ws;
    while j > 0 && b[j - 1] == b' ' {
        j -= 1;
    }
    let op = if j >= 2 && &text[j - 2..j] == "->" { Some(j - 2) } else if j >= 1 && b[j - 1] == b'.' && !(j >= 2 && b[j - 2].is_ascii_digit()) { Some(j - 1) } else { None };
    if let Some(at) = op {
        if let Some(chain) = member_chain(text, at) {
            let mut ty = type_of_name(ix, &chain[0], line1);
            for f in &chain[1..] {
                ty = ty.and_then(|t| members_of(ix, &t)).and_then(|id| ss[id as usize].members.iter().find(|m| m.name == *f).map(|m| m.ty.clone()));
            }
            if let Some(id) = ty.and_then(|t| members_of(ix, &t)) {
                let d = &ss[id as usize];
                for m in d.members.iter().filter(|m| !m.name.is_empty()) {
                    items.push(item(&m.name, &m.name, format!("{} (offset {})", type_name(&m.ty, ss, es), m.offset), CompletionKind::Field, 0));
                }
            }
        }
        sort_items(&mut items, &prefix);
        return Completions { replace, items };
    }
    // Locals and parameters of the function here.
    if let Some(f) = func_at(ix, line1) {
        for l in f.locals.iter().filter(|l| l.pos.line <= line1 && !l.name.is_empty() && !l.name.starts_with("__")) {
            let kind = if l.param.is_some() { CompletionKind::Parameter } else { CompletionKind::Local };
            items.push(item(&l.name, &l.name, type_name(&l.ty, ss, es), kind, 0));
        }
    }
    let path_of = |file: u32| ci.paths.get(file as usize).cloned().unwrap_or_default();
    for g in ix.tu.globals.iter().filter(|g| !g.name.contains('.')) {
        let f = path_of(g.pos.file);
        let (kind, rank) = if f.starts_with("build/include/kit") { (CompletionKind::Kit, 3) } else if f == path { (CompletionKind::Global, 1) } else { (CompletionKind::Global, 2) };
        items.push(item(&g.name, &g.name, type_name(&g.ty, ss, es), kind, rank));
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for f in &ix.tu.funcs {
        seen.insert(&f.name);
        let params: Vec<String> = f.params.iter().map(|i| f.locals[*i as usize].name.clone()).collect();
        let rank = if path_of(f.pos.file) == path { 1 } else { 2 };
        items.push(item(&f.name, &format!("{}(", f.name), fn_text(&f.name, &f.ty, ix, Some(params)), CompletionKind::Function, rank));
    }
    for d in ix.tu.fdecls.iter().filter(|d| !seen.contains(d.name.as_str()) && !d.name.starts_with("__")) {
        let f = path_of(d.pos.file);
        let kit = f.starts_with("build/include/kit");
        let detail = if f.starts_with("build/") {
            let t = &ix.files[d.pos.file as usize].1;
            let mut s = ci.lines[d.pos.file as usize].line(t, d.pos.line as usize - 1).trim().to_string();
            if let Some(c) = &d.contract
                && let Some(cost) = c.split(" cost ").nth(1)
            {
                s = format!("{s}  [{} T]", cost.split(' ').next().unwrap_or(""));
            }
            s
        } else {
            fn_text(&d.name, &d.ty, ix, None)
        };
        let (kind, rank) = if kit { (CompletionKind::Kit, 3) } else { (CompletionKind::Function, 2) };
        items.push(item(&d.name, &format!("{}(", d.name), detail, kind, rank));
    }
    for e in es {
        for (n, v) in &e.values {
            items.push(item(n, n, format!("= {v}"), CompletionKind::Constant, 2));
        }
    }
    for (n, (f, _, v)) in &ci.macros {
        if n.starts_with("__") {
            continue;
        }
        let (kind, rank) = if f.starts_with("build/include/kit") { (CompletionKind::Kit, 3) } else { (CompletionKind::Macro, 2) };
        items.push(item(n, n, v.clone(), kind, rank));
    }
    for d in u.defs.iter().filter(|d| d.kind == SymbolKind::Typedef) {
        items.push(item(&d.name, &d.name, "typedef".into(), CompletionKind::Type, 3));
    }
    for k in KEYWORDS {
        items.push(item(k, k, "keyword".into(), CompletionKind::Keyword, 4));
    }
    sort_items(&mut items, &prefix);
    Completions { replace, items }
}

/// What a successful build knows: symbol addresses, each compiled line's
/// bytes and T-states (as `Build::listing` sums them), each hand-written
/// asm line's address and bytes.
pub(crate) fn facts(pb: &zxc::project::ProjectBuild) -> BuildFacts {
    let b = &pb.build;
    let mut f = BuildFacts { symbols: b.assembly.symbols.iter().cloned().collect(), ..BuildFacts::default() };
    let mut at: HashMap<usize, (u16, usize)> = HashMap::new();
    for l in &b.assembly.listing {
        match b.origins.get(l.line.wrapping_sub(1)) {
            Some(zxc::Origin::Code(i)) => {
                at.insert(*i, (l.address, l.bytes.len()));
            }
            Some(zxc::Origin::Asm { file, line }) if !l.bytes.is_empty() => {
                if let Some(src) = b.asm_sources.get(*file) {
                    f.asm.insert((normalise(&src.path), line - 1), (l.address, l.bytes.clone()));
                }
            }
            _ => {}
        }
    }
    for (i, l) in b.backend.code.iter().enumerate() {
        if l.loc.is_none() {
            continue;
        }
        let Some(file) = b.module.files.get(l.loc.file as usize) else { continue };
        let zxc_z80::Item::Inst(m) = &l.item else { continue };
        let Some(c) = m.try_cost() else { continue };
        let bytes = at.get(&i).map_or(0, |x| x.1) as u32;
        let e = f.lines.entry((normalise(&file.path), l.loc.line - 1)).or_insert(LineCost { line: l.loc.line - 1, bytes: 0, t: 0, t_not: 0, contended: None, text: String::new() });
        e.bytes += bytes;
        e.t += c.t.max(c.t_not) as u32;
        e.t_not += c.t.min(c.t_not) as u32;
    }
    // S6: every byte of each function on a line (zxc::memmap).
    let (lines, functions) = zxc::memmap::source_bytes(b);
    for l in lines.iter().filter(|l| l.line > 0) {
        let e = f.bytes.entry(normalise(&l.file)).or_default();
        match e.lines.iter_mut().find(|x| x.0 == l.line - 1) {
            Some(x) => x.1 += l.bytes,
            None => e.lines.push((l.line - 1, l.bytes)),
        }
    }
    for fb in functions.iter().filter(|x| x.line > 0) {
        f.bytes.entry(normalise(&fb.file)).or_default().functions.push(crate::FunctionSize {
            name: fb.name.clone(),
            line: fb.line - 1,
            last: fb.last.max(fb.line) - 1,
            bytes: fb.bytes,
            bank: fb.bank,
            addr: fb.addr,
        });
    }
    for e in f.bytes.values_mut() {
        e.lines.sort();
        e.functions.sort_by_key(|x| x.line);
    }
    f
}

#[allow(dead_code)]
fn _rc(_: Rc<str>) {}
