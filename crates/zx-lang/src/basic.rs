//! BASIC: the real preprocessor, lexer and parser (`zxc_basic`) for the
//! definitions (SUB/FUNCTION and their parameters, DIM, CONST, TYPE
//! records and fields, labels and line numbers, DECLAREs of the Kit's
//! bindings); references from the lexer's tokens, resolved by scope;
//! diagnostics from the full front end (parse and lower).

use std::collections::HashMap;

use zx_pack::include::normalise;
use zxc_basic::ast::{Item, Stmt, TypeName};
use zxc_basic::lex::{Kw, Tok, Token};

use crate::project::{GENERATED, Project};
use crate::text::{Lines, hash, word_at};
use crate::*;

pub(crate) struct BInfo {
    /// SUB/FUNCTION line ranges (file path, first, last 0-based line, name).
    pub funcs: Vec<(String, u32, u32, String)>,
    /// The TYPE of record variables and parameters, by their key.
    pub var_types: HashMap<String, String>,
    /// Each TYPE's fields: (name, detail).
    pub records: HashMap<String, Vec<(String, String)>>,
}

fn record_of(t: Option<TypeName>) -> Option<String> {
    match t? {
        TypeName::Record(id) | TypeName::RecPtr(id) => Some(zxc_basic::ast::type_ident(id)),
        _ => None,
    }
}

