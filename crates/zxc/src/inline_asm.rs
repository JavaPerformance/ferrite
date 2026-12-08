//! `;@ inline [N]`: hand-written routines compiled callers paste in
//! instead of calling (saving CALL and RET, 27 T-states). The register
//! contract is honoured exactly as for a call; only the CALL becomes the
//! body. A routine qualifies when its body, from its label to its one
//! final `ret`, is at most N bytes of plain instructions with local
//! branches: no other label than locals, no other return, no jump out, no
//! data or directives, no stack tricks (pushes and pops balanced, SP not
//! otherwise touched), no `;@ patch` and nothing addressing its own labels
//! (self-modifying code). Local labels are renamed per copy; each copy is
//! an inline site in the debug information (its lines are the routine's
//! own source lines).

use zxc_z80::minst::{MInst, Mn, Op, R16};
use zxc_z80::{InlineAsm, Item};

use crate::AsmInput;

fn code_part(line: &str) -> &str {
    line.split(';').next().unwrap_or("")
}

/// The routines of `asm` that qualify.
pub fn collect(asm: &AsmInput) -> Vec<InlineAsm> {
    let mut out = Vec::new();
    for p in &asm.pieces {
        let decls = zxc_contract::parse_source(&p.text);
        if decls.contracts.iter().all(|c| c.inline.is_none()) {
            continue;
        }
        let lines: Vec<&str> = p.text.lines().collect();
        let patched: Vec<usize> = decls.patches.iter().map(|x| x.line).collect();
        for c in decls.contracts.iter().filter(|c| c.inline.is_some()) {
            if let Some(ia) = body(c, &lines, &p.origins, &patched) {
                out.push(ia);
            }
        }
    }
    out
}

fn body(c: &zxc_contract::Contract, lines: &[&str], origins: &[(usize, u32)], patched: &[usize]) -> Option<InlineAsm> {
    let limit = c.inline?;
    // The routine's label, after the contract.
    let mut k = c.line;
    let first_code = loop {
        let l = lines.get(k)?;
        let code = code_part(l);
        if l.trim_start().starts_with(';') || code.trim().is_empty() {
            k += 1;
            continue;
        }
        let rest = code.strip_prefix(c.name.as_str())?;
        if !rest.starts_with([':', ' ', '\t']) && !rest.is_empty() {
            return None;
        }
        break rest.trim_start_matches(':').to_string();
    };
    let mut body: Vec<(Item, usize, u32)> = Vec::new();
    let mut locals: Vec<String> = Vec::new();
    let mut bytes = 0u16;
    let mut sp = 0i32;
    let mut text = Some(first_code);
    loop {
        if patched.contains(&(k + 1)) {
            return None;
        }
        let (src, line) = *origins.get(k)?;
        let code = text.take().unwrap_or_else(|| code_part(lines[k]).to_string());
        let mut t = code.trim();
        // A local label, maybe with an instruction after it.
        if t.starts_with('.') {
            let (l, rest) = t.split_once(|ch: char| ch == ':' || ch.is_whitespace()).unwrap_or((t, ""));
            locals.push(l.to_string());
            body.push((Item::Label(l.to_string()), src, line));
            t = rest.trim_start_matches(':').trim();
        } else if !code.starts_with([' ', '\t']) && !t.is_empty() && !body.is_empty() {
            // Another global label.
            return None;
        }
        if !t.is_empty() {
            let i = MInst::parse(t)?;
            match (i.mn, i.ops.as_slice()) {
                (Mn::Ret, []) => break,
                (Mn::Ret, _) => return None,
                (Mn::Push, _) => sp -= 2,
                (Mn::Pop, _) => {
                    sp += 2;
                    if sp > 0 {
                        return None;
                    }
                }
                (Mn::Ld, [Op::RR(R16::SP), _]) | (Mn::Ex, [Op::Ind(R16::SP), _]) => return None,
                (Mn::Add | Mn::Adc | Mn::Sbc, [_, Op::RR(R16::SP)]) | (Mn::Inc | Mn::Dec, [Op::RR(R16::SP)]) => return None,
                (Mn::Jp | Mn::Jr | Mn::Djnz, ops) => {
                    // Only local branches.
                    match ops.last() {
                        Some(Op::Label(l)) if l.starts_with('.') => {}
                        _ => return None,
                    }
                }
                _ => {}
            }
            // Nothing addresses the routine's own code.
            let own = |s: &str| {
                s.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '.'))
                    .any(|w| w == c.name || w.starts_with('.') || w.starts_with(&format!("{}.", c.name)))
            };
            if !matches!(i.mn, Mn::Jp | Mn::Jr | Mn::Djnz)
                && i.ops.iter().any(|o| matches!(o, Op::Imm(x) | Op::Mem(x) if x.sym.as_deref().is_some_and(own)))
            {
                return None;
            }
            bytes += i.cost().bytes as u16;
            body.push((Item::Inst(i), src, line));
        }
        k += 1;
        if k >= lines.len() || bytes > limit {
            return None;
        }
    }
    // Branch targets must be the routine's own locals.
    for (item, ..) in &body {
        if let Item::Inst(i) = item
            && let Some(Op::Label(l)) = i.ops.last()
            && matches!(i.mn, Mn::Jp | Mn::Jr | Mn::Djnz)
            && !locals.contains(l)
        {
            return None;
        }
    }
    (sp == 0 && bytes <= limit).then(|| InlineAsm { symbol: c.name.clone(), body, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceFile;

    fn one(text: &str) -> Vec<InlineAsm> {
        collect(&AsmInput::from_files(&[SourceFile::new("k.asm", text)]))
    }

    #[test]
    fn qualifying_routines() {
        let ok = one(";@ r1(A=x:u8) -> A=y:u8\n;@   inline\nr1:     and 7\n        jr z,.z\n        inc a\n.z:     ret\n");
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].bytes, 5);
        assert_eq!(ok[0].body.len(), 4);
        // Too big, two returns, a jump out, unbalanced stack, not marked.
        assert!(one(";@ r1()\n;@   inline 2\nr1:     ld hl,0\n        ret\n").is_empty());
        assert!(one(";@ r1()\n;@   inline\nr1:     ret z\n        ret\n").is_empty());
        assert!(one(";@ r1()\n;@   inline\nr1:     jp other\n").is_empty());
        assert!(one(";@ r1()\n;@   inline\nr1:     pop hl\n        ret\n").is_empty());
        assert!(one(";@ r1()\nr1:     nop\n        ret\n").is_empty());
        assert!(one(";@ r1()\n;@   inline\nr1:     ld (r1+1),a\n        ret\n").is_empty());
        assert!(one(";@ r1()\n;@   inline\nr1:     ld hl,r1/2+1\n        ret\n").is_empty());
        assert_eq!(one(";@ r1()\n;@   inline\nr1:     ld a,TAB/256\n        ret\n").len(), 1);
    }
}
