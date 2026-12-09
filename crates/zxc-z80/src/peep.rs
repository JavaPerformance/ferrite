//! Peephole clean-up of a function's code after instruction selection
//! (release builds), on straight-line runs between labels and jumps:
//!
//! * copy forwarding: after `ld x,y`, a following `ld z,x` (or another
//!   read of `x` that may name any register) reads `y` instead, while
//!   neither changes;
//! * dead loads: a register load whose register is overwritten before it
//!   is read is removed;
//! * `ex de,hl` twice in a row is nothing.
//!
//! Variables the debugger shows in a register keep that register's loads:
//! a load is only removed when no location in force between it and the
//! overwrite names the register. A removed line's debug events and flags
//! move to the next line.

use crate::minst::*;
use crate::{AsmLine, Event, Item, VarLoc};

const F: u16 = 1 << 7;
const IXM: u16 = 1 << 8;
const IYM: u16 = 1 << 9;
const SPM: u16 = 1 << 10;

fn m8(r: R8) -> u16 {
    match r {
        R8::Ixh | R8::Ixl => IXM,
        R8::Iyh | R8::Iyl => IYM,
        _ => 1 << r.idx(),
    }
}

fn m16(r: R16) -> u16 {
    match r {
        R16::BC | R16::DE | R16::HL => {
            let (h, l) = r.halves();
            m8(h) | m8(l)
        }
        R16::SP => SPM,
        R16::AF => 1 | F,
        R16::IX => IXM,
        R16::IY => IYM,
    }
}

fn op_reads(o: &Op) -> u16 {
    match o {
        Op::R(r) => m8(*r),
        Op::RR(r) | Op::Ind(r) | Op::Idx(r, _) => m16(*r),
        Op::PortC => m16(R16::BC),
        Op::AfAlt => 1 | F,
        _ => 0,
    }
}

fn reg_name_mask(n: &str) -> u16 {
    match n {
        "A" => 1,
        "B" => 1 << 1,
        "C" => 1 << 2,
        "D" => 1 << 3,
        "E" => 1 << 4,
        "H" => 1 << 5,
        "L" => 1 << 6,
        _ => 0x7F,
    }
}

/// (registers read, registers certainly written); reads are an
/// over-approximation. `None`: control flow or unknown (a barrier).
fn effects(i: &MInst) -> Option<(u16, u16)> {
    use Mn::*;
    let ops = i.ops.as_slice();
    let all: u16 = ops.iter().map(op_reads).fold(0, |a, b| a | b);
    let a = 1u16;
    Some(match i.mn {
        Ld => match ops {
            [Op::R(d), s] => (op_reads(s), m8(*d)),
            [Op::RR(d), s] => (op_reads(s), m16(*d)),
            [d, s] => (op_reads(d) | op_reads(s), 0),
            _ => return None,
        },
        Push => (all | SPM, 0),
        Pop => (SPM, all),
        Ex => (all, all),
        Add | Adc | Sub | Sbc | And | Or | Xor | Cp => match ops {
            [Op::RR(d), _] => (all | F, m16(*d) | F),
            _ => (all | a | F, if i.mn == Cp { F } else { a | F }),
        },
        Inc | Dec => match ops {
            [Op::RR(d)] => (all, m16(*d)),
            [Op::R(d)] => (all | F, m8(*d) | F),
            _ => (all | F, F),
        },
        Neg | Cpl | Rlca | Rrca | Rla | Rra => (a | F, a | F),
        Scf | Ccf => (F, F),
        Rlc | Rl | Rrc | Rr | Sla | Sra | Srl => match ops {
            [Op::R(d)] => (all | F, m8(*d) | F),
            _ => (all | F, F),
        },
        Bit => (all, F),
        Set | Res => (all, 0),
        Ldir | Lddr | Ldi => (m16(R16::BC) | m16(R16::DE) | m16(R16::HL), m16(R16::DE) | m16(R16::HL) | F),
        Halt | Di | Ei | Nop => (0, 0),
        _ => return None,
    })
}

/// Registers named by the locations in force at each line (variables shown
/// in registers there).
fn shown_regs(lines: &[AsmLine]) -> Vec<u16> {
    let mut cur: Vec<(u32, u16)> = Vec::new();
    let mut out = Vec::with_capacity(lines.len());
    for l in lines {
        for e in &l.events {
            match e {
                Event::FuncStart(_) => cur.clear(),
                Event::Var { var, loc } => {
                    cur.retain(|(v, _)| v != var);
                    if let VarLoc::Regs(rs) = loc {
                        cur.push((*var, rs.iter().map(|r| reg_name_mask(r)).fold(0, |a, b| a | b)));
                    }
                }
                _ => {}
            }
        }
        out.push(cur.iter().fold(0, |a, (_, m)| a | m));
    }
    out
}

fn inst(l: &AsmLine) -> Option<&MInst> {
    match &l.item {
        Item::Inst(i) => Some(i),
        _ => None,
    }
}

fn is_plain8(r: R8) -> bool {
    !r.is_index_half()
}

