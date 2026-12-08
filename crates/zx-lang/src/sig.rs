//! Signature help (U7.4): the call around a position, its parameters and
//! the one being written; for a Kit or project asm routine its `;@`
//! contract (inputs, outputs, clobbers).

use z80_asm::tooling;

use crate::project::Project;
use crate::text::{Lines, is_ident_byte};
use crate::*;

/// The signature of the call around a position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureHelp {
    /// The whole signature: `void kit_spr_set(uint8_t slot, uint8_t x)`,
    /// `SUB move(dx AS Byte)`, `spr_set(A=slot:u8, ...) -> ...`.
    pub label: String,
    /// Each parameter's byte range in `label`.
    pub params: Vec<(usize, usize)>,
    /// The parameter the caret is in (`None`: past the last, or asm).
    pub active: Option<usize>,
    /// Further lines: the routine's contract (inputs, outputs,
    /// clobbers, cost) and where it is.
    pub lines: Vec<String>,
    /// The callee's name in the text (C, BASIC: before the `(`).
    pub callee: Span,
}

impl SignatureHelp {
    /// The active parameter's text.
    pub fn active_text(&self) -> Option<&str> {
        let (a, b) = *self.params.get(self.active?)?;
        self.label.get(a..b)
    }
}

/// The innermost unclosed `(` before `off` within the statement (C and
/// BASIC), with the commas after it at its depth: scanned forward from up
/// to 40 lines back, strings and comments skipped.
fn open_paren(text: &str, lines: &Lines, line: usize, off: usize, lang: Lang) -> Option<(usize, usize)> {
    let from = lines.offset(line.saturating_sub(40), 0);
    let b = text.as_bytes();
    let mut stack: Vec<(u8, usize, usize)> = Vec::new();
    let mut i = from;
    while i < off.min(b.len()) {
        let c = b[i];
        match lang {
            Lang::C => {
                if c == b'/' && b.get(i + 1) == Some(&b'/') {
                    i = text[i..].find('\n').map_or(b.len(), |e| i + e);
                    continue;
                }
                if c == b'/' && b.get(i + 1) == Some(&b'*') {
                    i = text[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
                    continue;
                }
                if c == b'"' || c == b'\'' {
                    let mut j = i + 1;
                    while j < b.len() && b[j] != c && b[j] != b'\n' {
                        j += if b[j] == b'\\' { 2 } else { 1 };
                    }
                    i = j + 1;
                    continue;
                }
                if c == b';' || c == b'{' || c == b'}' {
                    // A new statement: no call spans it (`for (;;)` keeps
                    // its parentheses).
                    if !stack.iter().any(|s| s.0 == b'(') || c != b';' {
                        stack.clear();
                    }
                }
            }
            _ => {
                if c == b'\'' {
                    i = text[i..].find('\n').map_or(b.len(), |e| i + e);
                    continue;
                }
                if c == b'"' {
                    let mut j = i + 1;
                    while j < b.len() && b[j] != b'"' && b[j] != b'\n' {
                        j += 1;
                    }
                    i = j + 1;
                    continue;
                }
                if c == b'\n' {
                    // A BASIC statement ends with its line (unless `_`
                    // continues it).
                    if !text[..i].trim_end_matches('\r').ends_with('_') {
                        stack.clear();
                    }
                }
            }
        }
        match c {
            b'(' | b'[' => stack.push((c, i, 0)),
            b')' | b']' => {
                stack.pop();
            }
            b',' => {
                if let Some(s) = stack.last_mut() {
                    s.2 += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    stack.iter().rev().find(|s| s.0 == b'(').map(|s| (s.1, s.2))
}

/// The parameters of a signature text: the byte ranges between its
/// outermost parentheses, split at commas outside brackets.
pub(crate) fn param_ranges(label: &str, name: &str) -> Vec<(usize, usize)> {
    let start = label.find(&format!("{name}(")).map(|i| i + name.len()).or_else(|| label.find('('));
    let Some(open) = start else { return Vec::new() };
    let b = label.as_bytes();
    let mut depth = 0;
    let mut out = Vec::new();
    let mut s = open + 1;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth -= 1;
                if depth == 0 {
                    out.push((s, i));
                    break;
                }
            }
            b',' if depth == 1 => {
                out.push((s, i));
                s = i + 1;
            }
            _ => {}
        }
    }
    // Trim the spaces; `(void)` and `()` have none.
    let out: Vec<(usize, usize)> = out
        .into_iter()
        .map(|(a, b)| {
            let t = &label[a..b];
            let a2 = a + (t.len() - t.trim_start().len());
            (a2, a2 + t.trim().len())
        })
        .filter(|(a, b)| b > a)
        .collect();
    if out.len() == 1 && &label[out[0].0..out[0].1] == "void" { Vec::new() } else { out }
}

/// The contract lines of a routine (inputs, outputs, clobbers, cost).
pub(crate) fn contract_lines(c: &zxc_contract::Contract, file: &str) -> Vec<String> {
    let mut v = Vec::new();
    let list = |ps: &[zxc_contract::Param]| ps.iter().map(|p| format!("{} = {} ({})", p.loc, p.name, p.ty)).collect::<Vec<_>>().join(", ");
    v.push(format!("in: {}", if c.inputs.is_empty() { "nothing".to_string() } else { list(&c.inputs) }));
    if !c.outputs.is_empty() {
        v.push(format!("out: {}", list(&c.outputs)));
    }
    v.push(format!("clobbers: {}", if c.clobbers.is_empty() { "nothing".to_string() } else { c.clobbers.to_string() }));
    if let Some(cost) = &c.cost {
        v.push(format!("cost: {cost} T"));
    }
    v.push(format!("asm routine {} ({file})", c.name));
    v
}

impl Project {
    /// A routine's `;@` contract and its file: the Kit's, else the
    /// project's own asm (its `;@` lines).
    pub(crate) fn contract_of(&mut self, name: &str) -> Option<(String, zxc_contract::Contract)> {
        if let Some(r) = self.kit.as_ref().and_then(|k| k.routines.get(name)).cloned() {
            return Some(r);
        }
        let defs = self.defs_of(&format!("g:{name}"));
        let d = defs.iter().find(|d| d.kind == SymbolKind::Label && Lang::of(&d.path) == Lang::Asm)?;
        let text = self.text(&d.path)?;
        let c = zxc_contract::parse_source(&text).contracts.into_iter().find(|c| c.name == name)?;
        Some((d.path.clone(), c))
    }

    /// Signature help at `pos` (U7.4): in C and BASIC the call whose
    /// parentheses the position is in; in asm a `call` (or `jp`) line's
    /// routine. `None` when the position is in no call that is known.
    pub fn signature_help(&mut self, path: &str, pos: Pos) -> Option<SignatureHelp> {
        let path = zx_pack::include::normalise(path);
        let text = self.text(&path)?;
        let lines = Lines::new(&text);
        let off = lines.offset_of(&text, pos);
        let lang = Lang::of(&path);
        match lang {
            Lang::C | Lang::Basic => {
                let (open, commas) = open_paren(&text, &lines, pos.line as usize, off, lang)?;
                // The name before the `(`.
                let b = text.as_bytes();
                let mut e = open;
                while e > 0 && (b[e - 1] == b' ' || b[e - 1] == b'\t') {
                    e -= 1;
                }
                let mut s = e;
                while s > 0 && (is_ident_byte(b[s - 1]) || (lang == Lang::Basic && b[s - 1] == b'$')) {
                    s -= 1;
                }
                if s == e {
                    return None;
                }
                let name = &text[s..e];
                if is_keyword(lang, name) {
                    return None;
                }
                let at = lines.pos_of(&text, s);
                let callee = Span { start: at, end: lines.pos_of(&text, e), start_offset: s, end_offset: e };
                let key = self.occ_at(&path, at).map(|(_, o)| o.key);
                let mut defs = match &key {
                    Some(k) => self.defs_of(k),
                    None => Vec::new(),
                };
                if defs.is_empty() {
                    // Not in the last analysis (being typed): by name.
                    let up = name.to_ascii_uppercase();
                    defs = self
                        .all_defs()
                        .into_iter()
                        .filter(|d| if lang == Lang::Basic { d.name.to_ascii_uppercase() == up } else { d.name == name })
                        .filter(|d| matches!(d.kind, SymbolKind::Function | SymbolKind::Macro))
                        .collect();
                }
                // A declaration in this language: a body before a
                // prototype, the game's before a binding.
                defs.retain(|d| Lang::of(&d.path) == lang && matches!(d.kind, SymbolKind::Function | SymbolKind::Macro));
                defs.sort_by_key(|d| (d.decl, d.path.starts_with("build/")));
                let d = defs.first()?.clone();
                let label = d.detail.clone();
                let params = param_ranges(&label, &d.name);
                let active = (commas < params.len().max(1)).then_some(commas).filter(|a| *a < params.len());
                let mut out = SignatureHelp { label, params, active, lines: Vec::new(), callee };
                let routine = key.as_deref().and_then(|k| k.strip_prefix("g:")).map(str::to_string).or_else(|| d.name.strip_prefix("kit_").map(str::to_string));
                if let Some(r) = routine
                    && let Some((file, c)) = self.contract_of(&r)
                {
                    out.lines = contract_lines(&c, &file);
                } else {
                    out.lines.push(format!("{}:{}", d.path, d.line + 1));
                }
                Some(out)
            }
            Lang::Asm => {
                let lt = lines.line(&text, pos.line as usize);
                let syn = tooling::line(lt).ok()?;
                let st = syn.stmts.iter().find(|s| matches!(s.keyword.as_str(), "CALL" | "JP" | "JR"))?;
                let (col, op) = st.operands.last()?;
                let name = op.trim();
                if name.is_empty() || !name.bytes().all(|c| is_ident_byte(c) || c == b'.') {
                    return None;
                }
                let (file, c) = self.contract_of(name)?;
                let label = c.signature();
                let params = param_ranges(&label, &c.name);
                let ls = lines.offset(pos.line as usize, 0);
                let bcol = lt.char_indices().nth(*col).map_or(lt.len(), |(i, _)| i);
                let s = ls + bcol;
                let callee = Span { start: lines.pos_of(&text, s), end: lines.pos_of(&text, s + name.len()), start_offset: s, end_offset: s + name.len() };
                Some(SignatureHelp { label, params, active: None, lines: contract_lines(&c, &file), callee })
            }
            _ => None,
        }
    }
}
