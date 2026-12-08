//! asm: labels, `.local`s (`parent.local`), EQUs and includes from
//! `z80-asm`'s own line reader; diagnostics from assembling the file with
//! the project's other symbols defined; T-states from the Z80 core.
//! (z80-asm has no MACRO; REPT/DUP blocks are read as written.)

use std::collections::HashMap;

use z80_asm::tooling::{self, TokenKind};
use zx_pack::include::{include_target, normalise};

use crate::project::Project;
use crate::text::{Lines, hash, word_at};
use crate::timing;
use crate::*;

pub(crate) const CONDITIONS: &[&str] = &["NZ", "Z", "NC", "C", "PO", "PE", "P", "M"];

/// What the T-states gutter and instruction hover need.
#[derive(Default)]
pub(crate) struct AInfo {
    /// 0-based line -> (address, bytes) of the file assembled on its own.
    pub code: HashMap<u32, (u16, Vec<u8>)>,
    /// Global labels in order: (0-based line, name) (the parent of a
    /// `.local`).
    pub globals: Vec<(u32, String)>,
}

fn is_cond_context(mnem: &str) -> bool {
    matches!(mnem, "JP" | "JR" | "CALL" | "RET")
}

/// The key of a label or symbol named `n` under global label `parent`.
fn key_of(n: &str, parent: &str) -> String {
    match n.strip_prefix('.') {
        Some(l) => format!("g:{parent}.{l}"),
        None => format!("g:{n}"),
    }
}

pub(crate) fn analyse(p: &Project, path: &str) -> Unit {
    let mut u = Unit::default();
    let Some(text) = p.text(path) else { return u };
    u.deps.push((path.to_string(), hash(&text)));
    let lines = Lines::new(&text);
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
    let mut parent = String::new();
    let mut info = AInfo::default();
    let kit_file = p.is_kit_path(path);
    let doc_contracts = zxc_contract::parse_source(&text);
    for li in 0..lines.count() {
        let lt = lines.line(&text, li);
        if let Some(target) = include_target(lt) {
            let f = normalise(&if dir.is_empty() { target.to_string() } else { format!("{dir}/{target}") });
            if let Some(c) = lt.find(target) {
                u.add_ref(format!("file:{f}"), path, li as u32, c as u32, target.len() as u32);
            }
            continue;
        }
        // `;@` lines name routines, variables and constants: references
        // (a rename must change them too).
        if let Some(rest) = lt.trim_start().strip_prefix(";@") {
            let start = lt.len() - rest.len();
            let words: Vec<&str> = rest.split_whitespace().collect();
            let named: Vec<&str> = match words.first().copied() {
                Some("var") | Some("const") | Some("config") => words.get(1).map(|w| w.split([':', '[']).next().unwrap_or("")).into_iter().collect(),
                Some("patch") => words.iter().skip(1).filter(|w| **w != "->").map(|w| w.split('.').next().unwrap_or("")).collect(),
                Some(w) if w.contains('(') => vec![w.split('(').next().unwrap_or("")],
                _ => Vec::new(),
            };
            for n in named.into_iter().filter(|n| !n.is_empty()) {
                if let Some(i) = rest.find(n) {
                    u.add_ref(format!("g:{n}"), path, li as u32, (start + i) as u32, n.len() as u32);
                }
            }
            continue;
        }
        let Ok(syn) = tooling::line(lt) else { continue };
        let Ok(toks) = tooling::tokens(lt) else { continue };
        // Char columns -> byte columns.
        let bcol = |c: usize| lt.char_indices().nth(c).map_or(lt.len(), |(i, _)| i) as u32;
        let mut label_tok = None;
        if let Some((name, col)) = &syn.label {
            label_tok = Some(*col);
            let local = name.starts_with('.');
            if !local {
                parent = name.clone();
                info.globals.push((li as u32, name.clone()));
            }
            let (kind, detail) = if syn.is_equ {
                let rhs = lt.split(';').next().unwrap_or("");
                let rhs = rhs.split_once(|c: char| c == '=' || c.is_whitespace()).map_or("", |x| x.1).trim();
                let rhs = rhs.strip_prefix("equ").or_else(|| rhs.strip_prefix("EQU")).or_else(|| rhs.strip_prefix("defl")).or_else(|| rhs.strip_prefix("DEFL")).unwrap_or(rhs).trim();
                (SymbolKind::Equ, format!("{name} equ {rhs}"))
            } else if local {
                (SymbolKind::LocalLabel, format!("{parent}{name}"))
            } else {
                let sig = doc_contracts.contracts.iter().find(|c| c.name == *name).map(|c| c.signature());
                (SymbolKind::Label, sig.unwrap_or_else(|| format!("{name}:")))
            };
            let key = key_of(name, &parent);
            let container = if local { Some(parent.clone()) } else { None };
            u.add_def(Def { key, name: name.clone(), kind, path: path.to_string(), line: li as u32, col: bcol(*col), len: name.len() as u32, detail, decl: false, container });
        }
        // References: names in operands and expressions.
        let mnem = syn.stmts.first().map(|s| s.keyword.clone()).unwrap_or_default();
        let first_op_col = syn.stmts.first().and_then(|s| s.operands.first().map(|o| o.0));
        for t in toks.iter().filter(|t| t.kind == TokenKind::Ident) {
            if Some(t.start) == label_tok || syn.stmts.iter().any(|s| s.col == t.start) {
                continue;
            }
            let up = t.text.to_ascii_uppercase();
            if tooling::is_register(&t.text) && !(is_cond_context(&mnem) && up == "C" && first_op_col != Some(t.start)) {
                continue;
            }
            if CONDITIONS.contains(&up.as_str()) && is_cond_context(&mnem) && first_op_col == Some(t.start) {
                continue;
            }
            if tooling::directives().contains(&up.as_str()) || tooling::mnemonics().contains(&up.as_str()) || up == "AF'" {
                continue;
            }
            let key = key_of(&t.text, &parent);
            u.add_ref(key, path, li as u32, bcol(t.start), t.text.len() as u32);
        }
        let _ = kit_file;
    }
    // Diagnostics and code: assemble the file on its own, the names it
    // uses from other files defined first.
    assemble_alone(p, path, &text, &lines, &mut u, &mut info, &doc_contracts);
    for e in &doc_contracts.errors {
        u.diags.push(p.diag_at(path, e.line as u32, 1, Severity::Error, e.message.clone(), None, "contract"));
    }
    u.asm = Some(info);
    u
}