/// Remove line `k`, keeping its debug events and flags on the next line.
fn remove(lines: &mut Vec<AsmLine>, k: usize) {
    let l = lines.remove(k);
    if let Some(n) = lines.get_mut(k) {
        let mut ev = l.events;
        ev.append(&mut n.events);
        n.events = ev;
        n.flags |= l.flags;
    }
}

/// Run the clean-up to a fixed point.
pub fn run(lines: &mut Vec<AsmLine>) {
    for _ in 0..8 {
        let mut changed = forward_copies(lines);
        changed |= ex_pairs(lines);
        changed |= no_borrow(lines);
        changed |= dead_loads(lines);
        if !changed {
            break;
        }
    }
}

/// Line flag (backend-internal, cleared by `clear_tail_ok`): a call with
/// nothing of its own on the stack (no stack arguments, no saved IX/IY),
/// which `tail_calls` may turn into a jump.
pub const TAIL_OK: u8 = 0x80;

pub fn clear_tail_ok(lines: &mut [AsmLine]) {
    for l in lines {
        l.flags &= !TAIL_OK;
    }
}

/// The next instruction line after `k` (comments skipped; a label or
/// anything else stops the search).
fn next_inst(lines: &[AsmLine], k: usize) -> Option<usize> {
    for (j, l) in lines.iter().enumerate().skip(k + 1) {
        match l.item {
            Item::Comment(_) => continue,
            Item::Inst(_) => return Some(j),
            _ => return None,
        }
    }
    None
}

/// Tail calls: `call f` straight before the function's `ret` becomes
/// `jp f` (f returns to our caller; 27 T and a stack word saved). In an IX
/// frame the frame goes first (`ld sp,ix / pop ix / jp f`), only when no
/// frame memory's address is taken (`frame_escapes`: f might read it). The
/// call's line loses its call-site record (the debugger's call stack then
/// skips this function, never shows a wrong frame).
pub fn tail_calls(lines: &mut Vec<AsmLine>, frame_escapes: bool) -> usize {
    let mut n = 0;
    let mut k = 0;
    while k < lines.len() {
        let Some(MInst { mn: Mn::Call, ops }) = inst(&lines[k]) else {
            k += 1;
            continue;
        };
        if lines[k].flags & TAIL_OK == 0 {
            k += 1;
            continue;
        }
        let [target @ Op::Label(_)] = ops.as_slice() else {
            k += 1;
            continue;
        };
        let target = target.clone();
        let is = |j: Option<usize>, lines: &[AsmLine], want: &dyn Fn(&MInst) -> bool| j.and_then(|j| inst(&lines[j])).is_some_and(want);
        let ret = |i: &MInst| i.mn == Mn::Ret && i.ops.is_empty();
        let j1 = next_inst(lines, k);
        if is(j1, lines, &ret) {
            let j = j1.unwrap();
            lines[k].item = Item::Inst(MInst { mn: Mn::Jp, ops: vec![target] });
            lines[k].events.retain(|e| !matches!(e, Event::Call { .. }));
            // The `ret` cannot be reached any more (nothing jumps to it:
            // no label in between): its events and flags move up.
            let r = lines.remove(j);
            lines[k].events.extend(r.events);
            lines[k].flags |= r.flags;
            n += 1;
            k += 1;
            continue;
        }
        if !frame_escapes {
            let j2 = j1.and_then(|j| next_inst(lines, j));
            let j3 = j2.and_then(|j| next_inst(lines, j));
            let ldsp = |i: &MInst| i.mn == Mn::Ld && i.ops == [Op::RR(R16::SP), Op::RR(R16::IX)];
            let popix = |i: &MInst| i.mn == Mn::Pop && i.ops == [Op::RR(R16::IX)];
            if is(j1, lines, &ldsp) && is(j2, lines, &popix) && is(j3, lines, &ret) {
                let (j1, j2, j3) = (j1.unwrap(), j2.unwrap(), j3.unwrap());
                // call / ld sp,ix / pop ix / ret -> ld sp,ix / pop ix / jp:
                // each line keeps the frame rule of the instruction it now
                // holds.
                let call_events: Vec<Event> = lines[k].events.iter().filter(|e| !matches!(e, Event::Call { .. })).cloned().collect();
                let (c1, c2, c3) = (lines[j1].cfa, lines[j2].cfa, lines[j3].cfa);
                lines[k].item = lines[j1].item.clone();
                lines[k].cfa = c1;
                lines[k].events = call_events;
                let e1 = std::mem::take(&mut lines[j1].events);
                lines[j1].item = lines[j2].item.clone();
                lines[j1].cfa = c2;
                lines[j1].events = e1;
                let e2 = std::mem::take(&mut lines[j2].events);
                lines[j2].item = Item::Inst(MInst { mn: Mn::Jp, ops: vec![target] });
                lines[j2].cfa = c3;
                lines[j2].events = e2;
                let r = lines.remove(j3);
                lines[j2].events.extend(r.events);
                lines[j2].flags |= r.flags;
                n += 1;
            }
        }
        k += 1;
    }
    n
}

