//! Debug info (`.fdbg`) for a build: the backend's per-line records and
//! the assembler listing's addresses become the line table, functions,
//! scopes, variable locations, unwind rows and call sites. Hand-written
//! assembler gets a line table and one function per routine (`;@`
//! contracts give their signatures).

use std::collections::{BTreeMap, HashMap};

use zxc_contract::CType;
use zxc_debug::{
    Addr, CallSite, Chunk, DebugInfo, FileId, FrameKind, FrameReg, Function, Lang, LineRow, LocRange, Location, Scope, ScopeId,
    ScopeKind, SymKind, Symbol, Type, UnwindRow, Variable, fnv64,
};
use zxc_z80::{Event, Frame, Item, VarLoc};

use crate::{Build, Origin};

fn flat(a: u16) -> Addr {
    Addr::flat(a)
}

/// A static's source name: `count.2` -> `count`.
fn source_name(n: &str) -> &str {
    match n.rsplit_once('.') {
        Some((a, b)) if !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()) => a,
        _ => n,
    }
}

fn ctype(t: &CType) -> Type {
    let int = |name: &str, size: u8, signed: bool| Type::Int { name: name.into(), size, signed };
    match t {
        CType::U8 => int("u8", 1, false),
        CType::I8 => int("i8", 1, true),
        CType::U16 => int("u16", 2, false),
        CType::I16 => int("i16", 2, true),
        CType::U32 => int("u32", 4, false),
        CType::I32 => int("i32", 4, true),
        CType::Bool => Type::Bool,
        CType::Char => Type::Char { signed: false },
        CType::Ptr(_) | CType::Fn | CType::Callback(_) => Type::Pointer { to: None },
        CType::Fixed => Type::Fixed,
        CType::Fixed8 { signed } => Type::Fixed8 { signed: *signed },
        CType::Float => Type::Float,
        // Records and arrays: see `data_type`.
        CType::Struct(_) | CType::Array(..) => Type::Pointer { to: None },
    }
}

/// The debug type of a `;@ var` or field (records laid out from the
/// assembled EQUs).
fn data_type(
    d: &mut DebugInfo,
    t: &CType,
    records: &[zxc_contract::bind::Record],
    value: &dyn Fn(&str) -> Option<i64>,
    depth: u32,
) -> zxc_debug::TypeId {
    let rec = |n: &str| records.iter().find(|r| r.name == n);
    let ty = match t {
        CType::Struct(n) if depth < 8 && rec(n).is_some() => {
            let r = rec(n).unwrap();
            let fields = r
                .fields
                .iter()
                .map(|f| zxc_debug::Field { name: f.name.clone(), ty: data_type(d, &f.ty, records, value, depth + 1), offset: f.offset as u32 })
                .collect();
            Type::Struct { name: n.clone(), size: r.size as u32, fields, union: false }
        }
        CType::Array(e, n) => {
            let elem = data_type(d, e, records, value, depth + 1);
            let count = zxc_contract::bind::array_len(n, value).unwrap_or(0) as u32;
            Type::Array { elem, dims: vec![zxc_debug::Dim { lo: 0, count }] }
        }
        CType::Ptr(Some(n)) if depth < 8 => {
            let inner = match CType::parse(n) {
                Some(s) => Some(data_type(d, &s, records, value, depth + 1)),
                None if rec(n).is_some() => Some(data_type(d, &CType::Struct(n.clone()), records, value, depth + 1)),
                None => None,
            };
            Type::Pointer { to: inner }
        }
        t => ctype(t),
    };
    d.add_type(ty)
}

