//! Does a routine page $C000-$FFFF or use memory there? (M10b) A banked
//! function (128K) runs with its own bank at $C000; a hand-written routine
//! it calls runs the same way. That is harmless unless the routine pages
//! (an OUT to $7FFD or $1FFD, a call of a paging routine) or reads, writes
//! or calls memory at $C000-$FFFF that is not the caller's: the Kit's
//! glyph planes, its mirror, the back screen (whose address the drawing
//! routines take from a variable, `scr_hi`). [`high_use`] follows the
//! routine's code and says why it might, or `None` when it provably does
//! neither; `;@ pages none` in a contract says so by hand
//! (`Contract::pages_none`).
//!
//! The walk tracks where each register byte came from: an input (the
//! caller's: a pointer it passes is the caller's business, and banked
//! code passes its own bank's data), a constant, or memory (a variable,
//! a table: anything). Memory reached through a pointer with a byte from
//! memory, a constant address at $C000-$FFFF, an OUT to a port with A1 = 0
//! and A15 = 0 (or one it cannot fix), calls of the ROM, computed jumps
//! and run-time call targets all count as "may".

use std::collections::HashSet;

fn hex(s: &str) -> Option<u16> {
    u16::from_str_radix(s.strip_prefix('$')?, 16).ok()
}

/// Where a register byte's value came from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Tag {
    /// The routine's input, or computed from inputs and constants.
    Arg,
    /// This constant.
    K(u8),
    /// Read from memory (or from a port, or unknown after a call).
    Mem,
}

fn join(a: Tag, b: Tag) -> Tag {
    if a == Tag::Mem || b == Tag::Mem { Tag::Mem } else { Tag::Arg }
}

/// A B C D E H L IXH IXL IYH IYL, then the alternate A' B' C' D' E' H' L'.
const N: usize = 18;

fn reg(name: &str) -> Option<usize> {
    ["A", "B", "C", "D", "E", "H", "L", "IXH", "IXL", "IYH", "IYL"].iter().position(|r| *r == name)
}