fn assemble_alone(p: &Project, path: &str, text: &str, lines: &Lines, u: &mut Unit, info: &mut AInfo, decls: &zxc_contract::Declarations) {
    let mut defined: std::collections::HashSet<String> = u.defs.iter().map(|d| d.key.clone()).collect();
    // The build's configuration first (`build/kit.asm`, the Kit's
    // configs as the manifest sets them), as in the real program.
    let config = p.generated.get("build/kit.asm").cloned().unwrap_or_default();
    for l in config.lines() {
        if let Ok(s) = tooling::line(l)
            && let Some((n, _)) = s.label
        {
            defined.insert(format!("g:{n}"));
        }
    }
    let mut prelude = if config.is_empty() { String::new() } else { format!("{}\n", config.trim_end()) };
    let mut n = prelude.lines().count();
    let mut done = std::collections::HashSet::new();
    let mut stubs: Vec<(u16, zxc_contract::Contract)> = Vec::new();
    let compiled = p.manifest.as_ref().is_some_and(|m| std::iter::once(&m.source).chain(&m.sources).any(|s| matches!(Lang::of(s), Lang::C | Lang::Basic)));
    let known = |name: &str| -> Option<i64> {
        if let Some(f) = &p.facts
            && let Some(v) = f.symbols.get(name)
        {
            return Some(*v as i64);
        }
        if let Some(v) = p.asm_values().get(name) {
            return Some(*v);
        }
        if let Some(k) = &p.kit {
            if let Some(v) = k.values.get(name) {
                return Some(*v);
            }
            if k.routines.contains_key(name) {
                return Some(0);
            }
        }
        None
    };
    let others = p.asm_names();
    let others: std::collections::HashSet<&String> = others.keys().collect();
    for o in &u.occ {
        if o.def || defined.contains(o.key.as_str()) || !o.key.starts_with("g:") {
            continue;
        }
        let name = &o.key[2..];
        // `other.local` of a routine in another file: its global part.
        if let Some((g, _)) = name.split_once('.')
            && (g.is_empty() || defined.contains(&format!("g:{g}")) || !others.contains(&g.to_string()))
        {
            continue;
        }
        if !done.insert(name.to_string()) {
            continue;
        }
        // Routines with contracts get an address of their own (a RET
        // there), so the contract checker can follow calls to them.
        let routine = p.kit.as_ref().and_then(|k| k.routines.get(name)).map(|r| r.1.clone());
        let v = match &routine {
            Some(c) => {
                let a = 0xF000 + 4 * stubs.len() as i64;
                stubs.push((a as u16, c.clone()));
                Some(a)
            }
            // `_name`: a compiled C or BASIC symbol (the build defines it).
            None => known(name).or_else(|| (others.contains(&name.to_string()) || (compiled && name.starts_with('_')) || name.contains('.')).then_some(0)),
        };
        if let Some(v) = v {
            prelude.push_str(&format!("{name} equ {v}\n"));
            n += 1;
        }
    }
    // `include` lines are the project build's (zx-pack): blank here.
    let body: Vec<&str> = (0..lines.count()).map(|i| lines.line(text, i)).map(|l| if include_target(l).is_some() { "" } else { l }).collect();
    // Code before the file's own ORG goes where a Kit module would.
    prelude.push_str("  org $8000\n");
    n += 1;
    let src = format!("{prelude}{}", body.join("\n"));
    let read = |name: &str| p.bytes(name).ok();
    match z80_asm::assemble_with(&src, &read) {
        Ok(a) => {
            for l in &a.listing {
                if l.line > n && !l.bytes.is_empty() {
                    info.code.insert((l.line - n - 1) as u32, (l.address, l.bytes.clone()));
                }
            }
            check_contracts(p, path, &a, decls, &stubs, u);
        }
        Err(es) => {
            for e in es {
                if e.line <= n {
                    continue;
                }
                let line = (e.line - n) as u32;
                // Column in characters -> bytes.
                let lt = lines.line(text, line as usize - 1);
                let bc = lt.char_indices().nth(e.column.saturating_sub(1)).map_or(lt.len(), |(i, _)| i) as u32 + 1;
                u.diags.push(p.diag_at(path, line, bc, Severity::Error, e.message.clone(), None, "asm"));
            }
        }
    }
}

