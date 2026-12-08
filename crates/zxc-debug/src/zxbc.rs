//! Import of zxbc's source-level debug file (`.dbg`, format
//! `zx-source-debug` version 1) into a [`DebugInfo`], so a program built
//! by the zxbc fallback debugs like a zxc build: breakpoints by line,
//! SUBs and FUNCTIONs with their frames, typed globals, locals and
//! parameters, call sites.
//!
//! Clean room: written from the format's public description only (no
//! zxbc source was read). zxbc 1.19.0, the version the fallback is
//! tested with, does not write the file; a later zxbc that does can be
//! debugged through this. The tests use hand-written files.
//!
//! The parts used: `files`, `statements` (lines 1-based, columns 0-based,
//! addresses with the end exclusive), `callables`, `addressToStatement`
//! (statements split over several ranges), and the `extensions`:
//! `frames` (IX frames: the return address at `returnSlotOffset`),
//! `callSites`, `variables` (`frame` locations are IX offsets, `absolute`
//! ones addresses; `byRef` parameters hold the address of the value).
//! Banked code (`usesBanking`, `partition`) maps a partition to an
//! address page.

use crate::json::Json;
use crate::{
    Addr, CallSite, Dim, FileId, FrameKind, FrameReg, Function, Lang, LineRow, LocRange, Location, Scope, ScopeKind, SymKind, Symbol,
    Type, TypeId, UnwindRow, Variable, flags,
};
use crate::DebugInfo;

fn int(j: &Json, k: &str) -> Option<i64> {
    j.get(k).and_then(Json::as_i64)
}

fn arr<'a>(j: &'a Json, k: &str) -> &'a [Json] {
    j.get(k).and_then(Json::as_arr).unwrap_or(&[])
}

/// A zxbc type name.
fn scalar(d: &mut DebugInfo, name: &str) -> Option<TypeId> {
    let t = match name.trim().to_ascii_lowercase().as_str() {
        "ubyte" | "boolean" | "bool" => Type::Int { name: "UByte".into(), size: 1, signed: false },
        "byte" => Type::Int { name: "Byte".into(), size: 1, signed: true },
        "uinteger" => Type::Int { name: "UInteger".into(), size: 2, signed: false },
        "integer" => Type::Int { name: "Integer".into(), size: 2, signed: true },
        "ulong" => Type::Int { name: "ULong".into(), size: 4, signed: false },
        "long" => Type::Int { name: "Long".into(), size: 4, signed: true },
        "fixed" => Type::Fixed,
        "float" => Type::Float,
        "string" | "str" => Type::BasicString,
        _ => return None,
    };
    Some(d.add_type(t))
}

