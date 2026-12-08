//! The static contract checker: from a routine's entry, follow every path
//! through the assembled code (disassembled with the `z80` crate), track
//! which original register value each register byte holds (so PUSH/POP
//! pairs, `EX AF,AF'` twice, `EXX` twice and `LD r,r'` copies put values
//! back), follow calls and tail jumps through the callees' contracts (or
//! into the callee's code when it has none), and report registers changed
//! but not declared, the stack depth and the interrupt state the routine
//! leaves.
//!
//! What it follows besides plain code (M4):
//!
//! * `EX (SP),HL` (or IX, IY) on the routine's own return address: the
//!   address is tracked like a register value, so an exchange that is
//!   undone before the RET (a delay) is fine.
//! * SP used as a data pointer: `LD (nn),SP` ... `LD SP,HL` ... and back
//!   with `LD SP,(nn)` or a patched `LD SP,nn` whose operand is `nn`. In
//!   between, PUSH and POP move data, and interrupts must be off.
//! * Patched (self-modifying) call sites, given as [`CheckOptions::patches`]
//!   (the `;@ patch` lines): every target is followed. A site whose
//!   target is any routine of a callback's shape ([`CheckOptions::shapes`],
//!   `;@ patch SITE -> CALLBACK`) goes through the callback's contract,
//!   with an open stack (`N+`) unless the callback declares one.
//! * A JP or JR to a routine with a contract is a tail call through it
//!   (hooks: a JP in the variables that a game points at its own code).
//! * `di` / `ei`: DI, EI and callees' `di`/`ei` are tracked per path. A
//!   path that returns with interrupts off needs `di`; one that turns them
//!   on without a DI before it needs `ei`; a DI ... EI pair needs nothing.
//!
//! Computed jumps, other writes to SP and stack underflow make the result
//! "not checkable" instead of a guess.

use std::collections::HashSet;

use crate::{Contract, Ints as Declared, RegSet};

/// Where the checker looks things up.
pub struct CheckOptions<'a> {
    /// The contract of a routine at an address (callees, hooks, tail jumps).
    pub callee: &'a dyn Fn(u16) -> Option<Contract>,
    /// Patched call sites: the address of a CALL or JP whose target is
    /// written at run time, and the targets it may have.
    pub patches: &'a [(u16, Vec<u16>)],
    /// Patched call sites whose target is any routine of a callback's
    /// shape: the site and the callback's contract.
    pub shapes: &'a [(u16, Contract)],
}

/// What the checker found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckResult {
    /// Registers some path changes (holds something other than its value
    /// at entry when the routine returns).
    pub changed: RegSet,
    /// Changed but neither an output nor clobbered.
    pub undeclared: RegSet,
    /// Most bytes pushed below the return address on any path.
    pub max_stack: u16,
    /// A callee's stack use is open (`stack N+` or `?`: a hook).
    pub stack_more: bool,
    /// Some path returns with interrupts off (a DI without its EI).
    pub leaves_di: bool,
    /// Some path turns interrupts on without a DI before it.
    pub leaves_ei: bool,
    /// Some path returns with interrupts on after a DI or EI of its own.
    pub enables: bool,
    /// Some path returns.
    pub returns: bool,
    /// Why the routine could not be checked (computed jump, ...).
    pub not_checkable: Option<String>,
    /// Other findings (stack declared too small, interrupts, ...).
    pub problems: Vec<String>,
}

impl CheckResult {
    /// No undeclared changes, checkable, no problems.
    pub fn ok(&self) -> bool {
        self.undeclared.is_empty() && self.not_checkable.is_none() && self.problems.is_empty()
    }
}

const NREG: usize = 20;
const MODIFIED: u8 = 255;
/// The two bytes of the routine's own return address, when a register
/// holds them (after `EX (SP),HL`).
const RET_H: u8 = 253;
const RET_L: u8 = 254;

/// Interrupt state on a path, relative to the entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Ints {
    /// As at entry (no DI or EI so far).
    #[default]
    Entry,
    Off,
    /// On after a DI on this path (a DI ... EI pair).
    On,
    /// On, turned on without a DI before it.
    Enabled,
}

impl Ints {
    fn di(self) -> Ints {
        Ints::Off
    }