fn include_fn<'a>(p: &'a Project) -> impl Fn(&str, bool) -> Option<String> + 'a {
    move |name: &str, system: bool| {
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

pub(crate) fn options(p: &Project) -> zxc_basic::Options {
    let mut bo = p.options.basic.clone();
    bo.defines.extend(p.options.defines.iter().cloned());
    bo.rom = p.kit.is_none();
    if let Some(m) = &p.manifest {
        bo.main_program = Lang::of(&m.source) == Lang::Basic;
    }
    bo
}

fn tname(t: Option<TypeName>) -> String {
    t.map(|t| match t {
        TypeName::Record(id) => zxc_basic::ast::type_ident(id),
        // As written: `p AS pt PTR` (U7.4: signature help, the @rec fix).
        TypeName::RecPtr(id) => format!("{} PTR", zxc_basic::ast::type_ident(id)),
        t => zxc_basic::parse::type_name_str(t).to_string(),
    })
    .unwrap_or_else(|| "Float".into())
}

pub(crate) fn analyse(p: &Project, path: &str) -> Unit {
    let mut u = Unit::default();
    let Some(text) = p.text(path) else { return u };
    let opts = options(p);
    let inc = include_fn(p);
    // Diagnostics: the full front end.
    let src = zxc_basic::Source { path, text: &text };
    let ds = match zxc_basic::compile(&[src], &inc, &opts) {
        Ok(o) => o.warnings,
        Err(ds) => ds,
    };
    for d in ds.iter().filter(|d| !d.is_extension()) {
        let sev = if d.is_error() { Severity::Error } else { Severity::Warning };
        let mut m = d.message.clone();
        for n in &d.notes {
            m.push_str(&format!("\nnote: {n}"));
        }
        u.diags.push(p.diag_at(&map_path(&d.file), d.line, d.col, sev, m, d.code.map(str::to_string), "basic"));
    }
    // Symbols: preprocess, lex and parse as `zxc_basic::parse_source`.
    let lib = |name: &str, system: bool| -> Option<String> {
        if system && let Some(t) = zxc_basic::library_include(name) {
            return Some(t.to_string());
        }
        inc(name, system)
    };
    let mut pp = zxc_basic::pp::Pp::new(&lib);
    for (n, v) in &opts.defines {
        pp.define(n, v);
    }
    pp.define("__ZXC__", "1");
    pp.run_file(path, &text);
    let files = std::mem::take(&mut pp.files);
    let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    let paths: Vec<String> = names.iter().map(|n| map_path(n)).collect();
    u.deps.push((path.to_string(), hash(&text)));
    for (i, (_, t)) in files.iter().enumerate().skip(1) {
        if !paths[i].starts_with('<') {
            u.deps.push((paths[i].clone(), hash(t)));
        }
    }
    let lx = zxc_basic::lex::Lexer::new(&pp.out).run();
    let toks: Vec<Token> = lx.toks.clone();
    let mut parser = zxc_basic::parse::Parser::new(lx.toks, &names);
    let prog = parser.program();
    let ic = opts.ignore_case || opts.sinclair;
    let norm = |n: &str| if ic { n.to_ascii_lowercase() } else { n.to_string() };
    let lcache: Vec<Lines> = files.iter().map(|(_, t)| Lines::new(t)).collect();
    // The identifier token named `name` at or after (file, line, col).
    let find_tok = |file: u32, line: u32, col: u32, name: &str| -> Option<&Token> {
        toks.iter().find(|t| t.file == file && t.line == line && t.col >= col && matches!(&t.tok, Tok::Ident(n, _) if n.eq_ignore_ascii_case(name)))
    };
    let tok_len = |t: &Token| -> u32 {
        match &t.tok {
            Tok::Ident(n, d) => n.len() as u32 + *d as u32,
            Tok::Int(v) => v.to_string().len() as u32,
            _ => 1,
        }
    };
    let mut globals: HashMap<String, String> = HashMap::new(); // name -> key
    let mut locals: HashMap<(String, String), String> = HashMap::new(); // (func, name) -> key
    let mut records: HashMap<String, Vec<String>> = HashMap::new();
    let mut var_types: HashMap<String, String> = HashMap::new();
    let mut fields_of: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut funcs_info = Vec::new();
    let add = |u: &mut Unit, key: String, name: &str, kind: SymbolKind, loc: zxc_ir::Loc, detail: String, decl: bool, container: Option<String>| {
        if let Some(t) = find_tok(loc.file, loc.line, loc.col, name).or_else(|| find_tok(loc.file, loc.line, 0, name)) {
            let len = tok_len(t);
            u.add_def(Def { key, name: name.to_string(), kind, path: paths[t.file as usize].clone(), line: t.line - 1, col: t.col - 1, len, detail, decl, container });
        }
    };
    fn walk(stmts: &[Stmt], out: &mut Vec<Stmt>) {
        for s in stmts {
            out.push(s.clone());
            match s {
                Stmt::If(arms, els, _) => {
                    for (_, b) in arms {
                        walk(b, out);
                    }
                    if let Some(b) = els {
                        walk(b, out);
                    }
                }
                Stmt::For { body, .. } | Stmt::While(_, body, _) | Stmt::Do { body, .. } => walk(body, out),
                _ => {}
            }
        }
    }
    #[allow(clippy::type_complexity)]
    let stmt_defs = |u: &mut Unit,
                     stmts: &[Stmt],
                     func: Option<&str>,
                     globals: &mut HashMap<String, String>,
                     locals: &mut HashMap<(String, String), String>,
                     records: &mut HashMap<String, Vec<String>>,
                     var_types: &mut HashMap<String, String>,
                     fields_of: &mut HashMap<String, Vec<(String, String)>>| {
        let mut all = Vec::new();
        walk(stmts, &mut all);
        for s in &all {
            let mut var = |u: &mut Unit, name: &str, kind: SymbolKind, loc: zxc_ir::Loc, detail: String| {
                let key = match func {
                    Some(f) => format!("b:{path}:{f}:{}", norm(name)),
                    None => format!("bg:{}", norm(name)),
                };
                let fresh = match func {
                    Some(f) => locals.insert((f.to_string(), norm(name)), key.clone()).is_none(),
                    None => globals.insert(norm(name), key.clone()).is_none(),
                };
                if fresh {
                    add(u, key, name, kind, loc, detail, false, func.map(str::to_string));
                }
            };
            match s {
                Stmt::Dim(d, _) => {
                    for v in &d.vars {
                        if let Some(r) = record_of(d.ty) {
                            let key = match func {
                                Some(f) => format!("b:{path}:{f}:{}", norm(&v.name)),
                                None => format!("bg:{}", norm(&v.name)),
                            };
                            var_types.insert(key, norm(&r));
                        }
                        let arr = if v.bounds.is_some() { "()" } else { "" };
                        var(u, &v.name, SymbolKind::Variable, v.loc, format!("DIM {}{arr} AS {}", v.name, tname(d.ty)));
                    }
                }
                Stmt::Const(n, t, e, l) => var(u, n, SymbolKind::Const, *l, format!("CONST {n} AS {} = {}", tname(*t), e.text())),
                Stmt::Label(n, l) => {
                    let key = format!("bl:{path}:{}", norm(n));
                    globals.insert(format!("#{}", norm(n)), key.clone());
                    if n.chars().all(|c| c.is_ascii_digit()) {
                        if let Some(t) = toks.iter().find(|t| t.file == l.file && t.line == l.line && t.first) {
                            u.add_def(Def { key, name: n.clone(), kind: SymbolKind::LineLabel, path: paths[t.file as usize].clone(), line: t.line - 1, col: t.col - 1, len: tok_len(t), detail: format!("line {n}"), decl: false, container: func.map(str::to_string) });
                        }
                    } else {
                        add(u, key, n, SymbolKind::LineLabel, *l, format!("{n}:"), false, func.map(str::to_string));
                    }
                }
                Stmt::TypeDecl(n, fields, l) => {
                    add(u, format!("bt:{}", norm(n)), n, SymbolKind::Record, *l, format!("TYPE {n} ({} fields)", fields.len()), false, None);
                    records.insert(norm(n), fields.iter().map(|f| norm(&f.name)).collect());
                    fields_of.insert(norm(n), fields.iter().map(|f| (f.name.clone(), format!("{} AS {}", f.name, tname(Some(f.ty))))).collect());
                    for f in fields {
                        add(u, format!("bf:{}:{}", norm(n), norm(&f.name)), &f.name, SymbolKind::Field, f.loc, format!("{} AS {}", f.name, tname(Some(f.ty))), false, Some(format!("TYPE {n}")));
                    }
                }
                _ => {}
            }
        }
    };
    for it in &prog.items {
        match it {
            Item::Func(f) => {
                let ps: Vec<String> = f.params.iter().map(|p| format!("{}{} AS {}", if p.byref { "BYREF " } else { "" }, p.name, tname(p.ty))).collect();
                let kw = if f.is_function { "FUNCTION" } else { "SUB" };
                let ret = if f.is_function { format!(" AS {}", tname(f.ret)) } else { String::new() };
                let key = format!("g:{}", f.name);
                globals.insert(norm(&f.name), key.clone());
                add(&mut u, key, &f.name, SymbolKind::Function, f.loc, format!("{kw} {}({}){ret}", f.name, ps.join(", ")), false, None);
                for prm in &f.params {
                    let k = format!("b:{path}:{}:{}", f.name, norm(&prm.name));
                    locals.insert((f.name.clone(), norm(&prm.name)), k.clone());
                    add(&mut u, k, &prm.name, SymbolKind::Parameter, prm.loc, format!("{} AS {}", prm.name, tname(prm.ty)), false, Some(f.name.clone()));
                }
                for prm in &f.params {
                    if let Some(r) = record_of(prm.ty) {
                        var_types.insert(format!("b:{path}:{}:{}", f.name, norm(&prm.name)), norm(&r));
                    }
                }
                stmt_defs(&mut u, &f.body, Some(&f.name), &mut globals, &mut locals, &mut records, &mut var_types, &mut fields_of);
                let file = paths.get(f.loc.file as usize).cloned().unwrap_or_default();
                funcs_info.push((file, f.loc.line - 1, f.end_loc.line.max(f.loc.line) - 1, f.name.clone()));
            }
            Item::Declare(d) => {
                let routine = d.contract.as_deref().and_then(|c| {
                    let n: String = c.chars().take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_').collect();
                    (!n.is_empty()).then_some(n)
                });
                let key = format!("g:{}", routine.unwrap_or_else(|| d.name.clone()));
                globals.insert(norm(&d.name), key.clone());
                let ps: Vec<String> = d.params.iter().map(|p| format!("{} AS {}", p.name, tname(p.ty))).collect();
                let kw = if d.is_function { "FUNCTION" } else { "SUB" };
                let ret = if d.is_function { format!(" AS {}", tname(d.ret)) } else { String::new() };
                add(&mut u, key, &d.name, SymbolKind::Function, d.loc, format!("DECLARE {kw} {}({}){ret}", d.name, ps.join(", ")), true, None);
            }
            Item::Extern(name, _, ty, label, loc) => {
                let key = format!("g:{label}");
                globals.insert(norm(name), key.clone());
                add(&mut u, key, name, SymbolKind::Variable, *loc, format!("DECLARE EXTERN {name} AS {} AT \"{label}\"", tname(Some(*ty))), true, None);
            }
            Item::Stmt(s) => stmt_defs(&mut u, std::slice::from_ref(s), None, &mut globals, &mut locals, &mut records, &mut var_types, &mut fields_of),
        }
    }
    // References: every identifier token, resolved by scope.
    let func_of = |file: &str, line: u32| funcs_info.iter().find(|(f, a, b, _)| f == file && *a <= line && line <= *b).map(|x| x.3.clone());
    for (i, t) in toks.iter().enumerate() {
        let f = &paths[t.file as usize];
        if f.starts_with('<') || lcache.get(t.file as usize).is_none() {
            continue;
        }
        let prev = if i > 0 { Some(&toks[i - 1].tok) } else { None };
        let (name, key) = match &t.tok {
            Tok::Ident(n, _) => {
                let nn = norm(n);
                if matches!(prev, Some(Tok::Sym("."))) {
                    // The record of the variable before the dot (`plane.x`,
                    // `inst(i).x`), else the first TYPE with that field.
                    let base = match toks.get(i.wrapping_sub(2)).map(|t| &t.tok) {
                        Some(Tok::Ident(b, _)) => Some(norm(b)),
                        Some(Tok::Sym(")")) => base_of_call(&toks, i - 1).map(|b| norm(&b)),
                        _ => None,
                    };
                    let fun = func_of(f, t.line - 1);
                    let rec = base
                        .and_then(|b| {
                            let lk = fun.as_ref().and_then(|fu| locals.get(&(fu.clone(), b.clone())));
                            let k = lk.cloned().or_else(|| globals.get(&b).cloned())?;
                            var_types.get(&k).cloned()
                        })
                        .filter(|r| records.get(r).is_some_and(|fs| fs.contains(&nn)))
                        .or_else(|| records.iter().find(|(_, fs)| fs.contains(&nn)).map(|(r, _)| r.clone()))
                        .unwrap_or_default();
                    (n.clone(), format!("bf:{rec}:{nn}"))
                } else if matches!(prev, Some(Tok::Kw(Kw::Goto | Kw::Gosub | Kw::Restore | Kw::To))) && globals.contains_key(&format!("#{nn}")) {
                    (n.clone(), globals[&format!("#{nn}")].clone())
                } else if let Some(fun) = func_of(f, t.line - 1)
                    && let Some(k) = locals.get(&(fun, nn.clone()))
                {
                    (n.clone(), k.clone())
                } else if let Some(k) = globals.get(&nn) {
                    (n.clone(), k.clone())
                } else if records.contains_key(&nn) {
                    (n.clone(), format!("bt:{nn}"))
                } else if t.first && toks.get(i + 1).is_some_and(|x| x.tok == Tok::Sym(":")) {
                    continue;
                } else {
                    // An implicit variable: its first use defines it.
                    let key = match func_of(f, t.line - 1) {
                        Some(fun) => format!("b:{path}:{fun}:{nn}"),
                        None => format!("bg:{nn}"),
                    };
                    globals.insert(nn.clone(), key.clone());
                    u.add_def(Def { key: key.clone(), name: n.clone(), kind: SymbolKind::Variable, path: f.clone(), line: t.line - 1, col: t.col - 1, len: tok_len(t), detail: format!("{n} (implicit)"), decl: false, container: func_of(f, t.line - 1) });
                    continue;
                }
            }
            Tok::Int(v) if matches!(prev, Some(Tok::Kw(Kw::Goto | Kw::Gosub | Kw::Restore | Kw::To | Kw::Then))) => {
                let nn = v.to_string();
                match globals.get(&format!("#{nn}")) {
                    Some(k) => (nn, k.clone()),
                    None => continue,
                }
            }
            _ => continue,
        };
        let already = u.occ.iter().any(|o| o.def && o.path == *f && o.line == t.line - 1 && o.col == t.col - 1);
        if !already {
            let _ = &name;
            u.add_ref(key, f, t.line - 1, t.col - 1, tok_len(t));
        }
    }
    u.basic = Some(BInfo { funcs: funcs_info, var_types, records: fields_of });
    u
}

/// `name(...)` before the token at `dot` (a `.`): `name`.
fn base_of_call(toks: &[Token], dot: usize) -> Option<String> {
    let mut depth = 0i32;
    let mut j = dot;
    while j > 0 {
        j -= 1;
        match &toks[j].tok {
            Tok::Sym(")") => depth += 1,
            Tok::Sym("(") => {
                depth -= 1;
                if depth == 0 {
                    return match toks.get(j.checked_sub(1)?).map(|t| &t.tok) {
                        Some(Tok::Ident(n, _)) => Some(n.clone()),
                        _ => None,
                    };
                }
            }
            _ => {}
        }
    }
    None
}

const KEYWORDS: &[&str] = &[
    "PRINT", "LET", "DIM", "CONST", "IF", "THEN", "ELSE", "ELSEIF", "END IF", "FOR", "TO", "STEP", "NEXT", "WHILE", "WEND", "DO", "LOOP",
    "UNTIL", "EXIT", "CONTINUE", "GO TO", "GO SUB", "SUB", "END SUB", "FUNCTION", "END FUNCTION", "RETURN", "DECLARE", "BYVAL", "BYREF",
    "AS", "AT", "INK", "PAPER", "BRIGHT", "FLASH", "INVERSE", "OVER", "CLS", "BORDER", "PAUSE", "BEEP", "POKE", "OUT", "RANDOMIZE",
    "STOP", "ASM", "END ASM", "AND", "OR", "NOT", "XOR", "MOD", "SHL", "SHR", "Byte", "UByte", "Integer", "UInteger", "Long", "ULong",
    "Fixed", "Float", "String", "TYPE", "END TYPE", "DATA", "READ", "RESTORE", "PLOT", "DRAW", "CIRCLE", "PEEK", "CAST",
];

pub(crate) fn complete(p: &mut Project, path: &str, text: &str, lines: &Lines, off: usize) -> Completions {
    let (ws, we) = word_at(text, off, b"$").unwrap_or((off, off));
    let ws = ws.min(off);
    let prefix = text[ws..off].to_string();
    let pos = lines.pos_of(text, ws);
    let ls = lines.offset(pos.line as usize, 0);
    let replace = lines.span(text, pos.line as usize, ws - ls, we - ws);
    let mut items = Vec::new();
    let it = |l: &str, d: String, k: CompletionKind, r: u32| Completion { label: l.to_string(), insert: l.to_string(), detail: d, kind: k, rank: r };
    let after_dot = ws > 0 && text.as_bytes()[ws - 1] == b'.';
    if let Some(key) = p.cached_unit(path)
        && let Some(u) = p.unit(&key)
    {
        // `var.`: the fields of var's TYPE.
        if after_dot
            && let Some(b) = &u.basic
        {
            let mut e = ws - 1;
            if e > 0 && text.as_bytes()[e - 1] == b')' {
                let mut depth = 0;
                while e > 0 {
                    e -= 1;
                    match text.as_bytes()[e] {
                        b')' => depth += 1,
                        b'(' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            if let Some((s0, e0)) = word_at(text, e, b"$") {
                let l = lines.pos_of(text, s0).line;
                let lstart = lines.offset(l as usize, 0);
                let col = (s0 - lstart) as u32;
                let var = u.occ.iter().find(|o| o.path == path && o.line == l && o.col == col && o.len as usize == e0 - s0).map(|o| o.key.clone());
                if let Some(fields) = var.and_then(|k| b.var_types.get(&k)).and_then(|r| b.records.get(r)) {
                    for (n, d) in fields {
                        items.push(it(n, d.clone(), CompletionKind::Field, 0));
                    }
                    sort_items(&mut items, &prefix);
                    return Completions { replace, items };
                }
            }
        }
        let func = u.basic.as_ref().and_then(|b| b.funcs.iter().find(|(f, a, b, _)| f == path && *a <= pos.line && pos.line <= *b).map(|x| x.3.clone()));
        for d in &u.defs {
            let (k, r) = match d.kind {
                SymbolKind::Field if after_dot => (CompletionKind::Field, 0),
                _ if after_dot => continue,
                SymbolKind::Parameter | SymbolKind::Variable | SymbolKind::Const if d.container.is_some() => {
                    if d.container != func {
                        continue;
                    }
                    (if d.kind == SymbolKind::Parameter { CompletionKind::Parameter } else { CompletionKind::Local }, 0)
                }
                SymbolKind::Variable | SymbolKind::Const => (if d.path.starts_with("build/include/kit") { CompletionKind::Kit } else { CompletionKind::Global }, if d.path.starts_with("build/") { 3 } else { 1 }),
                SymbolKind::Function => (if d.path.starts_with("build/include/kit") { CompletionKind::Kit } else { CompletionKind::Function }, if d.path.starts_with("build/") { 3 } else { 1 }),
                SymbolKind::Record => (CompletionKind::Type, 2),
                SymbolKind::LineLabel => (CompletionKind::Label, 2),
                _ => continue,
            };
            items.push(it(&d.name, d.detail.clone(), k, r));
        }
    }
    if !after_dot {
        for k in KEYWORDS {
            items.push(it(k, "keyword".into(), CompletionKind::Keyword, 4));
        }
    }
    sort_items(&mut items, &prefix);
    Completions { replace, items }
}
