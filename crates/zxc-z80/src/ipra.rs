//! Interprocedural register allocation (IPRA, release builds): a compiled
//! function's contract at its call sites says which registers it really
//! changes instead of the default ABI's "AF BC DE HL alt", so callers keep
//! values in the others across the call. Functions are compiled callees
//! first; a function in a call cycle, or one whose code calls anything
//! unknown (a function pointer, inline assembler, a routine without a
//! contract, the ROM), changes everything the ABI allows.
//!
//! The set is read off the generated code: the registers each instruction
//! writes, and for each call or jump out of the function the callee's own
//! set. Only the ABI's registers count (IX and IY are kept by every
//! compiled function, as before).

use std::collections::HashMap;

use zxc_contract::RegSet;

use crate::minst::*;
use crate::{AsmLine, Item};

/// The default ABI's changeable registers.
pub fn abi() -> RegSet {
    RegSet::parse("AF BC DE HL alt").unwrap()
}

fn r8(r: R8) -> RegSet {
    RegSet::parse_item(match r {
        R8::A => "A",
        R8::B => "B",
        R8::C => "C",
        R8::D => "D",
        R8::E => "E",
        R8::H => "H",
        R8::L => "L",
        R8::Ixh => "IXH",
        R8::Ixl => "IXL",
        R8::Iyh => "IYH",
        R8::Iyl => "IYL",
    })
    .unwrap()
}

fn r16(r: R16) -> RegSet {
    RegSet::parse_item(r.name()).unwrap_or(RegSet::ALL)
}

/// Registers an instruction writes (control flow aside: calls and jumps
/// out are the caller's business). `None`: not known.
pub fn writes(i: &MInst) -> Option<RegSet> {
    use Mn::*;
    let f = RegSet::parse_item("F").unwrap();
    let a = RegSet::parse_item("A").unwrap();
    let ops = i.ops.as_slice();
    let dest = |o: &Op| match o {
        Op::R(r) => Some(r8(*r)),
        Op::RR(r) if *r == R16::SP => Some(RegSet::EMPTY),
        Op::RR(r) => Some(r16(*r)),
        Op::Ind(_) | Op::Idx(..) | Op::Mem(_) => Some(RegSet::EMPTY),
        _ => None,
    };
    Some(match i.mn {
        Ld => match ops {
            [d, _] => dest(d)?,
            _ => return None,
        },
        Push | Nop | Di | Ei | Halt | Jp | Jr | Call | Ret => RegSet::EMPTY,
        Out => RegSet::EMPTY,
        Pop => match ops {
            [Op::RR(r)] => r16(*r),
            _ => return None,
        },
        Ex => match ops {
            [Op::RR(R16::DE), Op::RR(R16::HL)] => RegSet::parse("DE HL").unwrap(),
            [Op::RR(R16::AF), Op::AfAlt] => RegSet::parse("AF AF'").unwrap(),
            [Op::Ind(R16::SP), Op::RR(r)] => r16(*r),
            _ => return None,
        },
        Exx => RegSet::parse("BC DE HL BC' DE' HL'").unwrap(),
        Add | Adc | Sbc | Sub | And | Or | Xor => match ops {
            [Op::RR(r), _] => r16(*r) | f,
            [Op::R(r), _] => r8(*r) | f,
            [_] => a | f,
            _ => return None,
        },
        Cp | Scf | Ccf | Bit => f,
        Inc | Dec => match ops {
            [Op::RR(r)] => dest(&Op::RR(*r))?,
            [o] => dest(o)? | f,
            _ => return None,
        },
        Neg | Cpl | Rlca | Rla | Rrca | Rra => a | f,
        Rlc | Rl | Rrc | Rr | Sla | Sra | Srl => match ops {
            [o] => dest(o)? | f,
            _ => return None,
        },
        Set | Res => match ops {
            [_, o] => dest(o)?,
            _ => return None,
        },
        Djnz => RegSet::parse_item("B").unwrap(),
        Ldir | Lddr | Ldi => RegSet::parse("BC DE HL F").unwrap(),
        In => match ops {
            [Op::R(R8::A), Op::Port(_)] => a,
            [Op::R(r), Op::PortC] => r8(*r) | f,
            _ => return None,
        },
    })
}

/// What a compiled function changes, from its code: `known` gives the
/// sets of the routines it calls or jumps to (compiled functions done
/// before it, runtime routines, routines with contracts); anything else
/// it reaches makes it the whole ABI set.
pub fn changed_by(lines: &[AsmLine], known: &dyn Fn(&str) -> Option<RegSet>) -> RegSet {
    let all = abi();
    let mut s = RegSet::EMPTY;
    for l in lines {
        match &l.item {
            Item::Inst(i) => {
                let out = match (i.mn, i.ops.as_slice()) {
                    // Out of the function: the target's set.
                    (Mn::Call | Mn::Jp, [.., Op::Label(t)]) if !t.starts_with('.') => known(t),
                    (Mn::Jr | Mn::Djnz, [.., Op::Label(t)]) if !t.starts_with('.') => known(t),
                    // An indirect jump or call: unknown.
                    (Mn::Jp | Mn::Call, [Op::Ind(_)] | [Op::RR(_)]) => None,
                    _ => None.or(writes(i)),
                };
                // A jump to a local label is within the function; one to
                // another routine is that routine's set (above).
                match out {
                    Some(w) => s = s | w,
                    None => return all,
                }
            }
            Item::Asm(t) => {
                let t = t.trim();
                // Inline assembler: unknown (labels and comments aside).
                if !t.is_empty() && !t.starts_with(';') && !t.ends_with(':') {
                    return all;
                }
            }
            _ => {}
        }
    }
    s & all
}

/// What each runtime routine changes (its contract), parsed once.
pub fn runtime_sets() -> &'static HashMap<String, RegSet> {
    static SETS: std::sync::OnceLock<HashMap<String, RegSet>> = std::sync::OnceLock::new();
    SETS.get_or_init(|| zxc_rt::contracts().contracts.iter().map(|c| (c.name.clone(), c.changed())).collect())
}