/// The contract checker (`zxc_contract::check`) on every routine of the
/// file with a `;@` contract: registers it changes that the contract does
/// not declare, and its other findings, as warnings at the routine.
fn check_contracts(p: &Project, path: &str, a: &z80_asm::Assembly, decls: &zxc_contract::Declarations, stubs: &[(u16, zxc_contract::Contract)], u: &mut Unit) {
    // The Kit's modules are the Kit's own test's (`kit_contracts`, which
    // knows the routines the checker cannot follow): the game's files only.
    if decls.contracts.is_empty() || p.is_kit_path(path) {
        return;
    }
    let mem = |addr: u16| -> u8 {
        if let Some(b) = a.bytes_at(addr) {
            return b;
        }
        // Outside this file's code (another file's routine, the ROM): a
        // RET, so the checker does not run through memory it cannot see.
        0xC9
    };
    let own: Vec<(u16, &zxc_contract::Contract)> = decls.contracts.iter().filter_map(|c| a.symbol(&c.name).map(|x| (x, c))).collect();
    // Patched call sites (`;@ patch`) and callback shapes, as the Kit's
    // contract test gives them to the checker.
    let stub_of = |n: &str| stubs.iter().find(|(_, c)| c.name == n).map(|x| x.0);
    let callbacks: Vec<zxc_contract::Contract> = decls.callbacks.iter().cloned().chain(p.kit.as_ref().map(|k| k.callbacks.clone()).unwrap_or_default()).collect();
    let mut patches = Vec::new();
    let mut shapes = Vec::new();
    for pd in &decls.patches {
        let Some(site) = a.symbol(&pd.site) else { continue };
        match callbacks.iter().find(|cb| pd.targets == [cb.name.clone()]) {
            Some(cb) => shapes.push((site, cb.clone())),
            None => patches.push((site, pd.targets.iter().filter_map(|t| a.symbol(t).or_else(|| stub_of(t))).collect::<Vec<u16>>())),
        }
    }
    let hook = |at: u16| ["KIT_VARS", "FR_VARS"].iter().zip([256u16, 16]).any(|(v, n)| a.symbol(v).filter(|v| *v != 0).is_some_and(|v| (v..v.wrapping_add(n)).contains(&at)));
    let callee = |addr: u16| -> Option<zxc_contract::Contract> {
        stubs.iter().find(|(s, _)| *s == addr).map(|x| x.1.clone()).or_else(|| own.iter().find(|(x, _)| *x == addr).map(|x| x.1.clone()))
    };
    for (entry, c) in &own {
        if hook(*entry) {
            continue;
        }
        let me = c.name.clone();
        let callee = |addr: u16| callee(addr).filter(|cc| cc.name != me);
        let r = zxc_contract::check_with(c, *entry, &mem, &zxc_contract::CheckOptions { callee: &callee, patches: &patches, shapes: &shapes });
        let line = u.defs.iter().find(|d| d.name == c.name && d.kind == SymbolKind::Label).map(|d| d.line + 1).unwrap_or(c.line as u32);
        if r.not_checkable.is_some() {
            continue;
        }
        if !r.undeclared.is_empty() {
            u.diags.push(p.diag_at(path, line, 1, Severity::Warning, format!("{} changes {} but its ;@ contract does not say so (add them to clobbers)", c.name, r.undeclared), None, "contract"));
        }
        // Stack depths depend on the whole program: the build's check.
        for m in r.problems.iter().filter(|m| !m.contains("bytes of stack")) {
            u.diags.push(p.diag_at(path, line, 1, Severity::Warning, format!("{}: {m}", c.name), None, "contract"));
        }
    }
}