fn pair(name: &str) -> Option<[usize; 2]> {
    Some(match name {
        "BC" => [1, 2],
        "DE" => [3, 4],
        "HL" => [5, 6],
        "IX" => [7, 8],
        "IY" => [9, 10],
        _ => return None,
    })
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct State {
    r: [Tag; N],
    /// What PUSH put on the stack (two tags a push), as far as known.
    stack: Vec<[Tag; 2]>,
    /// Calls deep (0: the routine itself).
    depth: u8,
}

/// A paging port: A15 = 0 and A1 = 0 ($7FFD, $1FFD and their mirrors on
/// the 128K, +2A and +3). $FE (the ULA) and $FFFD/$BFFD (the AY) are not.
fn paging_port(p: u16) -> bool {
    p & 0x8000 == 0 && p & 0x0002 == 0
}

/// Why the routine at `entry` may page $C000-$FFFF or use memory there
/// that is not its caller's, or `None` when its code (followed through
/// jumps and calls) does neither. `known(addr)`: the verdict on a routine
/// at that address when it is already known (`Some(true)`: it does
/// neither, not followed; `Some(false)`: it may), else `None` (followed).
/// `patched(pc)`: the CALL or JP at `pc` has a target the code writes
/// (`;@ patch`): it may. `ptr_out`: the register pairs of the routine's
/// pointer outputs (its contract's `HL=p:ptr`): a pointer it returns
/// that comes from memory (`cell_pix`'s screen address from `scr_hi`)
/// may be at $C000-$FFFF, where the banked caller would use it.
pub fn high_use(
    entry: u16,
    mem: &dyn Fn(u16) -> u8,
    known: &dyn Fn(u16) -> Option<bool>,
    patched: &dyn Fn(u16) -> bool,
    ptr_out: &[&str],
) -> Option<String> {
    let mut seen: HashSet<(u16, State)> = HashSet::new();
    let start = State { r: [Tag::Arg; N], stack: Vec::new(), depth: 0 };
    let mut work: Vec<(u16, State)> = vec![(entry, start)];
    let mut steps = 0usize;
    while let Some((pc, mut st)) = work.pop() {
        if !seen.insert((pc, st.clone())) {
            continue;
        }
        steps += 1;
        if steps > 100_000 {
            return Some("too much code to follow".into());
        }
        if pc >= 0xC000 {
            return Some(format!("its code runs at ${pc:04X}"));
        }
        let (text, len) = z80::disassemble(mem, pc);
        let next = pc.wrapping_add(len);
        let (mn, ops) = match text.split_once(' ') {
            Some((m, o)) => (m, o.split(',').map(str::trim).collect::<Vec<_>>()),
            None => (text.as_str(), Vec::new()),
        };
        let why = |s: &str| Some(format!("{pc:04X}: {text}{s}"));
        // Every memory operand: a fixed address, or a pointer register.
        for o in &ops {
            let Some(inner) = o.strip_prefix('(').and_then(|o| o.strip_suffix(')')) else { continue };
            if matches!(mn, "OUT" | "IN" | "JP") || inner == "SP" || inner == "C" {
                continue;
            }
            if let Some(a) = hex(inner) {
                if a >= 0xC000 {
                    return why(&format!(" uses ${a:04X}"));
                }
                continue;
            }
            let base = inner.split(['+', '-']).next().unwrap_or(inner);
            let Some([h, l]) = pair(base) else { continue };
            match (st.r[h], st.r[l]) {
                (Tag::Mem, _) | (_, Tag::Mem) => return why(&format!(" (through a pointer read from memory, which may be at $C000-$FFFF)")),
                (Tag::K(hi), _) if hi >= 0xC0 => return why(" uses $C000-$FFFF"),
                _ => {}
            }
        }
        let cond = |o: &str| matches!(o, "NZ" | "Z" | "NC" | "C" | "PO" | "PE" | "P" | "M");
        let src = |st: &State, o: &str| -> Tag {
            if let Some(i) = reg(o) {
                st.r[i]
            } else if o.starts_with('(') {
                Tag::Mem
            } else if let Some(v) = hex(o) {
                Tag::K(v as u8)
            } else {
                Tag::Mem
            }
        };
        let d = ops.first().copied().unwrap_or("");
        match mn {
            "OUT" => {
                if d == "(C)" {
                    match (st.r[1], st.r[2]) {
                        (Tag::K(b), Tag::K(c)) => {
                            let p = (b as u16) << 8 | c as u16;
                            if paging_port(p) {
                                return why(&format!(" to ${p:04X}, a paging port"));
                            }
                        }
                        _ => return why(" to a port it does not fix (it may page)"),
                    }
                } else if let Some(n) = d.strip_prefix("($").and_then(|o| o.strip_suffix(')')).and_then(|n| u8::from_str_radix(n, 16).ok()) {
                    // OUT (n),A: A is the port's high byte.
                    let hi_ok = matches!(st.r[0], Tag::K(a) if a & 0x80 != 0);
                    if n & 2 == 0 && !hi_ok {
                        return why(" (it may page)");
                    }
                } else {
                    return why("");
                }
            }
            "OUTI" | "OUTD" | "OTIR" | "OTDR" => return why(" (it may page)"),
            "RST" => return why(" calls the ROM"),
            "RET" | "RETI" | "RETN" => {
                if st.depth == 0 {
                    for p in ptr_out {
                        if let Some([h, l]) = pair(p)
                            && (st.r[h] == Tag::Mem || st.r[l] == Tag::Mem || matches!(st.r[h], Tag::K(x) if x >= 0xC0))
                        {
                            return why(&format!(" returns a pointer in {p} read from memory (it may be at $C000-$FFFF)"));
                        }
                    }
                }
                if ops.first().is_some_and(|o| cond(o)) {
                    work.push((next, st));
                }
                continue;
            }
            "JP" | "JR" | "CALL" | "DJNZ" => {
                let (c, dest) = if ops.len() == 2 { (cond(ops[0]), ops[1]) } else { (mn == "DJNZ", ops[0]) };
                let Some(t) = hex(dest) else { return why(" (a computed jump)") };
                if patched(pc) {
                    return why(" (its target is written at run time)");
                }
                if t >= 0xC000 {
                    return why(" (code at $C000-$FFFF)");
                }
                if t < 0x4000 {
                    return why(" calls the ROM");
                }
                if mn == "DJNZ" {
                    st.r[1] = join(st.r[1], Tag::Arg);
                }
                if mn == "CALL" {
                    match known(t) {
                        Some(true) => {}
                        Some(false) => return why(", which may"),
                        None if st.depth >= 24 => return why(" (calls too deep to follow)"),
                        None => work.push((t, State { r: st.r, stack: Vec::new(), depth: st.depth + 1 })),
                    }
                    // After it: what the callee left is unknown.
                    let after = State { r: [Tag::Mem; N], stack: st.stack.clone(), depth: st.depth };
                    work.push((next, after));
                    continue;
                }
                work.push((t, st.clone()));
                if c || mn == "DJNZ" {
                    work.push((next, st));
                }
                continue;
            }
            "LD" => {
                let s = ops.get(1).copied().unwrap_or("");
                if let Some(i) = reg(d) {
                    st.r[i] = if s == "I" || s == "R" { Tag::Mem } else { src(&st, s) };
                } else if let Some([h, l]) = pair(d) {
                    if let Some(v) = hex(s) {
                        st.r[h] = Tag::K((v >> 8) as u8);
                        st.r[l] = Tag::K(v as u8);
                        if (0xC000..0xFF00).contains(&v) && d != "SP" {
                            return why(" (an address at $C000-$FFFF)");
                        }
                    } else if let Some([sh, sl]) = pair(s) {
                        st.r[h] = st.r[sh];
                        st.r[l] = st.r[sl];
                    } else {
                        st.r[h] = Tag::Mem;
                        st.r[l] = Tag::Mem;
                    }
                } else if d == "SP" && hex(s).is_some_and(|v| v >= 0xC000) {
                    return why(" (the stack at $C000-$FFFF)");
                }
            }
            "PUSH" => {
                if let Some([h, l]) = pair(d) {
                    st.stack.push([st.r[h], st.r[l]]);
                } else {
                    st.stack.push([st.r[0], Tag::Arg]);
                }
            }
            "POP" => {
                let v = st.stack.pop().unwrap_or([Tag::Mem, Tag::Mem]);
                if let Some([h, l]) = pair(d) {
                    st.r[h] = v[0];
                    st.r[l] = v[1];
                } else {
                    st.r[0] = v[0];
                }
            }
            "EX" => match (d, ops.get(1).copied().unwrap_or("")) {
                ("DE", "HL") => {
                    st.r.swap(3, 5);
                    st.r.swap(4, 6);
                }
                ("AF", _) => st.r.swap(0, 11),
                ("(SP)", x) => {
                    if let Some([h, l]) = pair(x) {
                        let top = st.stack.pop().unwrap_or([Tag::Mem, Tag::Mem]);
                        st.stack.push([st.r[h], st.r[l]]);
                        st.r[h] = top[0];
                        st.r[l] = top[1];
                    }
                }
                _ => {}
            },
            "EXX" => {
                for k in 0..6 {
                    st.r.swap(1 + k, 12 + k);
                }
            }
            "ADD" | "ADC" | "SUB" | "SBC" | "AND" | "OR" | "XOR" => {
                // Two operands (ADD A,x / ADD HL,rr) or one (SUB x: A).
                let (dst, s) = if ops.len() == 2 { (d, ops[1]) } else { ("A", d) };
                if let Some(i) = reg(dst) {
                    st.r[i] = join(st.r[i], src(&st, s));
                } else if let (Some([h, l]), Some([sh, sl])) = (pair(dst), pair(s)) {
                    let t = join(join(st.r[h], st.r[l]), join(st.r[sh], st.r[sl]));
                    st.r[h] = t;
                    st.r[l] = t;
                }
            }
            "INC" | "DEC" | "RLC" | "RRC" | "RL" | "RR" | "SLA" | "SRA" | "SLL" | "SRL" | "SET" | "RES" => {
                let o = ops.last().copied().unwrap_or("");
                if let Some(i) = reg(o) {
                    st.r[i] = join(st.r[i], Tag::Arg);
                } else if let Some([h, l]) = pair(o) {
                    st.r[h] = join(st.r[h], Tag::Arg);
                    st.r[l] = join(st.r[l], Tag::Arg);
                }
                // `RLC (IX+d),B`: the register gets the memory byte.
                if ops.len() == 2
                    && let Some(i) = reg(ops[1])
                    && ops[0].starts_with('(')
                {
                    st.r[i] = Tag::Mem;
                }
            }
            "NEG" | "CPL" | "DAA" | "RLA" | "RRA" | "RLCA" | "RRCA" => st.r[0] = join(st.r[0], Tag::Arg),
            "RLD" | "RRD" => st.r[0] = Tag::Mem,
            "IN" => {
                if let Some(i) = reg(d) {
                    st.r[i] = Tag::Mem;
                }
            }
            "LDI" | "LDD" | "LDIR" | "LDDR" | "CPI" | "CPD" | "CPIR" | "CPDR" | "INI" | "IND" | "INIR" | "INDR" => {
                // Through HL (and DE): their bytes must not come from memory.
                let bad = |st: &State, h: usize, l: usize| st.r[h] == Tag::Mem || st.r[l] == Tag::Mem || matches!(st.r[h], Tag::K(x) if x >= 0xC0);
                if bad(&st, 5, 6) || (mn.starts_with("LD") && bad(&st, 3, 4)) {
                    return why(" (through a pointer read from memory, which may be at $C000-$FFFF)");
                }
                for i in [1, 2, 3, 4, 5, 6] {
                    st.r[i] = join(st.r[i], Tag::Arg);
                }
                if mn.starts_with("CP") || mn.starts_with("IN") {
                    st.r[0] = join(st.r[0], Tag::Arg);
                }
            }
            _ => {}
        }
        work.push((next, st));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hand-assembled bytes at $8000 (the crate has no assembler).
    fn verdict_out(bytes: &str, outs: &[&str]) -> Option<String> {
        let a: Vec<u8> = bytes.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect();
        high_use(0x8000, &|x| a.get((x as usize).wrapping_sub(0x8000)).copied().unwrap_or(0), &|_| None, &|_| false, outs)
    }

    fn verdict(bytes: &str) -> Option<String> {
        verdict_out(bytes, &[])
    }

    #[test]
    fn walks_and_judges() {
        // ld a,(hl) / inc hl / add a,(hl) / ret: through the caller's pointer
        assert_eq!(verdict("7E 23 86 C9"), None);
        // ld hl,($9000) / inc hl / ld ($9000),hl / ret: a variable, no pointer use
        assert_eq!(verdict("2A 00 90 23 22 00 90 C9"), None);
        // ld bc,$7FFD / out (c),a / ret
        assert!(verdict("01 FD 7F ED 79 C9").unwrap().contains("paging port"));
        // ld bc,$FFFD / out (c),a / ld b,$BF / out (c),a / ret: the AY
        assert_eq!(verdict("01 FD FF ED 79 06 BF ED 79 C9"), None);
        // out ($FE),a / ret: the ULA
        assert_eq!(verdict("D3 FE C9"), None);
        // ld a,($F800) / ret
        assert!(verdict("3A 00 F8 C9").unwrap().contains("$F800"));
        // ld hl,$F800 / ret
        assert!(verdict("21 00 F8 C9").is_some());
        // ld hl,-2 / ret: a small negative constant
        assert_eq!(verdict("21 FE FF C9"), None);
        // ld a,($9000) / ld h,a / ld (hl),b / ret: the screen's high byte from a variable
        assert!(verdict("3A 00 90 67 70 C9").unwrap().contains("read from memory"));
        // ld hl,($9000) / ld a,(hl) / ret: a pointer from a variable
        assert!(verdict("2A 00 90 7E C9").is_some());
        // push hl / ld hl,($9000) / pop hl / ld a,(hl) / ret: the input again
        assert_eq!(verdict("E5 2A 00 90 E1 7E C9"), None);
        // jp (hl)
        assert!(verdict("E9").unwrap().contains("computed"));
        // call $0038 / ret: the ROM
        assert!(verdict("CD 38 00 C9").unwrap().contains("ROM"));
        // jr z,+1 / ret / out (c),a with a port it does not fix
        assert!(verdict("28 01 C9 ED 79 C9").unwrap().contains("does not fix"));
        // call $8004 / ret / (at $8004) ld a,1 / ret
        assert_eq!(verdict("CD 04 80 C9 3E 01 C9"), None);
        // call $8004 / ret / (at $8004) out ($FD),a: may page
        assert!(verdict("CD 04 80 C9 D3 FD C9").is_some());
        // ld (ix+5),a / ret: the caller's IX
        assert_eq!(verdict("DD 77 05 C9"), None);
        // ld a,($9000) / ld h,a / ld l,b / ret: a pointer output from a variable
        assert!(verdict_out("3A 00 90 67 68 C9", &["HL"]).unwrap().contains("returns a pointer in HL"));
        assert_eq!(verdict("3A 00 90 67 68 C9"), None);
        // ld h,b / ld l,c / ret: from the inputs
        assert_eq!(verdict_out("60 69 C9", &["HL"]), None);
    }
}