/// `sub 0 / ld a,r / sbc a,K` is `ld a,r / sub K` (M7): `sub 0` leaves no
/// borrow, so the `sbc` is a `sub` with the same result and flags. The
/// 16-bit compare with a constant whose low byte is 0 (`hl < 768`) is
/// then the high bytes' alone; the low byte's `ld a,l` goes as a dead
/// load. Proved for every A, r, K and incoming flags in
/// `tests::superopt_rules_are_exact`.
fn no_borrow(lines: &mut Vec<AsmLine>) -> bool {
    let mut changed = false;
    let mut k = 0;
    while k + 2 < lines.len() {
        let is = |l: &AsmLine, mn: Mn, f: &dyn Fn(&[Op]) -> bool| inst(l).is_some_and(|i| i.mn == mn && f(&i.ops));
        let hit = is(&lines[k], Mn::Sub, &|o| o == [Op::Imm(Imm::num(0))])
            && is(&lines[k + 1], Mn::Ld, &|o| matches!(o, [Op::R(R8::A), Op::R(r)] if *r != R8::A))
            && is(&lines[k + 2], Mn::Sbc, &|o| matches!(o, [Op::R(R8::A), Op::Imm(_) | Op::R(_)] if o[1] != Op::R(R8::A)));
        if hit {
            let Some(Item::Inst(sbc)) = Some(&lines[k + 2].item) else { unreachable!() };
            let operand = sbc.ops[1].clone();
            lines[k + 2].item = Item::Inst(MInst::new(Mn::Sub, vec![operand]));
            remove(lines, k);
            changed = true;
        }
        k += 1;
    }
    changed
}

fn ex_pairs(lines: &mut Vec<AsmLine>) -> bool {
    let mut changed = false;
    let mut k = 0;
    while k + 1 < lines.len() {
        let exdh = |l: &AsmLine| inst(l).is_some_and(|i| i.mn == Mn::Ex && i.ops == [Op::RR(R16::DE), Op::RR(R16::HL)]);
        if exdh(&lines[k]) && exdh(&lines[k + 1]) && lines[k + 1].events.is_empty() && lines[k].events.is_empty() {
            remove(lines, k);
            remove(lines, k);
            changed = true;
        } else {
            k += 1;
        }
    }
    changed
}

/// `ld x,y` then reads of `x` by register-to-register loads and 8-bit
/// arithmetic read `y` instead (until either changes).
fn forward_copies(lines: &mut [AsmLine]) -> bool {
    let mut changed = false;
    for k in 0..lines.len() {
        let Some(MInst { mn: Mn::Ld, ops }) = inst(&lines[k]) else { continue };
        let [Op::R(x), Op::R(y)] = ops.as_slice() else { continue };
        let (x, y) = (*x, *y);
        if x == y || !is_plain8(x) || !is_plain8(y) {
            continue;
        }
        let watch = m8(x) | m8(y);
        for l in lines.iter_mut().skip(k + 1) {
            let Some(i) = inst(l) else {
                if matches!(l.item, Item::Comment(_)) {
                    continue;
                }
                break;
            };
            let Some((_, w)) = effects(i) else { break };
            let mut i2 = i.clone();
            let rewritable = match (i2.mn, i2.ops.as_mut_slice()) {
                (Mn::Ld, [Op::R(d), Op::R(s)]) if *s == x && is_plain8(*d) && *d != y => {
                    *s = y;
                    true
                }
                (Mn::Ld, [Op::Ind(R16::HL), Op::R(s)]) if *s == x && !matches!(y, R8::H | R8::L) => {
                    *s = y;
                    true
                }
                (Mn::Add | Mn::Adc | Mn::Sbc, [Op::R(R8::A), Op::R(s)]) if *s == x => {
                    *s = y;
                    true
                }
                (Mn::Sub | Mn::And | Mn::Or | Mn::Xor | Mn::Cp, [Op::R(s)]) if *s == x => {
                    *s = y;
                    true
                }
                _ => false,
            };
            if rewritable && i2 != *i {
                l.item = Item::Inst(i2);
                changed = true;
            }
            if w & watch != 0 {
                break;
            }
        }
    }
    changed
}

fn dead_loads(lines: &mut Vec<AsmLine>) -> bool {
    let shown = shown_regs(lines);
    let mut dead: Vec<usize> = Vec::new();
    for k in 0..lines.len() {
        let Some(i) = inst(&lines[k]) else { continue };
        if i.mn != Mn::Ld || lines[k].events.iter().any(|e| matches!(e, Event::Inlined { .. })) {
            continue;
        }
        let mut pending = match i.ops.as_slice() {
            [Op::R(d), s] if is_plain8(*d) && matches!(s, Op::R(_) | Op::Imm(_) | Op::Mem(_) | Op::Ind(_) | Op::Idx(..)) => m8(*d),
            [Op::RR(d), s] if matches!(d, R16::BC | R16::DE | R16::HL) && matches!(s, Op::Imm(_) | Op::Mem(_)) => m16(*d),
            _ => continue,
        };
        let regs = pending;
        let mut ok = false;
        for j in k + 1..lines.len() {
            if shown[j] & regs != 0 {
                break;
            }
            let Some(i) = inst(&lines[j]) else {
                if matches!(lines[j].item, Item::Comment(_)) {
                    continue;
                }
                break;
            };
            let Some((r, w)) = effects(i) else { break };
            if r & pending != 0 {
                break;
            }
            pending &= !w;
            if pending == 0 {
                ok = true;
                break;
            }
        }
        if ok {
            dead.push(k);
        }
    }
    for &k in dead.iter().rev() {
        remove(lines, k);
    }
    !dead.is_empty()
}