/// An EQU's value or a label's address (the last build's).
pub(crate) fn value_of(p: &Project, d: &Def) -> Option<String> {
    let name = d.key.strip_prefix("g:")?;
    if let Some(f) = &p.facts
        && let Some(a) = f.symbols.get(name)
    {
        return Some(if d.kind == SymbolKind::Equ { format!("= {a} (${a:04X})") } else { format!("address ${a:04X} (last build)") });
    }
    if d.kind == SymbolKind::Equ {
        let t = p.text(&d.path)?;
        let known = p.kit.as_ref().map(|k| k.values.clone()).unwrap_or_default();
        let v = zxc_contract::bind::values(&[&t], &known);
        if let Some(v) = v.get(name) {
            return Some(format!("= {v} (${:04X})", *v as u16));
        }
    }
    None
}

/// Hover on a mnemonic: the instruction's T-states, bytes and flags.
pub(crate) fn hover_instruction(p: &mut Project, path: &str, text: &str, lines: &Lines, pos: Pos) -> Option<Hover> {
    let lt = lines.line(text, pos.line as usize);
    let syn = tooling::line(lt).ok()?;
    let toks = tooling::tokens(lt).ok()?;
    let s = syn.stmts.iter().find(|s| s.instr && toks.iter().any(|t| t.start == s.col && t.start <= pos.col as usize && pos.col as usize <= t.end))?;
    let tok = toks.iter().find(|t| t.start == s.col)?;
    let key = p.unit_for(path)?;
    let built = p.facts.as_ref().and_then(|f| f.asm.get(&(path.to_string(), pos.line)).cloned());
    let alone = p.unit(&key).and_then(|u| u.asm.as_ref()).and_then(|a| a.code.get(&pos.line).cloned());
    let (addr, bytes, known) = match (built, alone) {
        (Some((a, b)), _) => (a, b, true),
        (None, Some((a, b))) => (a, b, false),
        _ => (0x8000, assemble_stmt(lt, s.col)?, false),
    };
    let t = timing::time(&bytes, addr, known)?;
    let span = lines.span(text, pos.line as usize, tok.start, tok.end - tok.start);
    let mut out = vec![format!("{}  ({} bytes: {})", t.t_text(), t.bytes.len(), t.bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" "))];
    if let Some(n) = t.t_not {
        out.push(format!("taken {} T, not taken {n} T", t.t));
    }
    out.push(if t.flags.is_empty() { "flags: none changed".into() } else { format!("flags: {}", t.flags) });
    if let Some((a, b)) = t.contended {
        out.push(format!("in contended memory (${addr:04X}): {a}..{b} T during the screen's lines"));
    } else if known {
        out.push(format!("at ${addr:04X} (last build)"));
    }
    Some(Hover { span, title: t.text.clone(), lines: out })
}

