//! The inline-assembler adapter: `ASM ... END ASM` text (zxbasm syntax as
//! Boriel documents it) to Ferrite's assembler inside a compiled function.
//!
//! * A global label `name:` becomes `name equ $` (a real label would end
//!   the compiled function's scope of `.local` labels).
//! * A `.local` label is renamed per block (`.a3_loop`), so two ASM blocks
//!   of one function may use the same names.
//! * `PROC` / `LOCAL a, b` / `ENDP`: the LOCAL names are renamed per PROC
//!   (`__zxc_p3_a`); the PROC lines themselves disappear.
//! * `#include` inside ASM and zxbc runtime internals are errors.

/// One adapted block: the lines (with their source line index) and the
/// identifiers it names (for the runtime and Kit linking).
#[derive(Clone, Debug, Default)]
pub struct Adapted {
    pub lines: Vec<(String, usize)>,
    pub errors: Vec<(usize, String)>,
    pub symbols: Vec<String>,
}

fn ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '.'
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.'
}

/// Split a line into code and comment (`;` outside quotes).
fn split_comment(l: &str) -> (&str, &str) {
    let mut q: Option<char> = None;
    for (i, c) in l.char_indices() {
        match q {
            Some(x) if c == x => q = None,
            Some(_) => {}
            None if c == '"' => q = Some('"'),
            // `af'` is not a quote.
            None if c == '\'' && !l[..i].to_ascii_lowercase().ends_with("af") => q = Some('\''),
            None if c == ';' => return (&l[..i], &l[i..]),
            None => {}
        }
    }
    (l, "")
}