/// M7.1 (`known-consts`, `zxc --next`): in straight-line code, a load of
/// a constant into a register or pair that already holds it is dropped
/// (`ld hl,0 / ld (x),hl / ld hl,0`); loads change no flags, so the
/// program is the same (crates/zxc-z80/tests/superopt.rs runs both
/// sequences). Known values: from constant loads and register copies;
/// forgotten at labels, inline assembler, control flow and any write.
pub fn known_consts(lines: &mut Vec<AsmLine>) -> bool {
    // A, B, C, D, E, H, L by `R8::idx`.
    let mut val: [Option<u8>; 8] = [None; 8];
    let mut dead = Vec::new();
    let num = |o: &Op| match o {
        Op::Imm(Imm { sym: None, off }) => Some(*off),
        _ => None,
    };
    for k in 0..lines.len() {
        let i = match &lines[k].item {
            Item::Comment(_) => continue,
            Item::Inst(i) => i,
            _ => {
                val = [None; 8];
                continue;
            }
        };
        let plain = |r: R8| is_plain8(r) && r.idx() < 8;
        match (i.mn, i.ops.as_slice()) {
            (Mn::Ld, [Op::R(d), s]) if plain(*d) && num(s).is_some() => {
                let c = num(s).unwrap() as u8;
                if val[d.idx()] == Some(c) {
                    dead.push(k);
                } else {
                    val[d.idx()] = Some(c);
                }
                continue;
            }
            (Mn::Ld, [Op::RR(p), s]) if matches!(p, R16::BC | R16::DE | R16::HL) && num(s).is_some() => {
                let c = num(s).unwrap() as u16;
                let (h, l) = p.halves();
                if val[h.idx()] == Some((c >> 8) as u8) && val[l.idx()] == Some(c as u8) {
                    dead.push(k);
                } else {
                    val[h.idx()] = Some((c >> 8) as u8);
                    val[l.idx()] = Some(c as u8);
                }
                continue;
            }
            (Mn::Ld, [Op::R(d), Op::R(s)]) if plain(*d) && plain(*s) => {
                val[d.idx()] = val[s.idx()];
                continue;
            }
            _ => {}
        }
        match may_write(i) {
            Some(w) => {
                for (x, v) in val.iter_mut().enumerate() {
                    if w & (1 << x) != 0 {
                        *v = None;
                    }
                }
            }
            None => val = [None; 8],
        }
    }
    for &k in dead.iter().rev() {
        remove(lines, k);
    }
    !dead.is_empty()
}

/// Registers an instruction may write (an over-approximation, unlike
/// `effects`' "certainly written": `set`/`res` on a register and the
/// block moves' BC are added); `None`: a barrier.
fn may_write(i: &MInst) -> Option<u16> {
    let (_, w) = effects(i)?;
    Some(match (i.mn, i.ops.as_slice()) {
        (Mn::Set | Mn::Res, [_, Op::R(r)]) => w | m8(*r),
        (Mn::Set | Mn::Res, [_, Op::Ind(_) | Op::Idx(..)]) => w,
        (Mn::Set | Mn::Res, _) => return None,
        (Mn::Ldir | Mn::Lddr | Mn::Ldi, _) => w | m16(R16::BC),
        _ => w,
    })
}

// ---- M9 (`zxc --next`): flag-aware rules and HL reuse ------------------

/// The flags compiled code can read: S, Z, P/V, C. (H and N are read only
/// by DAA, which the backend never emits; inline assembler is a barrier.)
const FS: u8 = 0x80;
const FZ: u8 = 0x40;
const FPV: u8 = 0x04;
const FC: u8 = 0x01;
const FALL: u8 = FS | FZ | FPV | FC;

/// (flags read, flags written) of a non-jump instruction; `None`: unknown.
fn flag_rw(i: &MInst) -> Option<(u8, u8)> {
    use Mn::*;
    let ops = i.ops.as_slice();
    let wide = matches!(ops.first(), Some(Op::RR(_)));
    Some(match i.mn {
        Ld | Set | Res | Cpl | Halt | Di | Ei | Nop | Exx | Out => (0, 0),
        Ex => match ops {
            [Op::RR(R16::AF), _] | [_, Op::AfAlt] | [Op::AfAlt, _] => return None,
            _ => (0, 0),
        },
        Push => (if ops == [Op::RR(R16::AF)] { FALL } else { 0 }, 0),
        Pop => (0, if ops == [Op::RR(R16::AF)] { FALL } else { 0 }),
        Add if wide => (0, FC),
        Adc | Sbc if wide => (FC, FALL),
        Add | Sub | And | Or | Xor | Cp | Neg => (0, FALL),
        Adc | Sbc => (FC, FALL),
        Inc | Dec if wide => (0, 0),
        Inc | Dec | Bit => (0, FS | FZ | FPV),
        Scf => (0, FC),
        Ccf => (FC, FC),
        Rlca | Rrca => (0, FC),
        Rla | Rra => (FC, FC),
        Rlc | Rrc | Sla | Sra | Srl => (0, FALL),
        Rl | Rr => (FC, FALL),
        Ldir | Lddr | Ldi => (0, FPV),
        In => match ops {
            [_, Op::PortC] => (0, FS | FZ | FPV),
            _ => (0, 0),
        },
        Jp | Jr | Djnz | Call | Ret => return None,
    })
}