/// One instruction on its own (the file does not assemble): its
/// operands' names as the current address, else 0.
fn assemble_stmt(line: &str, col: usize) -> Option<Vec<u8>> {
    let text: String = line.chars().skip(col).collect();
    let text = text.split(';').next().unwrap_or("").split(':').next().unwrap_or("").to_string();
    let toks = tooling::tokens(&text).ok()?;
    for with in ["$", "0"] {
        let mut out = String::new();
        let mut last = 0;
        let chars: Vec<char> = text.chars().collect();
        for (i, t) in toks.iter().enumerate() {
            let up = t.text.to_ascii_uppercase();
            if t.kind == TokenKind::Ident && i > 0 && !tooling::is_register(&t.text) && !CONDITIONS.contains(&up.as_str()) && up != "AF'" {
                out.extend(&chars[last..t.start]);
                out.push_str(with);
                last = t.end;
            }
        }
        out.extend(&chars[last.min(chars.len())..]);
        if let Ok(a) = z80_asm::assemble(&format!("  org $8000\n  {out}\n")) {
            return a.chunks.first().map(|c| c.1.clone());
        }
    }
    None
}

pub(crate) fn line_costs(p: &mut Project, path: &str) -> Vec<LineCost> {
    let Some(key) = p.unit_for(path) else { return Vec::new() };
    let Some(info) = p.unit(&key).and_then(|u| u.asm.as_ref()) else { return Vec::new() };
    let mut lines: Vec<(u32, (u16, Vec<u8>))> = info.code.iter().map(|(l, c)| (*l, c.clone())).collect();
    lines.sort_by_key(|x| x.0);
    // Data lines (`db 1,2,3`) are bytes only, whatever their bytes would
    // decode to (U7.3b: `db 1,2,3` showed as LD BC,$0302).
    let text = p.text(path).unwrap_or_default();
    let src: Vec<&str> = text.lines().collect();
    let facts = p.facts.as_ref();
    let mut out = Vec::new();
    for (line, (a0, bytes)) in lines {
        if src.get(line as usize).is_some_and(|l| is_data_line(l)) {
            out.push(LineCost { line, bytes: bytes.len() as u32, t: 0, t_not: 0, contended: None, text: String::new() });
            continue;
        }
        let built = facts.and_then(|f| f.asm.get(&(path.to_string(), line)));
        // The build's bytes when the line is as it was built (absolute
        // operands differ in the file assembled on its own).
        let (addr, bytes, known) = match built {
            Some((a, b)) if b.len() == bytes.len() => (*a, b.clone(), true),
            _ => (a0, bytes, false),
        };
        // An instruction line: one instruction; data lines are bytes only.
        let Some(t) = timing::time(&bytes, addr, known) else { continue };
        if t.bytes.len() != bytes.len() {
            out.push(LineCost { line, bytes: bytes.len() as u32, t: 0, t_not: 0, contended: None, text: String::new() });
            continue;
        }
        out.push(LineCost { line, bytes: bytes.len() as u32, t: t.t, t_not: t.t_not.unwrap_or(t.t), contended: t.contended, text: t.text });
    }
    out
}

/// The line's statement is a data directive (`db`, `dw`, `defs`, ...).
fn is_data_line(line: &str) -> bool {
    let code = line.split(';').next().unwrap_or("");
    // After a label (`name:` or a name in the first column).
    let stmt = match code.find(':') {
        Some(i) if !code[..i].contains(char::is_whitespace) => &code[i + 1..],
        _ if !code.starts_with(char::is_whitespace) => code.split_once(char::is_whitespace).map_or("", |x| x.1),
        _ => code,
    };
    let first = stmt.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
    let first = first.trim_start_matches('.');
    matches!(first, "DB" | "DEFB" | "DW" | "DEFW" | "DS" | "DEFS" | "DM" | "DEFM" | "DZ" | "DC" | "BYTE" | "WORD" | "INCBIN" | "BLOCK" | "DD" | "DEFD")
}

