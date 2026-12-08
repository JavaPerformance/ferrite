//! Removing unreferenced assembler routines (`[kit] strip`): the Kit's
//! modules and the project's own asm are linked whole; a routine with a
//! `;@` contract that nothing references is left out.
//!
//! A routine is the text from its contract line to the next contract (or
//! the end of its file). It stays when anything kept names one of its
//! labels (global labels, local `.x` labels as `routine.x`, EQUs) in any
//! form: instructions, data (`dw` tables), EQU expressions, and every `;@`
//! line other than contract signatures (records with `fn<...>` fields,
//! patches, hooks, configuration). Compiled code, the runtime and every
//! line outside a routine are always kept and count as references. A
//! routine whose last instruction is not an unconditional jump or return
//! falls through into the next one, which then stays with it. A routine
//! with conditional assembly, macros, `org` or includes inside is never
//! removed. Generated alias lines (`_kit_x equ x`) go with their target.
//!
//! The runtime (M12a, `Piece::runtime`) is linked by routine the same way,
//! with three differences: before its first contract every labelled line
//! (data such as `__zxc_l`, EQUs) starts a unit of its own; its `;@` lines
//! are declarations, never references; and conditional assembly (`IF
//! __ZXC_CHECKS` ... `ENDIF`) does not pin a routine: the directives are
//! always kept, the lines between them go with their routine, both
//! branches' names count as references, and an instruction inside a
//! conditional is taken to fall through.

use std::collections::{HashMap, HashSet};

/// One piece of assembler text and what may be removed from it.
pub struct Piece<'a> {
    pub text: &'a str,
    /// Routines with contracts may be removed.
    pub strippable: bool,
    /// Generated aliases (`name equ target`): each line kept only when its
    /// name is used.
    pub aliases: bool,
    /// A runtime module (with `strippable`): see the module comment.
    pub runtime: bool,
}

/// The lines to keep (per piece, per line) and the names of the removed
/// routines.
pub struct Plan {
    pub keep: Vec<Vec<bool>>,
    pub removed: Vec<String>,
    /// Per piece: something of it is kept besides comments, blank lines
    /// and conditional directives (a runtime module that is not is left
    /// out whole).
    pub used: Vec<bool>,
}

