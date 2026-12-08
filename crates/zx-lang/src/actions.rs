//! Quick fixes (U7.4): code actions at a line, each one only where the
//! service can justify it (a front end's diagnostic, the contract
//! checker's registers, the symbol index):
//!
//! * an unknown name: "did you mean …" (the closest names in scope by
//!   edit distance, and the front end's own suggestion);
//! * C: a generated header the front end says is missing (`#include
//!   "kit.h"` when Kit names are used);
//! * BASIC: `@rec` for a pointer parameter, which M10b made unnecessary;
//! * asm: an unused local label;
//! * asm: a contract clobber warning: push / pop around the calls that
//!   change those registers, or the registers added to the contract.

use std::cell::Cell;

use z80_asm::tooling;
use zxc_contract::RegSet;

use crate::project::Project;
use crate::text::{Lines, is_ident_byte};
use crate::*;

thread_local! {
    /// Completion lists are cut at 200; the "did you mean" fix asks for
    /// every name in scope.
    pub(crate) static COMPLETE_ALL: Cell<bool> = const { Cell::new(false) };
}

/// A quick fix: its title and the edits that make it (in the document it
/// was asked for, or others: a contract's file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeAction {
    pub title: String,
    /// The diagnostic it answers (its message), if one.
    pub diagnostic: Option<String>,
    pub edits: Vec<TextEdit>,
    /// The fix most likely meant (the closest name, the missing include).
    pub preferred: bool,
}