pub(crate) fn complete(p: &mut Project, path: &str, text: &str, lines: &Lines, off: usize) -> Completions {
    let (ws, we) = word_at(text, off, b".").unwrap_or((off, off));
    let ws = ws.min(off);
    let prefix = text[ws..off].to_string();
    let pos = lines.pos_of(text, ws);
    let ls = lines.offset(pos.line as usize, 0);
    let replace = lines.span(text, pos.line as usize, ws - ls, we - ws);
    let lt = lines.line(text, pos.line as usize);
    let before = &lt[..(ws - ls).min(lt.len())];
    let mut items: Vec<Completion> = Vec::new();
    let it = |l: &str, d: String, k: CompletionKind, r: u32| Completion { label: l.to_string(), insert: l.to_string(), detail: d, kind: k, rank: r };
    if before.contains(';') {
        return Completions { replace, items };
    }
    // The statement so far: after the last ':' that is not a label's.
    let stmt = before.rsplit(':').next().unwrap_or(before);
    let words: Vec<&str> = stmt.split_whitespace().collect();
    let has_label = !before.starts_with(|c: char| c.is_whitespace()) && words.len() == 1 && !before.contains(':');
    let mnem = words.iter().map(|w| w.to_ascii_uppercase()).find(|w| tooling::mnemonics().contains(&w.as_str()) || tooling::directives().contains(&w.as_str()));
    let lower = !text.contains("\tLD ") && !text.contains(" LD ");
    let case = |s: &str| if lower { s.to_ascii_lowercase() } else { s.to_string() };
    match mnem {
        None if !(has_label && pos.col == 0) => {
            for m in tooling::mnemonics() {
                items.push(it(&case(m), "instruction".into(), CompletionKind::Mnemonic, 0));
            }
            for d in tooling::directives() {
                items.push(it(&case(d), "directive".into(), CompletionKind::Directive, 1));
            }
            items.push(it("include", "directive (project build)".into(), CompletionKind::Directive, 1));
        }
        None => {}
        Some(m) => {
            let first_operand = !stmt.contains(',');
            if is_cond_context(&m) && first_operand {
                for c in CONDITIONS {
                    items.push(it(&case(c), "condition".into(), CompletionKind::Condition, 0));
                }
            }
            if tooling::mnemonics().contains(&m.as_str()) {
                for r in ["A", "B", "C", "D", "E", "H", "L", "I", "R", "AF", "BC", "DE", "HL", "SP", "IX", "IY", "IXH", "IXL", "IYH", "IYL", "AF'"] {
                    items.push(it(&case(r), "register".into(), CompletionKind::Register, 1));
                }
            }
            // Labels and EQUs: this file's (locals of the label above),
            // the project's other asm files and the Kit's routines.
            if let Some(key) = p.cached_unit(path)
                && let Some(u) = p.unit(&key)
            {
                let parent = u.asm.as_ref().and_then(|a| a.globals.iter().rev().find(|(l, _)| *l <= pos.line).map(|x| x.1.clone())).unwrap_or_default();
                for d in &u.defs {
                    match d.kind {
                        SymbolKind::LocalLabel if d.container.as_deref() == Some(parent.as_str()) => items.push(it(&d.name, d.detail.clone(), CompletionKind::Label, 0)),
                        SymbolKind::Label => items.push(it(&d.name, d.detail.clone(), CompletionKind::Label, 2)),
                        SymbolKind::Equ => items.push(it(&d.name, d.detail.clone(), CompletionKind::Constant, 2)),
                        _ => {}
                    }
                }
            }
            if let Some(k) = &p.kit {
                for (n, (f, c)) in &k.routines {
                    let cost = c.cost.as_ref().map(|c| format!("  [{}]", c.items().join(" + "))).unwrap_or_default();
                    let kind = if p.is_kit_path(f) { CompletionKind::Kit } else { CompletionKind::Label };
                    items.push(it(n, format!("{}{cost}", c.signature()), kind, 3));
                }
            }
            let routines = p.kit.as_ref().map(|k| &k.routines);
            for (n, (f, sig)) in p.asm_names().iter() {
                if f != path && !routines.is_some_and(|r| r.contains_key(n)) {
                    items.push(it(n, if sig.is_empty() { f.clone() } else { format!("{sig}  ({f})") }, CompletionKind::Label, 4));
                }
            }
        }
    }
    sort_items(&mut items, &prefix);
    Completions { replace, items }
}