fn code_part(line: &str) -> &str {
    // The comment starts at the first `;` outside a string.
    let mut in_str = false;
    for (i, ch) in line.char_indices() {
        match ch {
            '"' => in_str = !in_str,
            ';' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

/// Identifiers outside strings (locals resolved against `scope`).
fn tokens(code: &str, scope: &str, out: &mut Vec<String>) {
    let mut cur = String::new();
    let mut in_str = false;
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if cur.is_empty() {
            return;
        }
        let t = std::mem::take(cur);
        if t.starts_with('.') {
            out.push(format!("{scope}{t}"));
        } else if !t.starts_with(|c: char| c.is_ascii_digit()) {
            out.push(t);
        }
    };
    for ch in code.chars() {
        if ch == '"' {
            in_str = !in_str;
            flush(&mut cur, out);
            continue;
        }
        if !in_str && (ch.is_ascii_alphanumeric() || ch == '_' || ch == '.') {
            cur.push(ch);
        } else {
            flush(&mut cur, out);
        }
    }
    flush(&mut cur, out);
}

/// The label a line defines (column 1, or `name:`), if any.
fn label_of(code: &str) -> Option<&str> {
    let t = code.trim_start();
    let first: &str = t.split(|c: char| c.is_whitespace() || c == ':').next().unwrap_or("");
    if first.is_empty() || !first.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '.') {
        return None;
    }
    let col1 = !code.starts_with(|c: char| c.is_whitespace());
    let colon = t[first.len()..].starts_with(':');
    (col1 || colon).then_some(first)
}

fn mnemonic(code: &str) -> Option<String> {
    let mut t = code.trim();
    if let Some(l) = label_of(code) {
        let rest = code.trim_start();
        t = rest[l.len()..].trim_start_matches(':').trim();
    }
    t.split_whitespace().next().map(|w| w.to_ascii_lowercase())
}

/// The last instruction never falls through.
fn ends_flow(code: &str) -> bool {
    let Some(m) = mnemonic(code) else { return false };
    let rest = code.trim().to_ascii_lowercase();
    let ops = rest.split_once(&m).map_or("", |(_, b)| b).trim();
    match m.as_str() {
        "ret" | "reti" | "retn" => ops.is_empty(),
        "jp" | "jr" => !ops.contains(','),
        _ => false,
    }
}

const CONDITIONALS: [&str; 5] = ["if", "ifdef", "ifndef", "else", "endif"];

const BLOCKERS: [&str; 12] = ["if", "ifdef", "ifndef", "else", "endif", "macro", "endm", "org", "include", "end", "ent", "phase"];

const DATA: [&str; 9] = ["db", "dw", "ds", "defb", "defw", "defs", "dm", "defm", "incbin"];

/// Plan what to keep.
pub fn plan(pieces: &[Piece]) -> Plan {
    // Units: 0 = everything always kept; then one per routine and one per
    // alias line.
    let mut unit_of: Vec<Vec<usize>> = Vec::new();
    let mut names: Vec<String> = vec![String::new()];
    let mut blocked: Vec<bool> = vec![false];
    let mut defs: HashMap<String, usize> = HashMap::new();
    let mut refs: Vec<Vec<String>> = vec![Vec::new()];
    let mut falls: Vec<(usize, usize)> = Vec::new();
    // Per piece, per line: not a comment, blank line or conditional.
    let mut content: Vec<Vec<bool>> = Vec::new();
    for p in pieces {
        let lines: Vec<&str> = p.text.lines().collect();
        let mut units = vec![0usize; lines.len()];
        // Contract signature lines (definitions, not references).
        let decls = if p.strippable { zxc_contract::parse_source(p.text) } else { Default::default() };
        let sig_lines: HashSet<usize> = decls.contracts.iter().map(|c| c.line).collect();
        let mut starts: Vec<(usize, String)> = decls.contracts.iter().map(|c| (c.line, c.name.clone())).collect();
        starts.sort();
        if p.strippable {
            for (k, (line, name)) in starts.iter().enumerate() {
                let end = starts.get(k + 1).map_or(lines.len(), |(l, _)| l - 1);
                let u = names.len();
                names.push(name.clone());
                blocked.push(false);
                refs.push(Vec::new());
                for x in units.iter_mut().take(end).skip(line - 1) {
                    *x = u;
                }
            }
        }
        let rt = p.strippable && p.runtime;
        if rt {
            // Before the first contract: a unit per labelled line (to the
            // next one).
            let mut cur = 0usize;
            for (i, line) in lines.iter().enumerate() {
                if units[i] != 0 {
                    break;
                }
                if !line.trim_start().starts_with(';')
                    && let Some(l) = label_of(code_part(line))
                    && !l.starts_with('.')
                {
                    cur = names.len();
                    names.push(String::new());
                    blocked.push(false);
                    refs.push(Vec::new());
                }
                units[i] = cur;
            }
        }
        let mut scope = String::new();
        // Per line: an instruction, and whether control never passes it.
        let mut inst: Vec<Option<bool>> = vec![None; lines.len()];
        let mut rept: HashMap<usize, i32> = HashMap::new();
        // (runtime: conditional directive lines, and the depth)
        let mut cond: Vec<bool> = vec![false; lines.len()];
        let mut depth = 0i32;
        for (i, line) in lines.iter().enumerate() {
            let mut u = units[i];
            let code = code_part(line);
            if p.aliases {
                // `name equ target`: its own unit.
                if let Some(l) = label_of(code) {
                    u = names.len();
                    names.push(String::new());
                    blocked.push(false);
                    refs.push(Vec::new());
                    units[i] = u;
                    defs.insert(l.to_string(), u);
                    let mut t = Vec::new();
                    tokens(&code.trim_start()[l.len()..], "", &mut t);
                    refs[u].extend(t);
                }
                continue;
            }
            let trimmed = line.trim_start();
            if rt && trimmed.starts_with(";@") {
                continue;
            }
            if let Some(decl) = trimmed.strip_prefix(";@") {
                // Every `;@` line but a contract signature names things.
                if !sig_lines.contains(&(i + 1)) {
                    // (`readonly by r` on a field or variable names the
                    // routine that writes it: not a use of r.)
                    let w = decl.trim_start();
                    let decl = match w.split_once(" by ") {
                        Some((head, tail)) if w.starts_with("field ") || w.starts_with("var ") => {
                            format!("{head} {}", tail.split_once(char::is_whitespace).map_or("", |(_, r)| r))
                        }
                        _ => decl.to_string(),
                    };
                    tokens(&decl, &scope, &mut refs[0]);
                }
                continue;
            }
            if let Some(l) = label_of(code) {
                let full = if l.starts_with('.') { format!("{scope}{l}") } else { l.to_string() };
                if !l.starts_with('.') {
                    scope = l.to_string();
                }
                if u != 0 {
                    defs.insert(full, u);
                }
            }
            let mut t = Vec::new();
            let body = match label_of(code) {
                Some(l) => code.trim_start()[l.len()..].trim_start_matches(':'),
                None => code,
            };
            tokens(body, &scope, &mut t);
            refs[u].extend(t);
            if let Some(m) = mnemonic(code) {
                if rt && CONDITIONALS.contains(&m.as_str()) {
                    cond[i] = true;
                    match m.as_str() {
                        "if" | "ifdef" | "ifndef" => depth += 1,
                        "endif" => depth -= 1,
                        _ => {}
                    }
                    continue;
                }
                if u != 0 {
                    if BLOCKERS.contains(&m.as_str()) {
                        blocked[u] = true;
                    }
                    match m.as_str() {
                        "rept" => *rept.entry(u).or_default() += 1,
                        "endr" => *rept.entry(u).or_default() -= 1,
                        _ => {}
                    }
                }
                if !DATA.contains(&m.as_str()) && m != "equ" && !t_is_equ(code) && !BLOCKERS.contains(&m.as_str()) {
                    // (inside a conditional: it may not be assembled)
                    inst[i] = Some(ends_flow(code) && depth == 0);
                }
            }
        }
        for (u, n) in rept {
            if n != 0 {
                blocked[u] = true;
            }
        }
        // Fall-through into the next routine (from a routine or from the
        // text before it).
        let mut last: Option<bool> = None;
        for i in 0..lines.len() {
            if i > 0 && units[i] != units[i - 1] {
                if last == Some(false) {
                    falls.push((units[i - 1], units[i]));
                }
                last = None;
            }
            if let Some(e) = inst[i] {
                last = Some(e);
            }
        }
        if depth != 0 {
            // (unbalanced: the directives stay where they are, pinned)
            for (i, c) in cond.iter_mut().enumerate() {
                if *c {
                    blocked[units[i]] = true;
                    *c = false;
                }
            }
        }
        // Conditional directives are always kept.
        for (i, c) in cond.iter().enumerate() {
            if *c {
                units[i] = 0;
            }
        }
        content.push(lines.iter().zip(&cond).map(|(l, c)| !c && !code_part(l).trim().is_empty()).collect());
        unit_of.push(units);
    }
    // What is reachable from the always-kept text.
    let n = names.len();
    let mut live = vec![false; n];
    let mut work = vec![0usize];
    live[0] = true;
    for (u, b) in blocked.iter().enumerate() {
        if *b && !live[u] {
            live[u] = true;
            work.push(u);
        }
    }
    while let Some(u) = work.pop() {
        let mut next: Vec<usize> = refs[u].iter().filter_map(|t| defs.get(t).copied()).collect();
        next.extend(falls.iter().filter(|(a, _)| *a == u).map(|(_, b)| *b));
        for v in next {
            if !live[v] {
                live[v] = true;
                work.push(v);
            }
        }
    }
    let keep: Vec<Vec<bool>> = unit_of.iter().map(|us| us.iter().map(|&u| live[u]).collect()).collect();
    let removed = (1..n).filter(|&u| !live[u] && !names[u].is_empty()).map(|u| names[u].clone()).collect();
    let used = keep.iter().zip(&content).map(|(k, c)| k.iter().zip(c).any(|(k, c)| *k && *c)).collect();
    Plan { keep, removed, used }
}

fn t_is_equ(code: &str) -> bool {
    code.split_whitespace().nth(1).is_some_and(|w| w.eq_ignore_ascii_case("equ") || w == "=")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreferenced_routines_go() {
        let kit = "\
;@ module m
;@ r1()
r1:     ld a,1
.l:     djnz .l
        ret
;@ r2()
r2:     call r3
        ret
;@ r3()
r3:     ld a,2
;@ r4()
r4:     ret
;@ r5()
r5:     jp r5.x
.x:     ret
";
        let code = "        call r2\n";
        let p = plan(&[Piece { text: code, strippable: false, aliases: false, runtime: false }, Piece { text: kit, strippable: true, aliases: false, runtime: false }]);
        // r2 is called, r3 by r2, r4 because r3 falls into it.
        assert_eq!(p.removed, vec!["r1".to_string(), "r5".to_string()]);
        let kept: Vec<&str> = kit.lines().zip(&p.keep[1]).filter(|(_, k)| **k).map(|(l, _)| l).collect();
        assert!(kept.contains(&"r2:     call r3") && kept.contains(&"r4:     ret") && !kept.contains(&"r1:     ld a,1"));
    }

    #[test]
    fn any_reference_keeps() {
        let kit = ";@ r1()\nr1:     ret\n;@ r2()\nr2:     ret\n;@ r3()\nr3:     ret\ntable:  dw r3\n";
        let code = "        ld hl,r1+1\n;@ struct s { fn<r2> f }\n";
        let p = plan(&[Piece { text: code, strippable: false, aliases: false, runtime: false }, Piece { text: kit, strippable: true, aliases: false, runtime: false }]);
        // `table` is inside r3's range and unreferenced: r3 goes with it.
        assert_eq!(p.removed, vec!["r3".to_string()]);
        let aliases = "_kit_r3 equ r3\n_kit_r1 equ r1\n";
        let p = plan(&[
            Piece { text: "        call _kit_r1\n", strippable: false, aliases: false, runtime: false },
            Piece { text: aliases, strippable: false, aliases: true, runtime: false },
            Piece { text: kit, strippable: true, aliases: false, runtime: false },
        ]);
        assert_eq!(p.removed, vec!["r2".to_string(), "r3".to_string()]);
        assert_eq!(p.keep[1], vec![false, true]);
    }

    #[test]
    fn the_runtime_by_routine() {
        let rt = "\
; header
K       equ 5
var_a:
        ds 2
;@ r1(HL=x:u16)
;@   requires operands in var_a
r1:     ld a,K
    IF CHECKS
        call r3
    ELSE
        ret
    ENDIF
;@ r2()
r2:     ld (var_a),hl
        ret
;@ r3()
r3:     ret
;@ r4()
r4:     ret
";
        let piece = |code| [Piece { text: code, strippable: false, aliases: false, runtime: false }, Piece { text: rt, strippable: true, aliases: false, runtime: true }];
        // r1 names K and (in a conditional) r3; its last instruction is in
        // a conditional, so it may fall into r2, which names var_a. The
        // contract's `requires` line names nothing.
        let p = plan(&piece("        call r1\n"));
        assert_eq!(p.removed, vec!["r4".to_string()]);
        assert!(p.used[1]);
        let p = plan(&piece("        call r3\n"));
        assert_eq!(p.removed, vec!["r1".to_string(), "r2".to_string(), "r4".to_string()]);
        let kept: Vec<&str> = rt.lines().zip(&p.keep[1]).filter(|(_, k)| **k).map(|(l, _)| l.trim()).collect();
        // (the directives stay; the header's EQU and data go with nothing
        // naming them)
        assert!(kept.contains(&"IF CHECKS") && kept.contains(&"ENDIF") && kept.contains(&"r3:     ret"), "{kept:?}");
        assert!(!kept.contains(&"K       equ 5") && !kept.contains(&"var_a:") && !kept.contains(&"call r3"), "{kept:?}");
        // Nothing named: the module is not used at all.
        let p = plan(&piece("        nop\n"));
        assert!(!p.used[1]);
    }

    #[test]
    fn conditional_assembly_keeps() {
        let kit = ";@ r1()\nr1:     ret\n        IFDEF X\n        ret\n        ENDIF\n;@ r2()\nr2:     ret\n";
        let p = plan(&[Piece { text: kit, strippable: true, aliases: false, runtime: false }]);
        assert_eq!(p.removed, vec!["r2".to_string()]);
    }
}