    fn ei(self) -> Ints {
        match self {
            Ints::Off | Ints::On => Ints::On,
            Ints::Entry | Ints::Enabled => Ints::Enabled,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Entry {
    /// The two register-byte states of a pushed pair.
    Pair([u8; 2]),
    /// A return address pushed by a call the checker followed.
    Ret(u16),
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct State {
    regs: [u8; NREG],
    stack: Vec<Entry>,
    /// The bytes in the routine's return address slot.
    ret: [u8; 2],
    ints: Ints,
    /// `LD (nn),SP` was done: nn.
    sp_saved: Option<u16>,
    /// SP points at data (between the save and the restore).
    sp_data: bool,
}

fn byte(name: &str) -> Option<usize> {
    const N: [&str; NREG] =
        ["A", "F", "B", "C", "D", "E", "H", "L", "IXH", "IXL", "IYH", "IYL", "A'", "F'", "B'", "C'", "D'", "E'", "H'", "L'"];
    N.iter().position(|n| *n == name)
}

/// Bytes of a register operand (8- or 16-bit), high byte first.
fn reg_operand(s: &str) -> Option<Vec<usize>> {
    Some(match s {
        "AF" => vec![0, 1],
        "BC" => vec![2, 3],
        "DE" => vec![4, 5],
        "HL" => vec![6, 7],
        "IX" => vec![8, 9],
        "IY" => vec![10, 11],
        "F" => vec![1],
        _ => vec![byte(s).filter(|&b| b < 12)?],
    })
}

fn target(s: &str) -> Option<u16> {
    u16::from_str_radix(s.strip_prefix('$')?, 16).ok()
}

/// `($XXXX)`.
fn mem_operand(s: &str) -> Option<u16> {
    target(s.strip_prefix('(')?.strip_suffix(')')?)
}

/// Check `c` against the code at `entry`. `callee` gives the contract of a
/// routine at an address, if it has one.
pub fn check(c: &Contract, entry: u16, mem: &dyn Fn(u16) -> u8, callee: &dyn Fn(u16) -> Option<Contract>) -> CheckResult {
    check_with(c, entry, mem, &CheckOptions { callee, patches: &[], shapes: &[] })
}

/// Apply a callee contract's effects to a state; the bytes it pushes.
fn through(st: &mut State, cc: &Contract, r: &mut CheckResult) -> u16 {
    let ch = cc.changed();
    for (i, x) in st.regs.iter_mut().enumerate() {
        if ch.0 >> i & 1 != 0 {
            *x = MODIFIED;
        }
    }
    match cc.ints {
        Some(Declared::Di) => st.ints = st.ints.di(),
        Some(Declared::Ei) => st.ints = st.ints.ei(),
        None => {}
    }
    if cc.stack_more {
        r.stack_more = true;
    }
    cc.stack.unwrap_or(0)
}

/// Check with patched call sites (see [`CheckOptions`]).
pub fn check_with(c: &Contract, entry: u16, mem: &dyn Fn(u16) -> u8, o: &CheckOptions) -> CheckResult {
    let mut r = CheckResult::default();
    let mut ident = [0u8; NREG];
    for (i, x) in ident.iter_mut().enumerate() {
        *x = i as u8;
    }
    let start = State { regs: ident, stack: Vec::new(), ret: [RET_H, RET_L], ints: Ints::Entry, sp_saved: None, sp_data: false };
    let mut seen: HashSet<(u16, State)> = HashSet::new();
    let mut work: Vec<(u16, State)> = vec![(entry, start)];
    let mut changed = 0u32;
    let mut steps = 0usize;
    let mut halt_off = false;
    let mut data_sp_ints = false;
    let stop = |r: &mut CheckResult, why: String| {
        if r.not_checkable.is_none() {
            r.not_checkable = Some(why);
        }
    };
    let callee = o.callee;
    let patched = |pc: u16| o.patches.iter().find(|(a, _)| *a == pc).map(|(_, t)| t.clone());
    let shaped = |pc: u16| {
        o.shapes.iter().find(|(a, _)| *a == pc).map(|(_, c)| {
            let mut c = c.clone();
            c.stack_more |= c.stack.is_none();
            c
        })
    };
    while let Some((pc, mut st)) = work.pop() {
        if r.not_checkable.is_some() {
            break;
        }
        if !seen.insert((pc, st.clone())) {
            continue;
        }
        steps += 1;
        if steps > 200_000 {
            stop(&mut r, "too many paths to follow".into());
            break;
        }
        let (text, len) = z80::disassemble(mem, pc);
        let next = pc.wrapping_add(len);
        let (mn, ops) = match text.split_once(' ') {
            Some((m, o)) => (m, o.split(',').map(str::trim).collect::<Vec<_>>()),
            None => (text.as_str(), Vec::new()),
        };
        let depth = |st: &State| st.stack.len() as u16 * 2;
        let w = |st: &mut State, bytes: &[usize]| {
            for &b in bytes {
                st.regs[b] = MODIFIED;
            }
        };
        let f = [1usize];
        // Conditional forms have a condition first operand.
        let is_cond = |o: &str| matches!(o, "NZ" | "Z" | "NC" | "C" | "PO" | "PE" | "P" | "M");
        // The routine returns from state `st` (RET with no pushed data, or
        // a tail call): record what it changed.
        let mut finish = |st: &State, r: &mut CheckResult, what: &str| -> Option<String> {
            if st.ret != [RET_H, RET_L] {
                return Some(format!("{pc:04X}: {what} to a changed return address"));
            }
            for (i, &x) in st.regs.iter().enumerate() {
                if x as usize != i {
                    changed |= 1 << i;
                }
            }
            match st.ints {
                Ints::Off => r.leaves_di = true,
                Ints::Enabled => {
                    r.leaves_ei = true;
                    r.enables = true;
                }
                Ints::On => r.enables = true,
                Ints::Entry => {}
            }
            r.returns = true;
            None
        };
        match mn {
            "NOP" | "NOP*" | "OUT" | "IM" => {}
            "HALT" => {
                if st.ints == Ints::Off {
                    halt_off = true;
                }
            }
            "DI" => st.ints = st.ints.di(),
            "EI" => {
                st.ints = st.ints.ei();
                if st.sp_data {
                    data_sp_ints = true;
                }
            }
            "LD" => {
                let (d, s) = (ops[0], ops.get(1).copied().unwrap_or(""));
                if d == "SP" {
                    if st.sp_data {
                        // Back to the stack: LD SP,(nn) or a patched LD SP,nn.
                        let back = match mem_operand(s) {
                            Some(a) => Some(a),
                            None => target(s).map(|_| pc.wrapping_add(len - 2)),
                        };
                        if back.is_some() && back == st.sp_saved {
                            st.sp_data = false;
                            st.sp_saved = None;
                        } else {
                            stop(&mut r, format!("{pc:04X}: {text} does not restore the SP saved at {:04X?}", st.sp_saved));
                            continue;
                        }
                    } else if st.sp_saved.is_some() && reg_operand(s).is_some_and(|b| b.len() == 2) {
                        st.sp_data = true;
                        if st.ints != Ints::Off {
                            data_sp_ints = true;
                        }
                    } else {
                        stop(&mut r, format!("{pc:04X}: {text} changes SP"));
                        continue;
                    }
                } else if s == "SP" {
                    match mem_operand(d) {
                        Some(a) if !st.sp_data => st.sp_saved = Some(a),
                        _ => {}
                    }
                } else if let Some(b) = reg_operand(d) {
                    match reg_operand(s) {
                        // LD r,r': a copy.
                        Some(sb) if b.len() == 1 && sb.len() == 1 => st.regs[b[0]] = st.regs[sb[0]],
                        _ => w(&mut st, &b),
                    }
                    if d == "A" && (s == "I" || s == "R") {
                        w(&mut st, &f);
                    }
                }
            }
            "ADD" | "ADC" | "SBC" | "SUB" | "AND" | "XOR" | "OR" => {
                let d = if ops.len() == 2 { ops[0] } else { "A" };
                if d == "SP" {
                    stop(&mut r, format!("{pc:04X}: {text} changes SP"));
                    continue;
                }
                w(&mut st, &reg_operand(d).unwrap_or_default());
                w(&mut st, &f);
            }
            "CP" | "BIT" | "SCF" | "CCF" => w(&mut st, &f),
            "INC" | "DEC" => {
                let d = ops[0];
                if d == "SP" {
                    if !st.sp_data {
                        stop(&mut r, format!("{pc:04X}: {text} changes SP"));
                        continue;
                    }
                } else {
                    match reg_operand(d) {
                        Some(b) if b.len() == 2 => w(&mut st, &b),
                        Some(b) => {
                            w(&mut st, &b);
                            w(&mut st, &f);
                        }
                        None => w(&mut st, &f),
                    }
                }
            }
            "RLCA" | "RRCA" | "RLA" | "RRA" | "DAA" | "CPL" | "NEG" | "RLD" | "RRD" => w(&mut st, &[0, 1]),
            "RLC" | "RRC" | "RL" | "RR" | "SLA" | "SRA" | "SLL" | "SRL" => {
                w(&mut st, &f);
                // `RLC B`, or the DD CB copy form `RLC (IX+$05),B`.
                if let Some(b) = ops.last().and_then(|o| reg_operand(o)) {
                    w(&mut st, &b);
                }
            }
            "RES" | "SET" => {
                if let Some(b) = ops.get(1..).and_then(|o| o.last()).and_then(|o| reg_operand(o)) {
                    w(&mut st, &b);
                }
            }
            "IN" => {
                if let Some(b) = reg_operand(ops[0]) {
                    w(&mut st, &b);
                }
                if ops.get(1) == Some(&"(C)") {
                    w(&mut st, &f);
                }
            }
            "LDI" | "LDD" | "LDIR" | "LDDR" => w(&mut st, &[1, 2, 3, 4, 5, 6, 7]),
            "CPI" | "CPD" | "CPIR" | "CPDR" => w(&mut st, &[1, 2, 3, 6, 7]),
            "INI" | "IND" | "INIR" | "INDR" | "OUTI" | "OUTD" | "OTIR" | "OTDR" => w(&mut st, &[1, 2, 6, 7]),
            "EX" => match (ops[0], ops.get(1).copied().unwrap_or("")) {
                ("AF", "AF'") => {
                    st.regs.swap(0, 12);
                    st.regs.swap(1, 13);
                }
                ("DE", "HL") => {
                    st.regs.swap(4, 6);
                    st.regs.swap(5, 7);
                }
                ("(SP)", rr) => {
                    let b = reg_operand(rr).unwrap_or_default();
                    if st.sp_data {
                        w(&mut st, &b);
                    } else {
                        match st.stack.last_mut() {
                            Some(Entry::Pair(p)) => {
                                let cur = [st.regs[b[0]], st.regs[b[1]]];
                                st.regs[b[0]] = p[0];
                                st.regs[b[1]] = p[1];
                                *p = cur;
                            }
                            None => {
                                // The routine's own return address.
                                let cur = [st.regs[b[0]], st.regs[b[1]]];
                                st.regs[b[0]] = st.ret[0];
                                st.regs[b[1]] = st.ret[1];
                                st.ret = cur;
                            }
                            Some(Entry::Ret(_)) => {
                                stop(&mut r, format!("{pc:04X}: {text} exchanges with a followed call's return address"));
                                continue;
                            }
                        }
                    }
                }
                _ => {}
            },
            "EXX" => {
                for k in 2..8 {
                    st.regs.swap(k, k + 12);
                }
            }
            "PUSH" => {
                if !st.sp_data {
                    let b = reg_operand(ops[0]).unwrap_or_default();
                    st.stack.push(Entry::Pair([st.regs[b[0]], st.regs[b[1]]]));
                    r.max_stack = r.max_stack.max(depth(&st));
                }
            }
            "POP" => {
                let b = reg_operand(ops[0]).unwrap_or_default();
                if st.sp_data {
                    w(&mut st, &b);
                } else {
                    match st.stack.pop() {
                        Some(Entry::Pair(p)) => {
                            st.regs[b[0]] = p[0];
                            st.regs[b[1]] = p[1];
                        }
                        Some(Entry::Ret(_)) | None => {
                            stop(&mut r, format!("{pc:04X}: {text} pops a return address"));
                            continue;
                        }
                    }
                }
            }
            "DJNZ" => {
                w(&mut st, &[2]);
                if let Some(t) = target(ops[0]) {
                    work.push((t, st.clone()));
                }
            }
            "JR" | "JP" => {
                let (cond, dest) = if ops.len() == 2 { (is_cond(ops[0]), ops[1]) } else { (false, ops[0]) };
                let dests = match (patched(pc), target(dest)) {
                    (Some(ts), _) => ts,
                    (None, Some(t)) => vec![t],
                    (None, None) => {
                        stop(&mut r, format!("{pc:04X}: {text} is a computed jump"));
                        continue;
                    }
                };
                for t in dests {
                    match callee(t) {
                        // A tail call through the target's contract.
                        Some(cc) if t != entry => {
                            if st.sp_data {
                                stop(&mut r, format!("{pc:04X}: {text}: a tail call while SP points at data"));
                                break;
                            }
                            let mut s2 = st.clone();
                            let extra = through(&mut s2, &cc, &mut r);
                            r.max_stack = r.max_stack.max(depth(&s2) + extra);
                            if cc.noreturn {
                                continue;
                            }
                            match s2.stack.last().cloned() {
                                None => {
                                    if let Some(e) = finish(&s2, &mut r, "a tail call returns") {
                                        stop(&mut r, e);
                                    }
                                }
                                Some(Entry::Ret(a)) => {
                                    s2.stack.pop();
                                    work.push((a, s2));
                                }
                                Some(Entry::Pair(_)) => {
                                    stop(&mut r, format!("{pc:04X}: {text}: a tail call with data on the stack"));
                                }
                            }
                        }
                        _ => work.push((t, st.clone())),
                    }
                }
                if !cond {
                    continue;
                }
            }
            "CALL" | "RST" if shaped(pc).is_some() => {
                // Any routine of a callback's shape.
                let cc = shaped(pc).unwrap();
                if st.sp_data {
                    stop(&mut r, format!("{pc:04X}: {text} while SP points at data"));
                    continue;
                }
                if ops.len() == 2 && is_cond(ops[0]) {
                    work.push((next, st.clone()));
                }
                let mut s2 = st.clone();
                let extra = through(&mut s2, &cc, &mut r) + 2;
                r.max_stack = r.max_stack.max(depth(&s2) + extra);
                if !cc.noreturn {
                    work.push((next, s2));
                }
                continue;
            }
            "CALL" | "RST" => {
                let (cond, dest) = if ops.len() == 2 { (is_cond(ops[0]), ops[1]) } else { (false, ops[0]) };
                let dests = match (patched(pc), target(dest)) {
                    (Some(ts), _) => ts,
                    (None, Some(t)) => vec![t],
                    (None, None) => {
                        stop(&mut r, format!("{pc:04X}: bad call target"));
                        continue;
                    }
                };
                if st.sp_data {
                    stop(&mut r, format!("{pc:04X}: {text} while SP points at data"));
                    continue;
                }
                if cond {
                    work.push((next, st.clone()));
                }
                for t in dests {
                    if let Some(cc) = callee(t) {
                        // Through the callee's contract.
                        let mut s2 = st.clone();
                        let extra = through(&mut s2, &cc, &mut r) + 2;
                        r.max_stack = r.max_stack.max(depth(&s2) + extra);
                        if !cc.noreturn {
                            work.push((next, s2));
                        }
                    } else if t < 0x4000 {
                        stop(&mut r, format!("{pc:04X}: {text} calls ROM code without a contract"));
                        break;
                    } else {
                        // Follow the callee's code.
                        let mut s2 = st.clone();
                        s2.stack.push(Entry::Ret(next));
                        r.max_stack = r.max_stack.max(depth(&s2));
                        work.push((t, s2));
                    }
                }
                continue;
            }
            "RET" | "RETI" | "RETN" => {
                if st.sp_data {
                    stop(&mut r, format!("{pc:04X}: {text} while SP points at data"));
                    continue;
                }
                let cond = ops.first().is_some_and(|o| is_cond(o));
                if cond {
                    work.push((next, st.clone()));
                }
                match st.stack.last() {
                    None => {
                        if let Some(e) = finish(&st, &mut r, "returns") {
                            stop(&mut r, e);
                        }
                        continue;
                    }
                    Some(Entry::Ret(a)) => {
                        let a = *a;
                        st.stack.pop();
                        work.push((a, st));
                        continue;
                    }
                    Some(Entry::Pair(_)) => {
                        stop(&mut r, format!("{pc:04X}: RET with data on the stack (a computed return)"));
                        continue;
                    }
                }
            }
            _ => {
                stop(&mut r, format!("{pc:04X}: {text}: not understood by the checker"));
                continue;
            }
        }
        work.push((next, st));
    }
    r.changed = RegSet(changed);
    r.undeclared = r.changed - c.changed();
    if r.not_checkable.is_none() {
        if let Some(s) = c.stack
            && r.max_stack > s
        {
            r.problems.push(format!("uses {} bytes of stack, the contract says {s}", r.max_stack));
        }
        if halt_off {
            r.problems.push("HALT with interrupts off on a path (it waits forever)".into());
        }
        if data_sp_ints && c.sp_guard.is_none() {
            r.problems.push("SP points at data while interrupts may be on (an interrupt would push onto the data; declare `sp guarded N` if the routine keeps N bytes below SP that it still overwrites)".into());
        }
        let di = c.ints == Some(Declared::Di);
        let ei = c.ints == Some(Declared::Ei);
        if r.leaves_di && !di {
            r.problems.push("a path returns with interrupts off (DI without EI): declare di".into());
        }
        if r.leaves_ei && !ei && !di {
            r.problems.push("a path turns interrupts on without a DI before it (EI, or a callee's ei): declare ei".into());
        }
        if di && !r.leaves_di {
            r.problems.push("declares di, but no path returns with interrupts off".into());
        }
        if ei && !r.enables {
            r.problems.push("declares ei, but no path turns interrupts on".into());
        }
        if c.noreturn && r.returns {
            r.problems.push("declares noreturn, but a path returns".into());
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_one;

    fn run(code: &[u8], contract: &str) -> CheckResult {
        let mut mem = vec![0u8; 65536];
        mem[0x8000..0x8000 + code.len()].copy_from_slice(code);
        let c = parse_one(contract).unwrap();
        check(&c, 0x8000, &|a| mem[a as usize], &|_| None)
    }

    #[test]
    fn push_pop_and_swaps_restore() {
        // push bc / ld b,1 / ex af,af' / ex af,af' / pop bc / ret
        let r = run(&[0xC5, 0x06, 0x01, 0x08, 0x08, 0xC1, 0xC9], "f()");
        assert!(r.ok(), "{r:?}");
        assert_eq!(r.max_stack, 2);
        // ld a,1 / or a / ret: A and F changed, only A declared.
        let r = run(&[0x3E, 0x01, 0xB7, 0xC9], "f() -> A=x:u8");
        assert_eq!(r.undeclared.to_string(), "F");
        // ex af,af' once: AF and AF' change.
        let r = run(&[0x08, 0xC9], "f() clobbers AF");
        assert_eq!(r.undeclared.to_string(), "AF'");
    }

    #[test]
    fn copies_put_values_back() {
        // ld a,e / ex af,af' / ld e,1 / ex af,af' / ld e,a / ret: E kept.
        let r = run(&[0x7B, 0x08, 0x1E, 0x01, 0x08, 0x5F, 0xC9], "f() clobbers A");
        assert!(r.ok(), "{r:?}");
        // ld b,c / ret: B changed (it holds C's value).
        let r = run(&[0x41, 0xC9], "f()");
        assert_eq!(r.undeclared.to_string(), "B");
    }

    #[test]
    fn branches_calls_and_limits() {
        // jr z,+2 / ld d,0 / call 8010 / ret ; 8010: ld e,1 / ret
        let mut code = vec![0x28, 0x02, 0x16, 0x00, 0xCD, 0x10, 0x80, 0xC9];
        code.resize(0x10, 0);
        code.extend_from_slice(&[0x1E, 0x01, 0xC9]);
        let r = run(&code, "f() clobbers D");
        assert_eq!(r.undeclared.to_string(), "E");
        assert_eq!(r.max_stack, 2);
        // jp (hl) is not checkable.
        let r = run(&[0xE9], "f()");
        assert!(r.not_checkable.is_some());
        // A loop terminates: djnz to itself.
        let r = run(&[0x10, 0xFE, 0xC9], "f() clobbers B");
        assert!(r.ok(), "{r:?}");
    }

    #[test]
    fn return_address_exchanges() {
        // ex (sp),hl / ex (sp),hl / ret: a delay, nothing changed.
        let r = run(&[0xE3, 0xE3, 0xC9], "f()");
        assert!(r.ok(), "{r:?}");
        // ex (sp),hl / ret: returns to HL's value.
        let r = run(&[0xE3, 0xC9], "f() clobbers HL");
        assert!(r.not_checkable.is_some(), "{r:?}");
    }

    #[test]
    fn sp_as_a_data_pointer() {
        // ld (.sp+1),sp / di / ld sp,hl / pop de / pop de / .sp: ld sp,0 / ei / ret
        let code = [0xED, 0x73, 0x09, 0x80, 0xF3, 0xF9, 0xD1, 0xD1, 0x31, 0x00, 0x00, 0xFB, 0xC9];
        let r = run(&code, "f() clobbers DE ei");
        assert!(r.ok(), "{r:?}");
        // Without the DI: an interrupt would push onto the data.
        let code = [0xED, 0x73, 0x08, 0x80, 0xF9, 0xD1, 0xD1, 0x31, 0x00, 0x00, 0xC9];
        let r = run(&code, "f() clobbers DE");
        assert!(r.problems.iter().any(|p| p.contains("SP points at data")), "{r:?}");
        // The same, declared guarded (a PUSH fill that leaves the bytes
        // below SP for later): no problem.
        let r = run(&code, "f() clobbers DE sp guarded 64");
        assert!(r.ok(), "{r:?}");
        // ld sp,hl without a save.
        let r = run(&[0xF9, 0xC9], "f()");
        assert!(r.not_checkable.is_some());
    }

    #[test]
    fn interrupts() {
        // di / ei / ret: a pair, nothing to declare.
        assert!(run(&[0xF3, 0xFB, 0xC9], "f()").ok());
        // di / ret.
        let r = run(&[0xF3, 0xC9], "f()");
        assert!(r.problems.iter().any(|p| p.contains("declare di")), "{r:?}");
        assert!(run(&[0xF3, 0xC9], "f() di").ok());
        // ei / ret.
        let r = run(&[0xFB, 0xC9], "f()");
        assert!(r.problems.iter().any(|p| p.contains("declare ei")), "{r:?}");
        assert!(run(&[0xFB, 0xC9], "f() ei").ok());
        // ei declared, nothing enables.
        assert!(!run(&[0xC9], "f() ei").ok());
        // halt with interrupts off.
        assert!(run(&[0xF3, 0x76, 0xFB, 0xC9], "f()").problems.iter().any(|p| p.contains("HALT")));
    }

    #[test]
    fn tail_calls_and_patches() {
        let mut mem = vec![0u8; 65536];
        // 8000: ld a,1 / jp 9000 ; 9000 is a hook (zeros in the image).
        mem[0x8000..0x8005].copy_from_slice(&[0x3E, 0x01, 0xC3, 0x00, 0x90]);
        // 8010: call 0 (patched to 8020 or 8030) / ret
        mem[0x8010..0x8014].copy_from_slice(&[0xCD, 0x00, 0x00, 0xC9]);
        mem[0x8020..0x8023].copy_from_slice(&[0x06, 0x01, 0xC9]);
        mem[0x8030..0x8033].copy_from_slice(&[0x0E, 0x01, 0xC9]);
        let hook = parse_one("hook() clobbers HL stack ?").unwrap();
        let callee = |a: u16| (a == 0x9000).then(|| hook.clone());
        let c = parse_one("f() clobbers AF HL stack 0+").unwrap();
        let r = check_with(&c, 0x8000, &|a| mem[a as usize], &CheckOptions { callee: &callee, patches: &[], shapes: &[] });
        assert!(r.ok() && r.stack_more, "{r:?}");
        assert_eq!(r.changed.to_string(), "A HL");
        let patches = [(0x8010u16, vec![0x8020u16, 0x8030])];
        let c = parse_one("g() clobbers BC").unwrap();
        let r = check_with(&c, 0x8010, &|a| mem[a as usize], &CheckOptions { callee: &|_| None, patches: &patches, shapes: &[] });
        assert!(r.ok(), "{r:?}");
        assert_eq!(r.changed.to_string(), "BC");
        // The same site calling any routine of a callback's shape.
        let shapes = [(0x8010u16, parse_one("task(A=n:u8) clobbers AF HL").unwrap())];
        let c = parse_one("h() clobbers AF HL stack 2+").unwrap();
        let r = check_with(&c, 0x8010, &|a| mem[a as usize], &CheckOptions { callee: &|_| None, patches: &patches, shapes: &shapes });
        assert!(r.ok() && r.stack_more && r.max_stack == 2, "{r:?}");
        assert_eq!(r.changed.to_string(), "AF HL");
    }
}