/// A record's 16.8 fields (`;@ field x:i16.8`) bind in C and BASIC as
/// their parts, `x_frac` (the fraction byte) and `x` (the integer part,
/// one byte on); in those languages' record types the debugger shows `x`
/// as the 16.8 value at the fraction's offset (`x_frac` stays, a byte).
fn fixed8_fields(d: &mut DebugInfo, records: &[zxc_contract::bind::Record]) {
    for r in records {
        for f in r.fields.iter().filter(|f| matches!(f.ty, CType::Fixed8 { .. })) {
            let CType::Fixed8 { signed } = f.ty else { continue };
            let frac = format!("{}_frac", f.name);
            let mut fx = None;
            for i in 0..d.types.len() {
                let found = {
                    let Type::Struct { name, fields, .. } = &d.types[i] else { continue };
                    if *name != r.name && *name != format!("kit_{}", r.name) {
                        continue;
                    }
                    // (C's are `int16_t`, a typedef.)
                    let size = |k: usize| d.size_of(fields[k].ty);
                    let (Some(a), Some(b)) = (fields.iter().position(|x| x.name == frac), fields.iter().position(|x| x.name == f.name)) else { continue };
                    (size(a) == 1 && size(b) == 2 && fields[b].offset == fields[a].offset + 1).then(|| (b, fields[a].offset))
                };
                let Some((b, at)) = found else { continue };
                let ty = *fx.get_or_insert_with(|| d.add_type(Type::Fixed8 { signed }));
                if let Type::Struct { fields, .. } = &mut d.types[i] {
                    fields[b].ty = ty;
                    fields[b].offset = at;
                    // In offset order (the fraction byte first).
                    fields.sort_by_key(|x| x.offset);
                }
            }
        }
    }
}

/// Is this a global label definition (`name:` or `name` in column 1)?
fn global_label(line: &str) -> Option<&str> {
    let first = line.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let end = line.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(line.len());
    let rest = line[end..].trim_start();
    if rest.starts_with(':') || rest.is_empty() || rest.starts_with(';') {
        // `name equ ...` is not a code label.
        Some(&line[..end])
    } else {
        None
    }
}

#[allow(clippy::needless_range_loop)] // line indexes run through several tables
/// The inline site of IR scope `scope` of function `fi` (`f`): the
/// innermost enclosing scope marked `inlined` (a compiled function
/// inlined there), its site created on first use with its parent site.
fn inline_site_of(
    d: &mut DebugInfo,
    memo: &mut HashMap<(usize, u32), Option<u32>>,
    ir_files: &[FileId],
    fi: usize,
    f: &zxc_ir::Function,
    scope: u32,
) -> Option<u32> {
    if let Some(s) = memo.get(&(fi, scope)) {
        return *s;
    }
    let sc = f.scopes.get(scope as usize)?;
    let parent = match sc.parent {
        Some(p) if p != scope => inline_site_of(d, memo, ir_files, fi, f, p),
        _ => None,
    };
    let site = match &sc.inlined {
        Some((callee, at)) => {
            d.inline_sites.push(zxc_debug::InlineSite {
                callee: callee.clone(),
                file: ir_files.get(at.file as usize).copied().unwrap_or(0),
                line: at.line,
                col: at.col,
                parent,
            });
            Some(d.inline_sites.len() as u32 - 1)
        }
        None => parent,
    };
    memo.insert((fi, scope), site);
    site
}

