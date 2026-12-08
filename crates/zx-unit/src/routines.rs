//! A project's routines: global code labels in assembler source, the
//! comment block of each (what it does, inputs, outputs, clobbered
//! registers, cost) and its machine-readable `;@` contract, if it has one
//! (docs/compilers/DESIGN.md, parsed by `zxc_contract`). Data labels and
//! EQU constants are not routines.

pub use zxc_contract::{Contract, ContractError, Declarations};

/// One routine found in a source file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routine {
    pub name: String,
    /// 1-based first and last line.
    pub line: usize,
    pub end: usize,
    /// The header comment for people: decoration, a leading `name:` and
    /// the `;@` contract lines removed.
    pub comment: Vec<String>,
    /// Its `;@` contract: from anywhere in the file, so one comment block
    /// may hold the contracts of several routines.
    pub contract: Option<Contract>,
}

/// Every `;@` declaration of a file: contracts (also of hooks, which are
/// not routines), `var` and `const` exports, and errors with lines.
pub fn declarations(text: &str) -> Declarations {
    zxc_contract::parse_source(text)
}

/// Is this a `;@` contract line (or a code line ending in one)?
pub fn is_contract_line(line: &str) -> bool {
    zxc_contract::contract_comment(line).is_some()
}

/// The name of a global label defined on this line (`name:` in column 1;
/// local `.labels` and dotted names are not global), and the rest of the
/// line after the colon.
pub fn global_label(line: &str) -> Option<(&str, &str)> {
    let first = line.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let n = line.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(line.len());
    let rest = line[n..].strip_prefix(':')?;
    Some((&line[..n], rest.strip_prefix(':').unwrap_or(rest)))
}

/// A line without its comment (`;` outside quotes).
pub fn code_part(line: &str) -> &str {
    let mut quote = None;
    for (i, c) in line.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, ';') => return &line[..i],
            _ => {}
        }
    }
    line
}

pub fn comment_part(line: &str) -> Option<&str> {
    let code = code_part(line);
    line.get(code.len()..).filter(|c| c.starts_with(';')).map(|c| c.trim_start_matches(';'))
}

/// Comment text without decoration (`; ---- text ----` -> `text`).
fn clean_comment(c: &str) -> String {
    c.trim().trim_matches(|ch: char| "-=*~#_".contains(ch) || ch.is_whitespace()).to_string()
}

/// What a label's first statement is: code, data, or a constant.
fn is_code(first: &str) -> bool {
    let word = first.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    let word = word.trim_start_matches('.');
    !matches!(
        word,
        "equ" | "=" | "defl" | "db" | "defb" | "dw" | "defw" | "ds" | "defs" | "dz" | "defm" | "dm" | "dc" | "incbin"
            | "block" | "byte" | "word" | "dd" | "defd"
    ) && !first.trim_start().starts_with('=')
}

/// The routines of one file.
pub fn parse(text: &str) -> Vec<Routine> {
    let lines: Vec<&str> = text.lines().collect();
    let labels: Vec<usize> = (0..lines.len()).filter(|&i| global_label(lines[i]).is_some()).collect();
    let is_comment = |l: &str| l.trim_start().starts_with(';');
    // Comment lines directly above line i (no blank line between).
    let above = |i: usize| {
        let mut k = i;
        while k > 0 && is_comment(lines[k - 1]) {
            k -= 1;
        }
        k
    };
    let decls = declarations(text);
    // People's text: comments other than `;@` lines.
    let prose = |l: &str| if is_contract_line(l) { String::new() } else { clean_comment(comment_part(l).unwrap_or("")) };
    let mut out = Vec::new();
    for (n, &i) in labels.iter().enumerate() {
        let (name, rest) = global_label(lines[i]).unwrap_or_default();
        // The first statement: on the label's line or below it.
        let mut first = code_part(rest).trim().to_string();
        let mut j = i + 1;
        while first.is_empty() && j < lines.len() {
            let l = lines[j];
            let code = code_part(l).trim();
            match global_label(l) {
                Some((_, r)) => first = code_part(r).trim().to_string(),
                None if code.starts_with('.') => {
                    first = code.split_once(':').map_or("", |(_, r)| r).trim().to_string();
                }
                None => first = code.to_string(),
            }
            j += 1;
        }
        if !first.is_empty() && !is_code(&first) {
            continue;
        }
        let mut comment: Vec<String> = lines[above(i)..i].iter().map(|l| prose(l)).collect();
        if comment_part(lines[i]).is_some() {
            comment.push(prose(lines[i]));
        }
        let mut k = i + 1;
        while k < lines.len() && is_comment(lines[k]) {
            comment.push(prose(lines[k]));
            k += 1;
        }
        comment.retain(|c| !c.is_empty());
        // "name: text" (the kit's style) -> "text".
        for c in comment.iter_mut() {
            if let Some(r) = c.strip_prefix(name).and_then(|r| r.strip_prefix(':').or_else(|| r.strip_prefix(" -"))) {
                *c = r.trim().to_string();
            }
        }
        comment.retain(|c| !c.is_empty());
        let mut end = labels.get(n + 1).map_or(lines.len(), |&next| above(next));
        while end > i + 1 && lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        let contract = decls.contract(name).cloned();
        out.push(Routine { name: name.to_string(), line: i + 1, end: end.max(i + 1), comment, contract });
    }
    out
}