/// Read a zxbc `.dbg` file. `source` gives a file's bytes (for the hash
/// a debugger checks against the editor; `None`: hash of nothing).
pub fn import(text: &str, source: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<DebugInfo, String> {
    let j = Json::parse(text)?;
    if j.get("format").and_then(Json::as_str) != Some("zx-source-debug") {
        return Err("not a zx-source-debug file".into());
    }
    match int(&j, "version") {
        Some(1) => {}
        v => return Err(format!("zx-source-debug version {v:?} is not supported (1 is)")),
    }
    let sld = j.get("sourceLevelDebug").ok_or("no sourceLevelDebug")?;
    let banked = sld.get("usesBanking").and_then(Json::as_bool).unwrap_or(false);
    let ext = sld.get("extensions");
    let mut d = DebugInfo::new("zxbc", "zxbc");
    // Files, by their index.
    let mut files: Vec<(i64, FileId)> = Vec::new();
    for f in arr(sld, "files") {
        let name = f.get("filename").and_then(Json::as_str).ok_or("a file without a name")?;
        let content = source(name).unwrap_or_default();
        let id = d.file(name, Lang::Basic, &content);
        files.push((int(f, "index").unwrap_or(files.len() as i64), id));
    }
    let file_of = |i: i64| files.iter().find(|(k, _)| *k == i).map(|(_, f)| *f);
    let addr = |a: i64, partition: Option<i64>| Addr { page: if banked { partition.unwrap_or(0) as u16 } else { 0 }, addr: a as u16 };
    // Statements: a line row each (and the extra ranges of split ones).
    let stmts = arr(sld, "statements");
    let mut by_index: Vec<(i64, usize)> = Vec::new();
    for s in stmts {
        let (Some(start), Some(file)) = (int(s, "startAddress"), int(s, "fileIndex").and_then(file_of)) else { continue };
        let end = int(s, "endAddress").unwrap_or(start + 1);
        let len = (end - start).clamp(1, 0xFFFF) as u16;
        by_index.push((int(s, "index").unwrap_or(by_index.len() as i64), d.lines.len()));
        d.lines.push(LineRow {
            start: addr(start, int(s, "partition")),
            len,
            file,
            line: int(s, "startLine").unwrap_or(0).max(0) as u32,
            col: int(s, "startColumn").unwrap_or(0).max(0) as u32 + 1,
            flags: flags::STMT,
            inline: None,
        });
    }
    // addressToStatement: [address, statement] pairs; a part not at its
    // statement's start runs to the next pair.
    let mut parts: Vec<(i64, i64)> =
        arr(sld, "addressToStatement").iter().filter_map(|p| Some((p.as_arr()?.first()?.as_i64()?, p.as_arr()?.get(1)?.as_i64()?))).collect();
    parts.sort();
    for (k, &(a, si)) in parts.iter().enumerate() {
        let Some(&(_, row)) = by_index.iter().find(|(i, _)| *i == si) else { continue };
        let base = d.lines[row].clone();
        if base.start.addr as i64 == a {
            continue;
        }
        let next = parts.get(k + 1).map_or(a + 1, |p| p.0);
        let mut r = base;
        r.start = Addr { page: r.start.page, addr: a as u16 };
        r.len = (next - a).clamp(1, 256) as u16;
        r.flags = 0;
        d.lines.push(r);
    }
    // Callables: functions with a scope over their code.
    let frames = ext.map(|e| arr(e, "frames")).unwrap_or(&[]);
    let mut fn_scopes: Vec<(i64, usize)> = Vec::new();
    for c in arr(sld, "callables") {
        let idx = int(c, "index").unwrap_or(fn_scopes.len() as i64);
        let name = c.get("name").and_then(Json::as_str).unwrap_or("?").to_string();
        let Some(entry) = int(c, "entryAddress") else { continue };
        let file = int(c, "fileIndex").and_then(file_of).unwrap_or(0);
        let fr = frames.iter().find(|f| int(f, "callableIndex") == Some(idx));
        // The code: the frame's range, else the callable's statements.
        let end = fr.and_then(|f| int(f, "endAddress")).or_else(|| {
            stmts.iter().filter(|s| int(s, "callableIndex") == Some(idx)).filter_map(|s| int(s, "endAddress")).max()
        });
        let len = end.map_or(1, |e| (e - entry).clamp(1, 0xFFFF)) as u16;
        let start = addr(entry, None);
        let kind = c.get("kind").and_then(Json::as_str).unwrap_or("");
        let frame_kind = match fr.and_then(|f| f.get("convention")).and_then(Json::as_str) {
            Some("frame") => FrameKind::Ix { size: 0 },
            _ => FrameKind::None,
        };
        let scope = d.add_scope(Scope { kind: ScopeKind::Function, parent: Some(0), file: Some(file), ranges: vec![(start, len)] });
        let ret = fr.and_then(|f| f.get("returnType")).and_then(Json::as_str).and_then(|t| scalar(&mut d, t));
        d.functions.push(Function {
            name: name.clone(),
            symbol: name.clone(),
            lang: Lang::Basic,
            entry: start,
            ranges: vec![(start, len)],
            prologue_end: fr.and_then(|f| int(f, "bodyStart")).map(|a| addr(a, None)),
            frame: frame_kind,
            contract: None,
            params: Vec::new(),
            ret: if kind == "function" { ret } else { None },
            scope,
            file,
            line: int(c, "line").unwrap_or(0).max(0) as u32,
            skip: false,
        });
        d.symbols.push(Symbol { name, addr: start, kind: SymKind::Code, ty: None });
        fn_scopes.push((idx, d.functions.len() - 1));
        // The unwind row of an IX frame's body: the return address at IX +
        // returnSlotOffset, the caller's IX saved at IX + 0.
        if let Some(f) = fr
            && f.get("convention").and_then(Json::as_str) == Some("frame")
            && let (Some(body), Some(epi)) = (int(f, "bodyStart"), int(f, "epilogueStart"))
        {
            d.unwind.push(UnwindRow {
                start: addr(body, None),
                len: (epi - body).clamp(1, 0xFFFF) as u16,
                cfa_reg: FrameReg::Ix,
                cfa_off: int(f, "returnSlotOffset").unwrap_or(2) as i16,
                ix_saved: Some(0),
            });
            // At the entry, before anything is pushed.
            d.unwind.push(UnwindRow { start, len: 1, cfa_reg: FrameReg::Sp, cfa_off: 0, ix_saved: None });
        }
    }
    let fn_of = |i: i64| fn_scopes.iter().find(|(k, _)| *k == i).map(|(_, f)| *f);
    // Variables.
    for v in ext.map(|e| arr(e, "variables")).unwrap_or(&[]) {
        let Some(name) = v.get("name").and_then(Json::as_str) else { continue };
        let tname = v.get("type").and_then(Json::as_str).unwrap_or("");
        let mut ty = match v.get("array") {
            Some(a) => {
                let et = a.get("elementType").and_then(Json::as_str).unwrap_or(tname);
                let Some(elem) = scalar(&mut d, et) else { continue };
                let dims: Vec<Dim> = arr(a, "dimensions")
                    .iter()
                    .filter_map(|x| {
                        let x = x.as_arr()?;
                        let (lo, hi) = (x.first()?.as_i64()?, x.get(1)?.as_i64()?);
                        Some(Dim { lo: lo as i32, count: (hi - lo + 1).max(0) as u32 })
                    })
                    .collect();
                d.add_type(Type::Array { elem, dims })
            }
            None => match scalar(&mut d, tname) {
                Some(t) => t,
                None => continue,
            },
        };
        if v.get("byRef").and_then(Json::as_bool).unwrap_or(false) {
            ty = d.add_type(Type::Pointer { to: Some(ty) });
        }
        let loc = match v.get("location") {
            Some(l) => match l.get("at").and_then(Json::as_str) {
                Some("frame") => match int(l, "ixOffset") {
                    Some(o) => Location::Frame(FrameReg::Ix, o as i16),
                    None => continue,
                },
                Some("absolute") => match int(l, "address") {
                    Some(a) => Location::Static(addr(a, int(v, "bank"))),
                    None => continue,
                },
                _ => continue,
            },
            None => continue,
        };
        let func = v.get("scope").and_then(|s| int(s, "callableIndex")).and_then(fn_of);
        let scope = func.map_or(0, |f| d.functions[f].scope);
        let param = v.get("kind").and_then(Json::as_str) == Some("parameter");
        let line = v.get("declaredAt").and_then(|x| int(x, "line")).unwrap_or(0).max(0) as u32;
        let display = v.get("displayName").and_then(Json::as_str).unwrap_or(name);
        let id = d.add_variable(Variable { name: display.to_string(), ty, scope, line, param, locs: vec![LocRange { range: None, loc }] });
        if param && let Some(f) = func {
            d.functions[f].params.push(id);
        }
    }
    // Call sites: the CALL ends at the return address.
    for c in ext.map(|e| arr(e, "callSites")).unwrap_or(&[]) {
        let Some(ret) = int(c, "returnAddress") else { continue };
        let callee = int(c, "calleeIndex").and_then(fn_of).map(|f| d.functions[f].name.clone()).unwrap_or_default();
        let stmt = int(c, "statementIndex").and_then(|i| by_index.iter().find(|(k, _)| *k == i)).map(|(_, r)| d.lines[*r].clone());
        d.call_sites.push(CallSite {
            addr: addr(ret - 3, None),
            ret: addr(ret, None),
            callee,
            file: stmt.as_ref().map_or(0, |r| r.file),
            line: stmt.map_or(0, |r| r.line),
        });
    }
    d.finish();
    // Rows do not overlap: a row ends where the next begins.
    for i in 1..d.lines.len() {
        let (a, b) = (d.lines[i - 1].start, d.lines[i].start);
        if a.page == b.page && a.addr.wrapping_add(d.lines[i - 1].len) > b.addr && b.addr > a.addr {
            d.lines[i - 1].len = b.addr - a.addr;
        }
    }
    Ok(d)
}