fn cc_flag(c: Cc) -> u8 {
    match c {
        Cc::Z | Cc::Nz => FZ,
        Cc::C | Cc::Nc => FC,
        Cc::Po | Cc::Pe => FPV,
        Cc::P | Cc::M => FS,
    }
}

/// May one of the `pending` flags, as they are after line `k`, be read?
/// Straight-line scan (through fall-through labels); a jump to a block
/// (`.b`) or edge stub (`.e`) reads no flags there (blocks start with no
/// flags); any other jump target, a call, a return or anything unknown
/// counts as a read.
fn flags_read(lines: &[AsmLine], k: usize, pending: u8) -> bool {
    flags_read_at(lines, k, pending, true)
}

/// [`flags_read`]; with `ret_reads` false a plain `ret` reads no flags (a
/// compiled function's result is never in the flags; M10a `djnz`).
fn flags_read_at(lines: &[AsmLine], k: usize, mut pending: u8, ret_reads: bool) -> bool {
    for l in &lines[k + 1..] {
        let i = match &l.item {
            Item::Comment(_) | Item::Label(_) => continue,
            Item::Inst(i) => i,
            _ => return true,
        };
        match i.mn {
            Mn::Jp | Mn::Jr | Mn::Djnz => {
                let (c, t) = match i.ops.as_slice() {
                    [Op::Cond(c), Op::Label(t)] => (Some(*c), t),
                    [Op::Label(t)] => (None, t),
                    _ => return true,
                };
                if c.is_some_and(|c| cc_flag(c) & pending != 0) {
                    return true;
                }
                if !(t.starts_with(".b") || t.starts_with(".e")) {
                    return true;
                }
                if c.is_none() && i.mn != Mn::Djnz {
                    return false;
                }
            }
            Mn::Ret if !ret_reads && i.ops.is_empty() => return false,
            _ => {
                let Some((r, w)) = flag_rw(i) else { return true };
                if r & pending != 0 {
                    return true;
                }
                pending &= !w;
                if pending == 0 {
                    return false;
                }
            }
        }
    }
    true
}

/// M10a `djnz`: `dec b / jr nz,L` is `djnz L` when the flags `dec b`
/// sets (S, Z, P/V; H and N are never read) are not read afterwards,
/// on either path: `L` is a block (`.b`) or edge stub (`.e`), where no
/// flag is live, and the fall-through writes them before any read.
/// Instructions between the two that neither touch B nor the flags (`ex
/// de,hl`, loads not of B) stay, before the DJNZ. Not where the debugger
/// shows a variable in B (it would see the count one late). Run after
/// branch relaxation (a `jr` is in DJNZ's reach; removing the `dec` only
/// shortens other jumps). Proved in tests/superopt.rs
/// `m10a_djnz_is_exact`.
pub fn djnz(lines: &mut Vec<AsmLine>) -> bool {
    let mut changed = false;
    let shown = shown_regs(lines);
    let bm = m8(R8::B);
    let mut k = 0;
    while k + 1 < lines.len() {
        if !matches!(inst(&lines[k]), Some(MInst { mn: Mn::Dec, ops }) if ops.as_slice() == [Op::R(R8::B)]) || shown[k] & bm != 0 {
            k += 1;
            continue;
        }
        let mut j = k + 1;
        while j < lines.len() {
            match &lines[j].item {
                Item::Comment(_) => j += 1,
                Item::Inst(x) if x.mn != Mn::Jr => {
                    let quiet = effects(x).is_some_and(|(r, w)| (r | w) & (bm | F) == 0) && flag_rw(x) == Some((0, 0)) && shown[j] & bm == 0;
                    if !quiet {
                        break;
                    }
                    j += 1;
                }
                _ => break,
            }
        }
        let hit = j < lines.len()
            && match inst(&lines[j]) {
                Some(MInst { mn: Mn::Jr, ops }) => matches!(ops.as_slice(), [Op::Cond(Cc::Nz), Op::Label(t)] if t.starts_with(".b") || t.starts_with(".e")),
                _ => false,
            }
            && !flags_read_at(lines, j, FS | FZ | FPV, false);
        if hit {
            let d = lines.remove(k);
            j -= 1;
            if let Some(n) = (k..=j).find(|&x| matches!(lines[x].item, Item::Inst(_))) {
                let mut ev = d.events;
                ev.append(&mut lines[n].events);
                lines[n].events = ev;
                lines[n].flags |= d.flags;
            }
            if let Item::Inst(i) = &mut lines[j].item {
                let t = i.ops[1].clone();
                *i = MInst::new(Mn::Djnz, vec![t]);
            }
            changed = true;
        }
        k += 1;
    }
    changed
}