/// Is this an assembler source file name?
pub fn is_source(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".asm", ".z80", ".s", ".inc", ".a80"].iter().any(|e| lower.ends_with(e))
}

/// The 1-based line defining global label `name` in `text` (`name:` or
/// `name ` in column 1).
pub fn label_line(text: &str, name: &str) -> Option<usize> {
    text.lines().position(|l| {
        l.strip_prefix(name).is_some_and(|r| r.is_empty() || r.starts_with([':', ' ', '\t', ';']))
    })
    .map(|i| i + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_routines_and_their_contracts() {
        let src = "\
; =====
; draw: put glyph A at B,C.
; Clobbers AF.
; =====
draw:
        ld a,1
.loop:  djnz .loop
        ret

score:  dw 0
SPEED:  equ 3
tbl:
        db 1,2,3

; ---- getters ----
get_x:                  ; HL = x
        ld hl,(x)
        ret
jp_hl:  jp (hl)
inner:
        ; in: A = n
        ; out: carry set when n > 3
        cp 4
        ccf
        ret
";
        let r = parse(src);
        let names: Vec<&str> = r.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["draw", "get_x", "jp_hl", "inner"], "data and constants are not routines");
        assert_eq!(r[0].comment, ["put glyph A at B,C.", "Clobbers AF."], "the name prefix and rules are dropped");
        assert_eq!((r[0].line, r[0].end), (5, 8));
        assert_eq!(r[1].comment, ["getters", "HL = x"]);
        assert!(r[2].comment.is_empty());
        assert_eq!(r[3].comment, ["in: A = n", "out: carry set when n > 3"]);
        assert_eq!(code_part("ld a,';' ; comment"), "ld a,';' ");
        assert_eq!(label_line(src, "get_x"), Some(16));
        assert_eq!(label_line(src, "get"), None);
        assert!(r.iter().all(|r| r.contract.is_none()));
    }

    /// `;@` lines are the machine-readable contract: kept out of the
    /// comment people read, parsed into `contract` (also when the block
    /// above another routine holds it).
    #[test]
    fn contract_lines() {
        let src = "\
; ---------------------------------------------------------------------
; print_glyph: draw glyph A at cell B = column, C = row with attribute
; E. B, C, E are kept.
;@ print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=attr:u8)
;@   clobbers AF AF' D HL
;@   cost 386
; ---------------------------------------------------------------------
print_glyph:
        ret

; slot: A = slot -> IX. Clobbers AF.
;@ slot(A=slot:u8) -> IX=p:ptr
;@   clobbers AF
; show: as slot, and shows it.
;@ show(A=slot:u8) -> IX=p:ptr
;@   clobbers AF
slot:   ret

show:   ret
plain:  ret             ;@ plain() clobbers F
;@ hook()
;@   clobbers all
;@ bad(Q=x:u8)
";
        let r = parse(src);
        let names: Vec<&str> = r.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["print_glyph", "slot", "show", "plain"]);
        assert_eq!(r[0].comment, ["draw glyph A at cell B = column, C = row with attribute", "E. B, C, E are kept."]);
        let c = r[0].contract.as_ref().unwrap();
        assert_eq!(c.to_line(), "print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=attr:u8) clobbers AF D HL AF' cost 386");
        assert_eq!(c.line, 4);
        assert_eq!(r[1].comment, ["A = slot -> IX. Clobbers AF.", "show: as slot, and shows it."]);
        assert_eq!(r[1].contract.as_ref().unwrap().signature(), "slot(A=slot:u8) -> IX=p:ptr");
        assert!(r[2].comment.is_empty(), "show has no block of its own");
        assert_eq!(r[2].contract.as_ref().unwrap().name, "show", "its contract is in slot's block");
        assert!(r[3].comment.is_empty());
        assert_eq!(r[3].contract.as_ref().unwrap().clobbers.to_string(), "F");
        let d = declarations(src);
        assert!(d.contract("hook").is_some(), "a hook's contract is not a routine's");
        assert_eq!(d.errors.len(), 1);
        assert_eq!(d.errors[0].line, 23);
        assert!(is_contract_line(";@   cost 3") && is_contract_line("  ret ;@ f()") && !is_contract_line("; @ f()"));
    }
}