/// Rewrite identifiers in `code` through `f` (outside quotes).
fn map_idents(code: &str, f: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let b: Vec<char> = code.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut q: Option<char> = None;
    while i < b.len() {
        let c = b[i];
        if let Some(x) = q {
            out.push(c);
            if c == x {
                q = None;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            q = Some(c);
            out.push(c);
            i += 1;
            continue;
        }
        // Numbers like 0FFh or $FF are not identifiers.
        if c.is_ascii_digit() || c == '$' || c == '#' || c == '%' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '$' || b[i] == '#' || b[i] == '%') {
                out.push(b[i]);
                i += 1;
            }
            continue;
        }
        if ident_start(c) {
            let st = i;
            while i < b.len() && ident_char(b[i]) {
                i += 1;
            }
            // `af'`
            let w: String = b[st..i].iter().collect();
            match f(&w) {
                Some(r) => out.push_str(&r),
                None => out.push_str(&w),
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Adapt one ASM block; `k` makes its renamed labels unique.
pub fn adapt(lines: &[String], k: u32) -> Adapted {
    let mut out = Adapted::default();
    // PROC scopes: (id, local names).
    let mut procs: Vec<(u32, Vec<String>)> = Vec::new();
    let mut next_proc = 0u32;
    for (i, raw) in lines.iter().enumerate() {
        let raw = raw.trim_end_matches('\r');
        let (code, comment) = split_comment(raw);
        let trimmed = code.trim();
        let upper = trimmed.to_ascii_uppercase();
        let first = upper.split_whitespace().next().unwrap_or("");
        if trimmed.starts_with('#') {
            out.errors.push((i, format!("'{trimmed}' inside ASM is not supported (use #include outside the ASM block)")));
            continue;
        }
        if first == "PROC" {
            procs.push((k * 100 + next_proc, Vec::new()));
            next_proc += 1;
            out.lines.push((format!("; {}", raw.trim()), i));
            continue;
        }
        if first == "ENDP" {
            if procs.pop().is_none() {
                out.errors.push((i, "ENDP without PROC".into()));
            }
            out.lines.push((format!("; {}", raw.trim()), i));
            continue;
        }
        if first == "LOCAL" {
            let names = trimmed[5..].split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            match procs.last_mut() {
                Some(p) => p.1.extend(names),
                None => out.errors.push((i, "LOCAL outside PROC".into())),
            }
            out.lines.push((format!("; {}", raw.trim()), i));
            continue;
        }
        let mut rename = |w: &str| -> Option<String> {
            if let Some(rest) = w.strip_prefix('.') {
                if rest.is_empty() {
                    return None;
                }
                return Some(format!(".a{k}_{rest}"));
            }
            for (id, names) in procs.iter().rev() {
                if names.iter().any(|n| n == w) {
                    return Some(format!("__zxc_p{id}_{w}"));
                }
            }
            None
        };
        // A label at the start of the line.
        let lead_ws = code.starts_with(char::is_whitespace);
        let mut label: Option<String> = None;
        let mut rest = code.to_string();
        if !trimmed.is_empty() {
            let t = trimmed;
            let end = t.find(|c: char| !ident_char(c)).unwrap_or(t.len());
            let name = &t[..end];
            let after = &t[end..];
            let is_label = !name.is_empty()
                && ident_start(name.chars().next().unwrap())
                && (after.starts_with(':') || (!lead_ws && !is_mnemonic(name) && !after.trim_start().to_ascii_uppercase().starts_with("EQU")));
            if is_label {
                label = Some(name.to_string());
                rest = after.strip_prefix(':').unwrap_or(after).to_string();
            } else if !lead_ws && !name.is_empty() && after.trim_start().to_ascii_uppercase().starts_with("EQU") {
                // `name EQU value` stays (renamed if LOCAL).
                let r = map_idents(code, &mut rename);
                out.lines.push((format!("{r}{comment}"), i));
                collect(&r, &mut out.symbols);
                continue;
            }
        }
        if let Some(name) = label {
            let renamed = rename(&name).unwrap_or(name.clone());
            if renamed.starts_with('.') {
                out.lines.push((format!("{renamed}:"), i));
            } else {
                out.lines.push((format!("{renamed} equ $"), i));
            }
        }
        let body = map_idents(&rest, &mut rename);
        if !body.trim().is_empty() || !comment.is_empty() {
            let b = if body.trim().is_empty() { String::new() } else { format!("        {}", body.trim()) };
            out.lines.push((format!("{b}{}{comment}", if b.is_empty() || comment.is_empty() { "" } else { "  " }), i));
            collect(&body, &mut out.symbols);
        }
    }
    if !procs.is_empty() {
        out.errors.push((lines.len().saturating_sub(1), "PROC without ENDP".into()));
    }
    out
}

/// Identifiers that may name runtime or Kit symbols.
fn collect(code: &str, out: &mut Vec<String>) {
    map_idents(code, &mut |w| {
        if !w.starts_with('.') && !out.iter().any(|x| x == w) {
            out.push(w.to_string());
        }
        None
    });
}

fn is_mnemonic(w: &str) -> bool {
    const M: &[&str] = &[
        "ADC", "ADD", "AND", "BIT", "CALL", "CCF", "CP", "CPD", "CPDR", "CPI", "CPIR", "CPL", "DAA", "DEC", "DI", "DJNZ", "EI",
        "EX", "EXX", "HALT", "IM", "IN", "INC", "IND", "INDR", "INI", "INIR", "JP", "JR", "LD", "LDD", "LDDR", "LDI", "LDIR",
        "NEG", "NOP", "OR", "OTDR", "OTIR", "OUT", "OUTD", "OUTI", "POP", "PUSH", "RES", "RET", "RETI", "RETN", "RL", "RLA",
        "RLC", "RLCA", "RLD", "RR", "RRA", "RRC", "RRCA", "RRD", "RST", "SBC", "SCF", "SET", "SLA", "SLL", "SRA", "SRL",
        "SUB", "XOR", "DB", "DEFB", "DW", "DEFW", "DS", "DEFS", "DM", "DEFM", "ORG", "ALIGN", "INCBIN", "BYTE", "WORD",
    ];
    M.contains(&w.to_ascii_uppercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_adapted() {
        let src: Vec<String> = [
            "    ld a,(ix+5) ; arg",
            "loop:",
            "    djnz loop",
            ".x: inc a",
            "    jr nz,.x",
            "    PROC",
            "    LOCAL inner",
            "inner: ex af,af'",
            "    jp inner",
            "    ENDP",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let a = adapt(&src, 7);
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        let t: Vec<&str> = a.lines.iter().map(|l| l.0.as_str()).collect();
        assert_eq!(
            t,
            [
                "        ld a,(ix+5)  ; arg",
                "loop equ $",
                "        djnz loop",
                ".a7_x:",
                "        inc a",
                "        jr nz,.a7_x",
                "; PROC",
                "; LOCAL inner",
                "__zxc_p700_inner equ $",
                "        ex af,af'",
                "        jp __zxc_p700_inner",
                "; ENDP",
            ]
        );
    }
}