/// Edit distance (Damerau-Levenshtein, optimal string alignment) of two
/// names, case ignored but a case difference counts a little.
pub fn distance(a: &str, b: &str) -> usize {
    let (x, y): (Vec<char>, Vec<char>) = (a.to_ascii_lowercase().chars().collect(), b.to_ascii_lowercase().chars().collect());
    let (n, m) = (x.len(), y.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, r) in d.iter_mut().enumerate() {
        r[0] = i;
    }
    for j in 0..=m {
        d[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(x[i - 1] != y[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && x[i - 1] == y[j - 2] && x[i - 2] == y[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[n][m]
}

/// The name a diagnostic says is unknown.
fn unknown_name(msg: &str) -> Option<String> {
    let quoted = |pre: &str| -> Option<String> {
        let i = msg.find(pre)? + pre.len();
        let rest = &msg[i..];
        let e = rest.find('\'')?;
        Some(rest[..e].to_string())
    };
    if msg.starts_with("implicit declaration of function '") {
        return quoted("function '");
    }
    if msg.starts_with('\'') && msg.contains("' undeclared") {
        return quoted("'");
    }
    if msg.starts_with("undefined symbol '") {
        return quoted("symbol '");
    }
    for pre in ["unknown SUB ", "unknown FUNCTION ", "variable ", "label "] {
        if let Some(rest) = msg.strip_prefix(pre)
            && (pre.starts_with("unknown") || rest.contains(" is not declared") || rest.contains(" is not defined"))
        {
            let n: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$').collect();
            return (!n.is_empty()).then_some(n);
        }
    }
    None
}

/// The front end's own suggestions: "did you mean a, b or c?".
fn suggested(msg: &str) -> Vec<String> {
    let Some(i) = msg.find("did you mean ") else { return Vec::new() };
    let rest = msg[i + 13..].trim_end_matches('?');
    rest.split([',', ' ']).map(|w| w.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$'))).filter(|w| !w.is_empty() && *w != "or").map(str::to_string).collect()
}

/// The register pairs `push` / `pop` can save that cover `regs`' main
/// registers (none of the alternate set).
fn pairs_of(regs: RegSet) -> Vec<&'static str> {
    ["AF", "BC", "DE", "HL", "IX", "IY"].into_iter().filter(|p| !(RegSet::parse_item(p).unwrap() & regs).is_empty()).collect()
}

impl Project {
    /// Quick fixes for the line of `pos` (its diagnostics, its label).
    pub fn code_actions(&mut self, path: &str, pos: Pos) -> Vec<CodeAction> {
        let path = zx_pack::include::normalise(path);
        let Some(text) = self.text(&path) else { return Vec::new() };
        let lines = Lines::new(&text);
        let lang = Lang::of(&path);
        let mut out = Vec::new();
        let diags: Vec<Diagnostic> = self.check(&path).into_iter().filter(|d| d.span.start.line <= pos.line && pos.line <= d.span.end.line).collect();
        for d in &diags {
            // An unknown name: the closest names in scope.
            if let Some(name) = unknown_name(&d.message) {
                out.extend(self.did_you_mean(&path, &text, &lines, d, &name));
            }
            // A generated header the file does not include.
            if lang == Lang::C
                && let Some(i) = d.message.find("add #include \"")
            {
                let h = d.message[i + 14..].split('"').next().unwrap_or("").to_string();
                let line = format!("#include \"{h}\"");
                if !h.is_empty() && !text.lines().any(|l| l.trim() == line) {
                    // After the last #include at the top, else first.
                    let mut at = 0usize;
                    for (i, l) in text.lines().enumerate().take(200) {
                        if l.trim_start().starts_with("#include") {
                            at = i + 1;
                        }
                    }
                    let off = lines.offset(at, 0);
                    let sp = lines.span(&text, at, 0, 0);
                    out.push(CodeAction {
                        title: format!("Add {line}"),
                        diagnostic: Some(d.message.clone()),
                        edits: vec![TextEdit { path: path.clone(), span: Span { start_offset: off, end_offset: off, ..sp }, new_text: format!("{line}\n") }],
                        preferred: true,
                    });
                }
            }
            if lang == Lang::Asm && d.source == "contract" {
                out.extend(self.clobber_fixes(&path, &text, &lines, d));
            }
        }
        match lang {
            Lang::Basic => out.extend(self.at_record_fixes(&path, &text, &lines, pos.line)),
            Lang::Asm => out.extend(self.unused_label_fix(&path, &text, &lines, pos.line)),
            _ => {}
        }
        // One fix per title (two diagnostics of one name).
        let mut seen = std::collections::HashSet::new();
        out.retain(|a| seen.insert(a.title.clone()));
        out
    }

    fn did_you_mean(&mut self, path: &str, text: &str, lines: &Lines, d: &Diagnostic, name: &str) -> Vec<CodeAction> {
        // The word in the text (the diagnostic's span, or the name on its line).
        let l = d.span.start.line as usize;
        let lt = lines.line(text, l);
        let ls = lines.offset(l, 0);
        let at = if text.get(d.span.start_offset..d.span.end_offset) == Some(name) {
            d.span.start_offset
        } else {
            match lt.match_indices(name).find(|(i, _)| {
                let b = lt.as_bytes();
                (*i == 0 || !is_ident_byte(b[i - 1])) && b.get(i + name.len()).is_none_or(|c| !is_ident_byte(*c))
            }) {
                Some((i, _)) => ls + i,
                None => return Vec::new(),
            }
        };
        let start = lines.pos_of(text, at);
        // Every name in scope there (completion's, uncut).
        COMPLETE_ALL.with(|c| c.set(true));
        let items = self.complete(path, start).items;
        COMPLETE_ALL.with(|c| c.set(false));
        let mut cands: Vec<(usize, u32, String)> = Vec::new();
        let limit = (name.chars().count() / 3).clamp(1, 3);
        for it in items.iter().filter(|i| {
            !matches!(i.kind, CompletionKind::Keyword | CompletionKind::Mnemonic | CompletionKind::Register | CompletionKind::Condition | CompletionKind::Directive | CompletionKind::Pragma | CompletionKind::Key)
        }) {
            if it.label == name {
                continue;
            }
            let dist = distance(name, &it.label);
            if dist <= limit {
                cands.push((dist, it.rank % 100, it.label.clone()));
            }
        }
        // The front end's own suggestion first among equals.
        for s in suggested(&d.message) {
            if s != name && !cands.iter().any(|c| c.2 == s) {
                cands.push((distance(name, &s), 0, s));
            }
        }
        cands.sort();
        cands.dedup_by(|a, b| a.2 == b.2);
        let end = at + name.len();
        let span = Span { start, end: lines.pos_of(text, end), start_offset: at, end_offset: end };
        cands
            .into_iter()
            .take(3)
            .enumerate()
            .map(|(i, (_, _, c))| CodeAction {
                title: format!("Did you mean {c}? (change {name} to {c})"),
                diagnostic: Some(d.message.clone()),
                edits: vec![TextEdit { path: path.to_string(), span, new_text: c }],
                preferred: i == 0,
            })
            .collect()
    }

    /// BASIC: `@rec` passed for a pointer parameter, `rec` a record:
    /// records pass their address without `@` (M10b).
    fn at_record_fixes(&mut self, path: &str, text: &str, lines: &Lines, line: u32) -> Vec<CodeAction> {
        let lt = lines.line(text, line as usize).to_string();
        let ls = lines.offset(line as usize, 0);
        let b = lt.as_bytes();
        let mut out = Vec::new();
        let mut in_str = false;
        for i in 0..b.len() {
            match b[i] {
                b'"' => in_str = !in_str,
                b'\'' if !in_str => break,
                b'@' if !in_str => {
                    let n: String = lt[i + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if n.is_empty() {
                        continue;
                    }
                    let after = lines.pos_of(text, ls + i + 1 + n.len());
                    let Some(sig) = self.signature_help(path, after) else { continue };
                    let ptr = sig.active_text().is_some_and(|p| {
                        let u = p.to_ascii_uppercase();
                        u.contains(" PTR") || u.contains(":PTR")
                    });
                    if !ptr {
                        continue;
                    }
                    // The variable is a record (its TYPE is known).
                    let at = lines.pos_of(text, ls + i + 1);
                    let Some((unit, o)) = self.occ_at(path, at) else { continue };
                    let record = self.unit(&unit).and_then(|u| u.basic.as_ref()).and_then(|bi| bi.var_types.get(&o.key)).cloned();
                    let Some(ty) = record else { continue };
                    let s = lines.pos_of(text, ls + i);
                    out.push(CodeAction {
                        title: format!("Remove the @ of @{n} (a {ty} record passes to a pointer parameter as it is)"),
                        diagnostic: None,
                        edits: vec![TextEdit { path: path.to_string(), span: Span { start: s, end: at, start_offset: ls + i, end_offset: ls + i + 1 }, new_text: String::new() }],
                        preferred: true,
                    });
                }
                _ => {}
            }
        }
        out
    }

    /// asm: the line's local label is never used: remove it (the line
    /// when nothing else is on it).
    fn unused_label_fix(&mut self, path: &str, text: &str, lines: &Lines, line: u32) -> Vec<CodeAction> {
        let Some(unit) = self.unit_for(path) else { return Vec::new() };
        let Some(d) = self.unit(&unit).and_then(|u| u.defs.iter().find(|d| d.line == line && d.kind == SymbolKind::LocalLabel && d.path == path).cloned()) else {
            return Vec::new();
        };
        let used = |p: &Project| p.occurrences(&d.key).iter().any(|o| !o.def);
        if used(self) {
            return Vec::new();
        }
        // `other.local` from another file: look at every file first.
        self.ensure_all();
        if used(self) {
            return Vec::new();
        }
        let lt = lines.line(text, line as usize);
        let ls = lines.offset(line as usize, 0);
        let (a, mut e) = (d.col as usize, (d.col + d.len) as usize);
        if lt.as_bytes().get(e) == Some(&b':') {
            e += 1;
        }
        let rest = format!("{}{}", &lt[..a], &lt[e..]);
        let (span, new_text) = if rest.trim().is_empty() {
            // The whole line, with its newline.
            let s = lines.span(text, line as usize, 0, 0);
            let next = lines.offset(line as usize + 1, 0);
            let end = if next > ls + lt.len() { next } else { ls + lt.len() };
            (Span { start: s.start, end: lines.pos_of(text, end), start_offset: ls, end_offset: end }, String::new())
        } else {
            // Spaces in its place, so the instruction stays where it was.
            (lines.span(text, line as usize, a, e - a), " ".repeat(e - a))
        };
        vec![CodeAction {
            title: format!("Remove the unused local label {}", d.name),
            diagnostic: None,
            edits: vec![TextEdit { path: path.to_string(), span, new_text }],
            preferred: true,
        }]
    }

    /// asm: "R changes REGS but its ;@ contract does not say so": push /
    /// pop around R's calls to routines whose contracts change them
    /// (their outputs excepted), and the registers added to R's clobbers.
    fn clobber_fixes(&mut self, path: &str, text: &str, lines: &Lines, d: &Diagnostic) -> Vec<CodeAction> {
        let Some((routine, rest)) = d.message.split_once(" changes ") else { return Vec::new() };
        let Some((regs, _)) = rest.split_once(" but its ;@ contract does not say so") else { return Vec::new() };
        let Some(undeclared) = RegSet::parse(regs) else { return Vec::new() };
        let mut out = Vec::new();
        // The routine's lines: from its label to the next global label.
        let Some(unit) = self.unit_for(path) else { return out };
        let (first, last) = {
            let Some(u) = self.unit(&unit) else { return out };
            let Some(info) = u.asm.as_ref() else { return out };
            let Some(i) = info.globals.iter().position(|(_, n)| n == routine) else { return out };
            let first = info.globals[i].0 as usize;
            let last = info.globals.get(i + 1).map_or(lines.count(), |g| g.0 as usize);
            (first, last)
        };
        for l in first..last {
            let lt = lines.line(text, l);
            let Ok(syn) = tooling::line(lt) else { continue };
            let Some(st) = syn.stmts.first().filter(|s| s.keyword == "CALL") else { continue };
            // A label on the call's line: a jump there would skip the push.
            if syn.label.is_some() || syn.stmts.len() > 1 {
                continue;
            }
            let Some((_, callee)) = st.operands.last() else { continue };
            let callee = callee.trim().to_string();
            let Some((_, c)) = self.contract_of(&callee) else { continue };
            // Its outputs are what the call is for: never popped over.
            let mut outs = RegSet::EMPTY;
            for p in &c.outputs {
                use zxc_contract::Loc;
                outs = outs
                    | match &p.loc {
                        Loc::Reg8(r) | Loc::Reg16(r) => RegSet::parse_item(r).unwrap_or(RegSet::EMPTY),
                        Loc::Dehl => RegSet::parse("DE HL").unwrap(),
                        Loc::Bcde => RegSet::parse("BC DE").unwrap(),
                        Loc::Aedcb => RegSet::parse("A E D C B").unwrap(),
                        Loc::Flag(_) => RegSet::byte("F").unwrap(),
                        Loc::Stack => RegSet::EMPTY,
                    };
            }
            let hit = (c.clobbers & undeclared) - RegSet::ALT;
            let pairs: Vec<&str> = pairs_of(hit).into_iter().filter(|p| (RegSet::parse_item(p).unwrap() & outs).is_empty()).collect();
            if pairs.is_empty() {
                continue;
            }
            let indent: String = lt.chars().take_while(|c| c.is_whitespace()).collect();
            let ls = lines.offset(l, 0);
            let le = ls + lt.len();
            let push: String = pairs.iter().map(|p| format!("{indent}push {}\n", p.to_ascii_lowercase())).collect();
            let pop: String = pairs.iter().rev().map(|p| format!("\n{indent}pop {}", p.to_ascii_lowercase())).collect();
            let at = |o: usize| lines.pos_of(text, o);
            out.push(CodeAction {
                title: format!("Save {} around call {callee} (push / pop, line {})", pairs.join(" "), l + 1),
                diagnostic: Some(d.message.clone()),
                edits: vec![
                    TextEdit { path: path.to_string(), span: Span { start: at(ls), end: at(ls), start_offset: ls, end_offset: ls }, new_text: push },
                    TextEdit { path: path.to_string(), span: Span { start: at(le), end: at(le), start_offset: le, end_offset: le }, new_text: pop },
                ],
                preferred: false,
            });
        }
        // Or declare them: the contract's clobbers line.
        let contracts = zxc_contract::parse_source(text);
        if let Some(c) = contracts.contracts.iter().find(|c| c.name == routine)
            && c.line > 0
        {
            let sig_line = c.line - 1;
            let mut l = sig_line + 1;
            let mut edit = None;
            while l < lines.count() {
                let lt = lines.line(text, l);
                let Some(r) = lt.trim_start().strip_prefix(";@") else { break };
                if r.trim_start().starts_with("clobbers") {
                    let e = lines.offset(l, 0) + lt.len();
                    let p = lines.pos_of(text, e);
                    edit = Some(TextEdit { path: path.to_string(), span: Span { start: p, end: p, start_offset: e, end_offset: e }, new_text: format!(" {undeclared}") });
                    break;
                }
                l += 1;
            }
            let edit = edit.unwrap_or_else(|| {
                let lt = lines.line(text, sig_line);
                let e = lines.offset(sig_line, 0) + lt.len();
                let p = lines.pos_of(text, e);
                TextEdit { path: path.to_string(), span: Span { start: p, end: p, start_offset: e, end_offset: e }, new_text: format!("\n;@   clobbers {undeclared}") }
            });
            out.push(CodeAction { title: format!("Add {undeclared} to {routine}'s clobbers (;@ contract)"), diagnostic: Some(d.message.clone()), edits: vec![edit], preferred: out.is_empty() });
        }
        out
    }
}