pub fn debug_info(b: &Build) -> DebugInfo {
    let mut d = DebugInfo::new(&format!("zxc {}", env!("CARGO_PKG_VERSION")), b.options.profile.name());
    d.types = b.module.types.clone();
    let m = &b.module;
    let out = &b.backend;

    // Files.
    let ir_files: Vec<FileId> = m
        .files
        .iter()
        .map(|f| {
            let text = b.c_files.iter().find(|(p, _)| *p == f.path).map_or(&[][..], |(_, t)| t.as_bytes());
            d.file(&f.path, f.lang, text)
        })
        .collect();
    let asm_files: Vec<FileId> = b.asm_sources.iter().map(|s| d.file(&s.path, Lang::Asm, s.text.as_bytes())).collect();
    // Runtime unit order determines function and scope IDs in the emitted debug file.
    let mut rt_files: BTreeMap<usize, FileId> = BTreeMap::new();

    // Address and size of every generated line.
    let mut at: Vec<Option<(u16, u16)>> = vec![None; b.origins.len()];
    for l in &b.assembly.listing {
        if let Some(x) = at.get_mut(l.line.wrapping_sub(1)) {
            *x = Some((l.address, l.bytes.len() as u16));
        }
    }
    let mut code_at: Vec<Option<(u16, u16)>> = vec![None; out.code.len()];
    for (i, o) in b.origins.iter().enumerate() {
        if let Origin::Code(k) = o {
            code_at[*k] = at[i];
        }
    }

    // Line table.
    let mut cur_file = 0;
    let mut cur_fn = 0usize;
    let mut fstarts: HashMap<usize, usize> = HashMap::new();
    let mut fends: HashMap<usize, usize> = HashMap::new();
    let mut sites: HashMap<(usize, u32), u32> = HashMap::new();
    let mut scope_sites: HashMap<(usize, u32), Option<u32>> = HashMap::new();
    for (k, l) in out.code.iter().enumerate() {
        for e in &l.events {
            match e {
                Event::FuncStart(f) => {
                    fstarts.insert(*f, k);
                    cur_file = m.functions[*f].loc.file;
                    cur_fn = *f;
                }
                Event::FuncEnd(f) => {
                    fends.insert(*f, k);
                }
                _ => {}
            }
        }
        let Some((a, n)) = code_at[k] else { continue };
        // Instructions, and inline assembler (BASIC's ASM blocks) at its
        // source lines.
        if n == 0 || !matches!(l.item, Item::Inst(_) | Item::Asm(_)) {
            continue;
        }
        let file = if l.loc.is_none() { cur_file } else { l.loc.file };
        let caller_file = ir_files.get(file as usize).copied().unwrap_or(0);
        // Compiled functions inlined here (IR scopes marked `inlined`):
        // the chain of inline sites, innermost first.
        let scope_site = m.functions.get(cur_fn).and_then(|f| inline_site_of(&mut d, &mut scope_sites, &ir_files, cur_fn, f, l.scope));
        // A hand-written routine pasted in: its own source line, in an
        // inline site (a frame of its own in the call stack).
        if let Some(Event::Inlined { callee, site, src, line }) = l.events.iter().find(|e| matches!(e, Event::Inlined { .. })) {
            let id = *sites.entry((cur_fn, *site)).or_insert_with(|| {
                d.inline_sites.push(zxc_debug::InlineSite {
                    callee: callee.clone(),
                    file: caller_file,
                    line: l.loc.line,
                    col: l.loc.col,
                    parent: scope_site,
                });
                d.inline_sites.len() as u32 - 1
            });
            d.lines.push(LineRow {
                start: flat(a),
                len: n,
                file: asm_files[*src],
                line: *line,
                col: 0,
                flags: zxc_debug::flags::STMT,
                inline: Some(id),
            });
            continue;
        }
        d.lines.push(LineRow {
            start: flat(a),
            len: n,
            file: caller_file,
            line: l.loc.line,
            col: l.loc.col,
            flags: l.flags,
            inline: scope_site,
        });
    }
    for (i, o) in b.origins.iter().enumerate() {
        let (file, line) = match *o {
            Origin::Asm { file, line } => (asm_files[file], line),
            Origin::Runtime { module, line } => {
                let f = *rt_files.entry(module).or_insert_with(|| {
                    let md = &zxc_rt::MODULES[module];
                    d.file(&format!("zxc-rt/{}.asm", md.name), Lang::Asm, md.source.as_bytes())
                });
                (f, line)
            }
            _ => continue,
        };
        let Some((a, n)) = at[i] else { continue };
        if n > 0 {
            d.lines.push(LineRow { start: flat(a), len: n, file, line, col: 0, flags: zxc_debug::flags::STMT, inline: None });
        }
    }

    // File scopes (statics).
    let file_scopes: Vec<ScopeId> = ir_files
        .iter()
        .map(|&f| d.add_scope(Scope { kind: ScopeKind::File, parent: Some(0), file: Some(f), ranges: Vec::new() }))
        .collect();

    // Compiled functions.
    for (fi, f) in m.functions.iter().enumerate() {
        let (Some(&s), Some(&e)) = (fstarts.get(&fi), fends.get(&fi)) else { continue };
        let Some((entry, _)) = code_at[s] else { continue };
        // u32: code may end exactly at 10000h.
        let end = code_at[e].map_or(entry as u32, |(a, n)| a as u32 + n as u32);
        let len = (end - entry as u32).min(0xFFFF) as u16;
        let file = ir_files.get(f.loc.file as usize).copied().unwrap_or(0);
        let prologue_end = (s..=e).find(|&k| out.code[k].flags & zxc_debug::flags::PROLOGUE_END != 0).and_then(|k| code_at[k]);
        let info = &out.funcs[fi];
        let frame = match &info.frame {
            Frame::Static { symbol, size, .. } => {
                FrameKind::Static { base: flat(b.assembly.symbol(symbol).unwrap_or(0)), size: *size }
            }
            Frame::Ix { size } => FrameKind::Ix { size: *size },
        };
        // Scopes: IR scope 0 is the function.
        let parent = file_scopes.get(f.loc.file as usize).copied().unwrap_or(0);
        let mut smap: Vec<ScopeId> = Vec::new();
        for (k, sc) in f.scopes.iter().enumerate() {
            let (kind, par) = match sc.parent {
                None => (ScopeKind::Function, parent),
                Some(p) => (ScopeKind::Block, smap.get(p as usize).copied().unwrap_or(parent)),
            };
            let ranges = if k == 0 { vec![(flat(entry), len)] } else { Vec::new() };
            smap.push(d.add_scope(Scope { kind, parent: Some(par), file: Some(file), ranges }));
        }
        if smap.is_empty() {
            smap.push(d.add_scope(Scope { kind: ScopeKind::Function, parent: Some(parent), file: Some(file), ranges: vec![(flat(entry), len)] }));
        }
        // Block scope ranges: every line of the scope or a scope inside it.
        for k in s..=e {
            let l = &out.code[k];
            let Some((a, n)) = code_at[k] else { continue };
            if n == 0 {
                continue;
            }
            let mut sc = l.scope as usize;
            while sc != 0 && sc < f.scopes.len() {
                let id = smap[sc] as usize;
                let r = &mut d.scopes[id].ranges;
                match r.last_mut() {
                    Some((st, ln)) if st.addr + *ln == a => *ln += n,
                    _ => r.push((flat(a), n)),
                }
                sc = f.scopes[sc].parent.unwrap_or(0) as usize;
            }
        }
        // Variables.
        let mut var_ids = Vec::new();
        for v in &f.vars {
            let id = d.add_variable(Variable {
                name: v.name.clone(),
                ty: v.ty,
                scope: smap.get(v.scope as usize).copied().unwrap_or(smap[0]),
                line: v.line,
                param: v.param.is_some(),
                locs: Vec::new(),
            });
            var_ids.push(id);
        }
        let resolve = |l: &VarLoc| -> Location {
            match l {
                VarLoc::Static(i) | VarLoc::Addr(i) => {
                    let base = i.sym.as_deref().map_or(Some(0), |s| b.assembly.symbol(s));
                    match base {
                        Some(x) => {
                            let a = (x as i32 + i.off) as u16;
                            if matches!(l, VarLoc::Static(_)) { Location::Static(flat(a)) } else { Location::Const(a as i64) }
                        }
                        None => Location::OptimisedOut,
                    }
                }
                VarLoc::Frame(dd) => Location::Frame(FrameReg::Ix, *dd),
                VarLoc::Const(c) => Location::Const(*c),
                VarLoc::Regs(r) => Location::Regs(r.clone()),
                VarLoc::Undef => Location::OptimisedOut,
            }
        };
        // dbg.value ranges: from each event to the next for the variable.
        let mut open: HashMap<u32, (u16, Location)> = HashMap::new();
        let mut ranged: Vec<(u32, LocRange)> = Vec::new();
        for k in s..=e {
            let l = &out.code[k];
            let Some((a, _)) = code_at[k] else { continue };
            for ev in &l.events {
                if let Event::Var { var, loc } = ev {
                    if let Some((st, lo)) = open.remove(var)
                        && a > st
                    {
                        ranged.push((*var, LocRange { range: Some((flat(st), a - st)), loc: lo }));
                    }
                    open.insert(*var, (a, resolve(loc)));
                }
            }
        }
        for (var, (st, lo)) in open {
            if end > st as u32 {
                ranged.push((var, LocRange { range: Some((flat(st), (end - st as u32).min(0xFFFF) as u16)), loc: lo }));
            }
        }
        ranged.sort_by_key(|(v, r)| (*v, r.range.map(|x| x.0)));
        for (var, r) in ranged {
            if let Some(&id) = var_ids.get(var as usize) {
                d.variables[id as usize].locs.push(r);
            }
        }
        for (var, l) in &info.declares {
            if let Some(&id) = var_ids.get(*var as usize) {
                let loc = resolve(l);
                d.variables[id as usize].locs.push(LocRange { range: None, loc });
            }
        }
        let mut params: Vec<(u32, u32)> =
            f.vars.iter().enumerate().filter_map(|(i, v)| v.param.map(|p| (p, var_ids[i]))).collect();
        params.sort();
        let ret = f.dbg_ty.and_then(|t| match d.types.get(t as usize) {
            Some(Type::Function { ret, .. }) => *ret,
            _ => None,
        });
        let lang = m.files.get(f.loc.file as usize).map_or(Lang::C, |x| x.lang);
        d.functions.push(Function {
            name: f.name.clone(),
            symbol: f.symbol.clone(),
            lang,
            entry: flat(entry),
            ranges: vec![(flat(entry), len)],
            prologue_end: prologue_end.map(|(a, _)| flat(a)),
            frame,
            contract: None,
            params: params.into_iter().map(|(_, v)| v).collect(),
            ret,
            scope: smap[0],
            file,
            line: f.loc.line,
            // zxc's own BASIC library code (`zxc/arc.bas`): stepped over.
            skip: m.files.get(f.loc.file as usize).is_some_and(|x| x.path.starts_with("zxc/")),
        });
        // Unwind rows and call sites.
        for k in s..=e {
            let l = &out.code[k];
            let Some((a, n)) = code_at[k] else { continue };
            if n == 0 {
                continue;
            }
            if let Some(c) = l.cfa {
                match d.unwind.last_mut() {
                    Some(u)
                        if u.start.addr + u.len == a
                            && u.cfa_reg == c.reg
                            && u.cfa_off == c.off
                            && u.ix_saved == c.ix_saved =>
                    {
                        u.len += n
                    }
                    _ => d.unwind.push(UnwindRow { start: flat(a), len: n, cfa_reg: c.reg, cfa_off: c.off, ix_saved: c.ix_saved }),
                }
            }
            for ev in &l.events {
                if let Event::Call { callee } = ev {
                    d.call_sites.push(CallSite {
                        addr: flat(a),
                        ret: flat(a.wrapping_add(n)),
                        callee: callee.clone(),
                        file: if l.loc.is_none() { file } else { ir_files.get(l.loc.file as usize).copied().unwrap_or(file) },
                        line: l.loc.line,
                    });
                }
            }
        }
    }
    // M11's shared stubs (`__zxc_olN`, zxc_z80::outline): compiler code
    // between functions, shown as "(compact code)" and stepped over.
    for (k, l) in out.code.iter().enumerate() {
        let Item::Label(s) = &l.item else { continue };
        if !s.starts_with("__zxc_ol") {
            continue;
        }
        let Some((a, _)) = (k..out.code.len()).find_map(|j| code_at[j].filter(|x| x.1 > 0)) else { continue };
        let mut end = a;
        for j in k + 1..out.code.len() {
            if matches!(out.code[j].item, Item::Label(_)) || out.code[j].events.iter().any(|e| matches!(e, Event::FuncStart(_))) {
                break;
            }
            if let Some((x, n)) = code_at[j] {
                end = end.max(x.wrapping_add(n));
            }
        }
        let len = end.wrapping_sub(a);
        let file = ir_files.first().copied().unwrap_or(0);
        let scope = d.add_scope(Scope { kind: ScopeKind::Function, parent: Some(0), file: Some(file), ranges: vec![(flat(a), len)] });
        d.functions.push(Function {
            name: "(compact code)".into(),
            symbol: s.clone(),
            lang: Lang::Asm,
            entry: flat(a),
            ranges: vec![(flat(a), len)],
            prologue_end: None,
            frame: FrameKind::None,
            contract: None,
            params: Vec::new(),
            ret: None,
            scope,
            file,
            line: 0,
            skip: true,
        });
    }

    // Globals. (A binding of asm data, `extern ... __at(addr)` from kit.h
    // or asm.h, is addressed by its value, so its alias line `_kit_act
    // equ ACT` is stripped when nothing names it: its address is the
    // alias target's.)
    let alias = |sym: &str| {
        b.asm_sources
            .iter()
            .filter(|s| s.path.ends_with("build/kit-names.asm") || s.path.ends_with("build/asm-names.asm"))
            .flat_map(|s| s.text.lines())
            .find_map(|l| l.strip_prefix(sym)?.strip_prefix(" equ ").and_then(|t| b.assembly.symbol(t.trim())))
    };
    for g in &m.globals {
        let Some((ty, loc)) = &g.dbg else { continue };
        let Some(a) = b.assembly.symbol(&g.symbol).or_else(|| if g.external { alias(&g.symbol) } else { None }) else { continue };
        let scope = if g.internal { file_scopes.get(loc.file as usize).copied().unwrap_or(0) } else { 0 };
        d.add_variable(Variable {
            name: source_name(&g.name).to_string(),
            ty: *ty,
            scope,
            line: loc.line,
            param: false,
            locs: vec![LocRange { range: None, loc: Location::Static(flat(a)) }],
        });
    }

    // Hand-written routines: user sources (every global label) and the
    // runtime (routines with contracts, skipped when stepping).
    let mut sources: Vec<(Option<usize>, Option<usize>, &str, FileId)> = Vec::new();
    for (i, s) in b.asm_sources.iter().enumerate() {
        sources.push((Some(i), None, &s.text, asm_files[i]));
    }
    for (&k, &f) in &rt_files {
        sources.push((None, Some(k), zxc_rt::MODULES[k].source, f));
    }
    // Records (`;@ struct`) of every source, laid out with the assembled
    // values of their sizes and offsets.
    let structs: Vec<zxc_contract::StructDecl> =
        sources.iter().flat_map(|(_, _, text, _)| zxc_contract::parse_source(text).structs).collect();
    let value = |n: &str| b.assembly.symbol(n).map(|v| v as i64);
    let (records, _) = zxc_contract::bind::records(&structs, &value);
    fixed8_fields(&mut d, &records);
    for (asm_i, rt_i, text, fid) in sources {
        let decl = zxc_contract::parse_source(text);
        // Addresses of this source's lines.
        let lines: Vec<(u32, u16, u16)> = b
            .origins
            .iter()
            .enumerate()
            .filter_map(|(i, o)| {
                let line = match *o {
                    Origin::Asm { file, line } if Some(file) == asm_i => line,
                    Origin::Runtime { module, line } if Some(module) == rt_i => line,
                    _ => return None,
                };
                at[i].map(|(a, n)| (line, a, n))
            })
            .collect();
        let Some(file_end) = lines.iter().map(|&(_, a, n)| a as u32 + n as u32).max() else { continue };
        let mut labels: Vec<(String, u16, u32)> = Vec::new();
        for (n, l) in text.lines().enumerate() {
            if let Some(name) = global_label(l)
                && let Some(a) = b.assembly.symbol(name)
                && lines.iter().any(|&(ln, _, _)| ln == n as u32 + 1)
            {
                labels.push((name.to_string(), a, n as u32 + 1));
            }
        }
        labels.sort_by_key(|x| x.1);
        for (i, (name, a, line)) in labels.iter().enumerate() {
            let c = decl.contract(name);
            if rt_i.is_some() && c.is_none() {
                continue;
            }
            // Data labels (no code after them) are variables, not functions.
            let is_var = decl.vars.iter().any(|v| v.label() == *name);
            if is_var {
                continue;
            }
            // In the runtime a routine runs on over its helpers (labels
            // without a contract) to the next routine, so stepping skips
            // them too.
            let next = if rt_i.is_some() {
                labels[i + 1..].iter().find(|x| decl.contract(&x.0).is_some())
            } else {
                labels.get(i + 1)
            };
            let end = next.map_or(file_end, |x| x.1 as u32).max(*a as u32);
            let len = (end - *a as u32).min(0xFFFF) as u16;
            let scope = d.add_scope(Scope { kind: ScopeKind::Function, parent: Some(0), file: Some(fid), ranges: vec![(flat(*a), len)] });
            d.functions.push(Function {
                name: name.clone(),
                symbol: name.clone(),
                lang: Lang::Asm,
                entry: flat(*a),
                ranges: vec![(flat(*a), len)],
                prologue_end: None,
                frame: FrameKind::None,
                contract: c.map(|c| c.to_line()),
                params: Vec::new(),
                ret: None,
                scope,
                file: fid,
                line: *line,
                // zxc's own copy of the Kit's pixel routines too.
                skip: rt_i.is_some() || asm_i.is_some_and(|k| b.asm_sources[k].path.starts_with("zxc/")),
            });
        }
        // `;@ var` declarations.
        // (Named by the asm's label: `;@ var spr:sprite[8] at SPR_TAB` is
        // SPR_TAB here; kit.h's `kit_spr` is the C binding of it.)
        for v in &decl.vars {
            if let Some(a) = b.assembly.symbol(v.label()) {
                let ty = data_type(&mut d, &v.ty, &records, &value, 0);
                // A C or BASIC binding of the same data (`extern` from
                // asm.h, `DECLARE EXTERN ... AT` from asm.bas) takes the
                // declared type: records and arrays the language cannot
                // describe yet must not show as a wrong scalar.
                let here = vec![LocRange { range: None, loc: Location::Static(flat(a)) }];
                if let Some(x) = d.variables.iter_mut().find(|x| x.scope == 0 && x.locs == here && x.name.eq_ignore_ascii_case(v.label())) {
                    x.ty = ty;
                    continue;
                }
                d.add_variable(Variable {
                    name: v.label().to_string(),
                    ty,
                    scope: 0,
                    line: v.line as u32,
                    param: false,
                    locs: vec![LocRange { range: None, loc: Location::Static(flat(a)) }],
                });
            }
        }
    }

    // Symbols.
    let data_syms: Vec<&str> = m.globals.iter().map(|g| g.symbol.as_str()).collect();
    for (name, a) in &b.assembly.symbols {
        if name.contains('.') {
            continue;
        }
        let g = m.globals.iter().find(|g| g.symbol == *name);
        let kind = if data_syms.contains(&name.as_str()) || name.starts_with("__zxc_") && !d.functions.iter().any(|f| f.symbol == *name) {
            SymKind::Data
        } else if name.starts_with("__f") {
            SymKind::Const
        } else if b.assembly.bytes_at(*a).is_some() {
            SymKind::Code
        } else {
            SymKind::Const
        };
        d.symbols.push(Symbol { name: name.clone(), addr: flat(*a), kind, ty: g.and_then(|g| g.dbg.as_ref().map(|x| x.0)) });
    }

    // The image.
    for (a, bytes) in b.image() {
        d.chunks.push(Chunk { start: flat(a), len: bytes.len() as u32, hash: fnv64(&bytes) });
    }
    d.finish();
    d
}