fn is_a8(i: &MInst) -> bool {
    // An 8-bit ALU operation on A (not `add hl,rr`).
    !matches!(i.ops.first(), Some(Op::RR(_)))
}

/// M9 `flags`: rules that need to know which flags are read afterwards.
/// * `or a` / `and a` straight after an instruction that set S and Z from
///   A (A unchanged since): removed when the flags it would change are
///   not read (after `or`/`xor`/`and` it changes none of S, Z, P/V, C);
/// * `cp 0` is `or a` when P/V is not read;
/// * `ld a,0` is `xor a` when no flag is read;
/// * `add a,255` / `sub 1` are `dec a`, `add a,1` / `sub 255` `inc a`, when
///   C is not read;
/// * `ld a,(hl) / inc a / ld (hl),a` is `inc (hl) / ld a,(hl)` (`dec` and
///   `(ix+d)` too): the same registers and flags, a byte shorter (and the
///   load may then be dead).
pub fn flag_rules(lines: &mut Vec<AsmLine>) -> bool {
    let mut changed = false;
    let shown = shown_regs(lines);
    let mut k = 0;
    while k < lines.len() {
        let Some(i) = inst(&lines[k]).cloned() else {
            k += 1;
            continue;
        };
        let imm = |o: &Op| match o {
            Op::Imm(Imm { sym: None, off }) => Some(*off),
            _ => None,
        };
        match (i.mn, i.ops.as_slice()) {
            (Mn::Or | Mn::And, [Op::R(R8::A)]) => {
                // the producer: back over lines that write neither A nor flags
                let mut j = k;
                let mut prod: Option<MInst> = None;
                while j > 0 {
                    j -= 1;
                    match &lines[j].item {
                        Item::Comment(_) => continue,
                        Item::Inst(p) => {
                            let (fr, fw) = match flag_rw(p) {
                                Some(x) => x,
                                None => break,
                            };
                            let aw = may_write(p).map_or(true, |w| w & 1 != 0);
                            if fw != 0 || aw {
                                if fw & (FS | FZ) == (FS | FZ) && aw && is_a8(p) {
                                    prod = Some(p.clone());
                                }
                                let _ = fr;
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                let Some(p) = prod else {
                    k += 1;
                    continue;
                };
                let ok = match p.mn {
                    Mn::Or | Mn::Xor | Mn::And => true,
                    Mn::Add | Mn::Adc | Mn::Sub | Mn::Sbc | Mn::Neg | Mn::Inc | Mn::Dec => !flags_read(lines, k, FC | FPV),
                    _ => false,
                };
                if ok {
                    remove(lines, k);
                    changed = true;
                    continue;
                }
            }
            (Mn::Cp, [o]) if imm(o) == Some(0) && !flags_read(lines, k, FPV) => {
                lines[k].item = Item::Inst(MInst::new(Mn::Or, vec![Op::R(R8::A)]));
                changed = true;
                continue; // (look at it again as an `or a`)
            }
            (Mn::Ld, [Op::R(R8::A), o]) if imm(o) == Some(0) && shown[k] & 1 == 0 && !flags_read(lines, k, FALL) => {
                lines[k].item = Item::Inst(MInst::new(Mn::Xor, vec![Op::R(R8::A)]));
                changed = true;
            }
            (Mn::Add, [Op::R(R8::A), o]) | (Mn::Sub, [o]) if imm(o).is_some() && !flags_read(lines, k, FC) => {
                let v = imm(o).unwrap() & 0xFF;
                let d = if i.mn == Mn::Add { v } else { (256 - v) & 0xFF };
                let mn = match d {
                    1 => Some(Mn::Inc),
                    255 => Some(Mn::Dec),
                    _ => None,
                };
                if let Some(mn) = mn {
                    lines[k].item = Item::Inst(MInst::new(mn, vec![Op::R(R8::A)]));
                    changed = true;
                    continue;
                }
            }
            (Mn::Ld, [Op::R(R8::A), m @ (Op::Ind(R16::HL) | Op::Idx(..))]) => {
                let m = m.clone();
                let n1 = next_inst(lines, k);
                let n2 = n1.and_then(|x| next_inst(lines, x));
                if let (Some(a), Some(b)) = (n1, n2) {
                    let step = match inst(&lines[a]) {
                        Some(MInst { mn: mn @ (Mn::Inc | Mn::Dec), ops }) if ops == &[Op::R(R8::A)] => Some(*mn),
                        _ => None,
                    };
                    let back = matches!(inst(&lines[b]), Some(MInst { mn: Mn::Ld, ops }) if ops.as_slice() == [m.clone(), Op::R(R8::A)]);
                    if let (Some(mn), true) = (step, back)
                        && (shown[k] | shown[a] | shown[b]) & 1 == 0
                    {
                        lines[k].item = Item::Inst(MInst::new(mn, vec![m.clone()]));
                        lines[a].item = Item::Inst(MInst::new(Mn::Ld, vec![Op::R(R8::A), m.clone()]));
                        remove(lines, b);
                        changed = true;
                    }
                }
            }
            _ => {}
        }
        k += 1;
    }
    changed
}

/// M9 `hl-reuse`: HL known as BC or DE plus an offset (from `ld hl,K /
/// add hl,rr`, `ld h,b / ld l,c`, `inc hl`, `dec hl`); the next address
/// off the same pair is reached with `inc hl` / `dec hl` (up to three)
/// instead of being computed again: `ld hl,7 / add hl,bc / ld (hl),0 /
/// ld hl,8 / add hl,bc` ends `inc hl`. `ld hl,0|1 / add hl,rr` is `ld h,r
/// / ld l,r` (and `inc hl`). Only where C is not read after the `add`
/// (`inc hl` changes no flags); not where the debugger shows a variable
/// in H or L.
pub fn hl_reuse(lines: &mut Vec<AsmLine>) -> bool {
    let shown = shown_regs(lines);
    let hm = m16(R16::HL);
    let mut hl: Option<(R16, i32)> = None;
    let mut changed = false;
    let mut k = 0;
    // (replacement for lines k..end, new state)
    while k < lines.len() {
        let i = match &lines[k].item {
            Item::Comment(_) => {
                k += 1;
                continue;
            }
            Item::Inst(i) => i.clone(),
            _ => {
                hl = None;
                k += 1;
                continue;
            }
        };
        // Pattern A: ld hl,K / add hl,rr
        if let (Mn::Ld, [Op::RR(R16::HL), Op::Imm(Imm { sym: None, off })]) = (i.mn, i.ops.as_slice())
            && let Some(a) = next_inst(lines, k)
            && let Some(MInst { mn: Mn::Add, ops }) = inst(&lines[a])
            && let [Op::RR(R16::HL), Op::RR(rr @ (R16::BC | R16::DE))] = ops.as_slice()
        {
            let (rr, kk) = (*rr, (*off as i32) & 0xFFFF);
            let kk = if kk >= 0x8000 { kk - 0x10000 } else { kk };
            let free = (shown[k] | shown[a]) & hm == 0 && !flags_read(lines, a, FC);
            let repl: Option<Vec<MInst>> = match hl {
                Some((b, o)) if b == rr && (kk - o).abs() <= 3 && free => {
                    let d = kk - o;
                    Some((0..d.abs()).map(|_| MInst::new(if d > 0 { Mn::Inc } else { Mn::Dec }, vec![Op::RR(R16::HL)])).collect())
                }
                _ if (0..=1).contains(&kk) && free => {
                    let (h, l) = rr.halves();
                    let mut v = vec![MInst::new(Mn::Ld, vec![Op::R(R8::H), Op::R(h)]), MInst::new(Mn::Ld, vec![Op::R(R8::L), Op::R(l)])];
                    if kk == 1 {
                        v.push(MInst::new(Mn::Inc, vec![Op::RR(R16::HL)]));
                    }
                    Some(v)
                }
                _ => None,
            };
            hl = Some((rr, kk));
            if let Some(v) = repl {
                // lines k (ld) and a (add) become v
                let mut events: Vec<Event> = std::mem::take(&mut lines[k].events);
                events.append(&mut lines[a].events);
                let tmpl = lines[k].clone();
                remove(lines, a);
                lines.remove(k);
                let n = v.len();
                for (j, m) in v.into_iter().enumerate() {
                    let mut l = AsmLine { item: Item::Inst(m), events: Vec::new(), ..tmpl.clone() };
                    if j == 0 {
                        l.events = events.clone();
                    }
                    lines.insert(k + j, l);
                }
                if n == 0 {
                    // nothing left: the events go to the next line
                    if let Some(l) = lines.get_mut(k) {
                        let mut ev = events;
                        ev.append(&mut l.events);
                        l.events = ev;
                    }
                }
                changed = true;
                k += n;
            } else {
                k = a + 1;
            }
            continue;
        }
        // Pattern B: ld h,b / ld l,c [/ inc hl ...]
        if let (Mn::Ld, [Op::R(R8::H), Op::R(hs @ (R8::B | R8::D))]) = (i.mn, i.ops.as_slice())
            && let Some(a) = next_inst(lines, k)
            && let Some(MInst { mn: Mn::Ld, ops }) = inst(&lines[a])
            && let [Op::R(R8::L), Op::R(ls)] = ops.as_slice()
            && ((*hs == R8::B && *ls == R8::C) || (*hs == R8::D && *ls == R8::E))
        {
            let rr = if *hs == R8::B { R16::BC } else { R16::DE };
            let mut n = 0;
            let mut end = a;
            while let Some(x) = next_inst(lines, end) {
                if inst(&lines[x]).is_some_and(|m| m.mn == Mn::Inc && m.ops == [Op::RR(R16::HL)]) {
                    n += 1;
                    end = x;
                } else {
                    break;
                }
            }
            if let Some((b, o)) = hl
                && b == rr
                && ((n - o).abs() as usize) < 2 + n as usize
                && shown[k..=end].iter().all(|s| s & hm == 0)
            {
                let d = n - o;
                let mut events: Vec<Event> = Vec::new();
                let tmpl = lines[k].clone();
                for j in (k..=end).rev() {
                    if matches!(lines[j].item, Item::Inst(_)) {
                        let mut l = lines.remove(j);
                        let mut ev = std::mem::take(&mut l.events);
                        ev.append(&mut events);
                        events = ev;
                    }
                }
                let cnt = d.unsigned_abs() as usize;
                for j in 0..cnt {
                    let m = MInst::new(if d > 0 { Mn::Inc } else { Mn::Dec }, vec![Op::RR(R16::HL)]);
                    let mut l = AsmLine { item: Item::Inst(m), events: Vec::new(), ..tmpl.clone() };
                    if j == 0 {
                        l.events = std::mem::take(&mut events);
                    }
                    lines.insert(k + j, l);
                }
                if !events.is_empty()
                    && let Some(l) = lines.get_mut(k)
                {
                    let mut ev = events;
                    ev.append(&mut l.events);
                    l.events = ev;
                }
                hl = Some((rr, n));
                changed = true;
                // (the comments between stayed: skip what was inserted)
                k += cnt;
                continue;
            }
            hl = Some((rr, n));
            k = end + 1;
            continue;
        }
        match (i.mn, i.ops.as_slice()) {
            (Mn::Inc, [Op::RR(R16::HL)]) => {
                hl = hl.map(|(b, o)| (b, o + 1));
            }
            (Mn::Dec, [Op::RR(R16::HL)]) => {
                hl = hl.map(|(b, o)| (b, o - 1));
            }
            _ => match may_write(&i) {
                Some(w) => {
                    if let Some((b, _)) = hl
                        && w & (hm | m16(b)) != 0
                    {
                        hl = None;
                    }
                }
                None => hl = None,
            },
        }
        k += 1;
    }
    changed
}

/// Register allocation round 2 (`jump-thread`, after branch relaxation):
/// a jump to a label whose first instruction is an unconditional jump
/// (`jp L1` or `jr cc,L1` where `L1: jr L2`) goes to `L2` itself (chains
/// followed up to eight steps; a cycle stays as it is). Never larger: a
/// `jr` is retargeted only when the new target is in its reach, a `jp`
/// stays a `jp` (relaxation runs again afterwards and may shorten it). The
/// jump at `L1` stays (other code may fall into it), so the line table
/// keeps every statement's address; a breakpoint on a statement that is
/// only a jump (`continue;`, an `if`'s end) is no longer hit on the paths
/// threaded past it. Local labels only (`.x`, within one function); code
/// sizes as relaxation counts them (inline assembler blocks it).
pub fn thread_jumps(lines: &mut [AsmLine]) -> bool {
    use std::collections::HashMap;
    let jump_to = |i: &MInst| -> Option<String> {
        match (i.mn, i.ops.as_slice()) {
            (Mn::Jp | Mn::Jr, [Op::Label(t)]) if t.starts_with('.') => Some(t.clone()),
            _ => None,
        }
    };
    // Positions, labels, and each local label's first instruction if it is
    // an unconditional jump to a local label.
    let mut pos = Vec::with_capacity(lines.len());
    let mut at = 0i32;
    let mut labels: HashMap<String, i32> = HashMap::new();
    let mut first_jp: HashMap<String, String> = HashMap::new();
    let mut global = String::new();
    for (k, l) in lines.iter().enumerate() {
        pos.push(at);
        match &l.item {
            Item::Inst(i) => at += i.cost().bytes as i32,
            Item::Asm(_) => at += 256,
            Item::Label(s) if !s.starts_with('.') => {
                global = s.clone();
                labels.insert(s.clone(), at);
            }
            Item::Label(s) => {
                labels.insert(format!("{global}{s}"), at);
                let mut j = k + 1;
                while j < lines.len() && matches!(lines[j].item, Item::Comment(_) | Item::Label(_)) {
                    j += 1;
                }
                if let Some(t) = lines.get(j).and_then(inst).and_then(jump_to) {
                    first_jp.insert(format!("{global}{s}"), t);
                }
            }
            _ => {}
        }
    }
    if first_jp.is_empty() {
        return false;
    }
    let mut changed = false;
    let mut global = String::new();
    for (k, l) in lines.iter_mut().enumerate() {
        match &mut l.item {
            Item::Label(s) if !s.starts_with('.') => global = s.clone(),
            Item::Inst(i) if matches!(i.mn, Mn::Jp | Mn::Jr) => {
                let jr = i.mn == Mn::Jr;
                let at = match i.ops.as_mut_slice() {
                    [Op::Label(t)] | [Op::Cond(_), Op::Label(t)] if t.starts_with('.') => t,
                    _ => continue,
                };
                let mut t = at.clone();
                let mut steps = 0;
                while let Some(n) = first_jp.get(&format!("{global}{t}")) {
                    if *n == t || steps == 8 {
                        break;
                    }
                    t = n.clone();
                    steps += 1;
                }
                if steps == 0 || steps == 8 || t == *at {
                    continue;
                }
                let Some(&dest) = labels.get(&format!("{global}{t}")) else { continue };
                if jr && !(-128..=127).contains(&(dest - (pos[k] + 2))) {
                    continue;
                }
                *at = t;
                changed = true;
            }
            _ => {}
        }
    }
    changed
}
