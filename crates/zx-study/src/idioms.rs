//! S7b: comments for idioms the study recognises: a small table of
//! patterns over instruction sequences.
//!
//! | Idiom | Pattern |
//! |---|---|
//! | screen address arithmetic | `AND $07`/`$18`/`$38`/`$F8`/`$E0` with `OR $40`/`ADD A,$40`, or three `RRCA`/`RLCA` and an `AND`, within 8 instructions |
//! | next pixel row | `INC H` then `LD A,H` / `AND $07` |
//! | attribute address | `OR $58` / `LD H,$58`-`$5A` after shifts |
//! | LDIR / LDDR copies and fills | `LD HL,s` / `LD DE,d` / `LD BC,n` / `LDIR` (a fill when DE = HL + 1) |
//! | IM 2 set-up | `LD A,n` / `LD I,A` / `IM 2` |
//! | the interrupt routine | the IM 2 vector's target |
//! | keyboard row reads | `LD A,$xx` / `IN A,($FE)`, or `LD BC,$xxFE` / `IN r,(C)` |
//! | Kempston joystick | `IN A,($1F)` |
//! | AY register writes | `LD BC,$FFFD` / `OUT (C),r`; `LD B,$BF` / `OUT (C),r` |
//! | border and beeper | `OUT ($FE),A`; `XOR $10` / `OUT ($FE),A` toggles the speaker |
//! | stack-based sprite routine | `LD SP,...` followed by four or more `POP`/`PUSH` |
//! | loops with trip counts | `LD B,n` before a `DJNZ` back past it |

use serde::{Deserialize, Serialize};

use crate::analyse::Inst;
use crate::names;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IdiomKind {
    ScreenAddress,
    NextPixelRow,
    AttrAddress,
    BlockCopy,
    BlockFill,
    Im2Setup,
    InterruptRoutine,
    KeyboardRow,
    Kempston,
    AySelect,
    AyWrite,
    Border,
    Beeper,
    StackSprite,
    Loop,
}

impl IdiomKind {
    pub fn name(self) -> &'static str {
        match self {
            IdiomKind::ScreenAddress => "screen address arithmetic",
            IdiomKind::NextPixelRow => "next pixel row",
            IdiomKind::AttrAddress => "attribute address",
            IdiomKind::BlockCopy => "LDIR/LDDR copy",
            IdiomKind::BlockFill => "LDIR fill",
            IdiomKind::Im2Setup => "IM 2 set-up",
            IdiomKind::InterruptRoutine => "the interrupt routine",
            IdiomKind::KeyboardRow => "keyboard row read",
            IdiomKind::Kempston => "Kempston joystick read",
            IdiomKind::AySelect => "AY register select",
            IdiomKind::AyWrite => "AY register write",
            IdiomKind::Border => "border/speaker port",
            IdiomKind::Beeper => "beeper toggle",
            IdiomKind::StackSprite => "stack-based sprite routine",
            IdiomKind::Loop => "loop with a trip count",
        }
    }
}

/// An idiom found: at the instruction `addr`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Idiom {
    pub addr: u16,
    pub kind: IdiomKind,
    pub comment: String,
}

fn imm8(text: &str, prefix: &str) -> Option<u8> {
    text.strip_prefix(prefix).and_then(|h| h.strip_prefix('$')).and_then(|h| u8::from_str_radix(h, 16).ok())
}

fn imm16(text: &str, prefix: &str) -> Option<u16> {
    text.strip_prefix(prefix).and_then(|h| h.strip_prefix('$')).filter(|h| h.len() == 4).and_then(|h| u16::from_str_radix(h, 16).ok())
}

/// Find idioms in `insts` (sorted by address; runs of consecutive code
/// are matched within themselves). `isr`: the IM 2 routine, if known.
pub fn find(insts: &[Inst], isr: Option<u16>) -> Vec<Idiom> {
    let mut out: Vec<Idiom> = Vec::new();
    let push = |out: &mut Vec<Idiom>, addr: u16, kind: IdiomKind, comment: String| {
        if !out.iter().any(|i| i.addr == addr && i.kind == kind) {
            out.push(Idiom { addr, kind, comment });
        }
    };
    // Runs of instructions that follow each other in memory.
    let mut runs: Vec<&[Inst]> = Vec::new();
    let mut s = 0;
    for k in 1..=insts.len() {
        if k == insts.len() || insts[k].addr as u32 != insts[k - 1].end() {
            runs.push(&insts[s..k]);
            s = k;
        }
    }
    for run in runs {
        for (k, i) in run.iter().enumerate() {
            let t = i.text.as_str();
            let win = &run[k..(k + 8).min(run.len())];
            let back = &run[k.saturating_sub(6)..k];
            // Screen address arithmetic.
            if matches!(t, "AND $07" | "AND $18" | "AND $38" | "AND $F8" | "AND $E0" | "AND $C0") {
                let base = win.iter().any(|j| matches!(j.text.as_str(), "OR $40" | "ADD A,$40" | "OR $48" | "OR $50"));
                let shifts = win.iter().filter(|j| matches!(j.text.as_str(), "RRCA" | "RLCA" | "RRA" | "RLA" | "SRL A" | "SLA A")).count() >= 2;
                if base || (shifts && win.iter().any(|j| j.text.starts_with("OR ") || j.text.starts_with("ADD A,"))) {
                    push(&mut out, i.addr, IdiomKind::ScreenAddress, "screen address arithmetic: y's bits split into the $4000 + (y&$C0)<<5 + (y&7)<<8 + (y&$38)<<2 layout".into());
                }
            }
            if t == "INC H"
                && run.get(k + 1).is_some_and(|j| j.text == "LD A,H")
                && run.get(k + 2).is_some_and(|j| j.text == "AND $07")
            {
                push(&mut out, i.addr, IdiomKind::NextPixelRow, "next pixel row: INC H moves down one line inside a character row; AND 7 = 0 means the row is crossed".into());
            }
            if matches!(t, "OR $58" | "LD H,$58" | "LD H,$59" | "LD H,$5A" | "ADD A,$58")
                && back.iter().chain(win.iter()).any(|j| matches!(j.text.as_str(), "RRCA" | "RRA" | "SRL A" | "AND $03" | "AND $18"))
            {
                push(&mut out, i.addr, IdiomKind::AttrAddress, "attribute address: $5800 + row*32 + column".into());
            }
            // Block copies.
            if t == "LDIR" || t == "LDDR" {
                let hl = back.iter().rev().find_map(|j| imm16(&j.text, "LD HL,"));
                let de = back.iter().rev().find_map(|j| imm16(&j.text, "LD DE,"));
                let bc = back.iter().rev().find_map(|j| imm16(&j.text, "LD BC,"));
                let fill = matches!((hl, de), (Some(h), Some(d)) if d == h.wrapping_add(1))
                    || back.iter().any(|j| j.text == "LD (HL),A" || j.text.starts_with("LD (HL),$")) && back.iter().any(|j| j.text == "INC DE");
                let n = bc.map(|n| format!("{n} bytes")).unwrap_or_else(|| "BC bytes".into());
                let at = |v: Option<u16>, r: &str| v.map(|v| format!("${v:04X}")).unwrap_or_else(|| r.into());
                if fill {
                    push(&mut out, i.addr, IdiomKind::BlockFill, format!("fill {n} from {} with its first byte ({t} with DE = HL + 1)", at(hl, "HL")));
                } else {
                    push(&mut out, i.addr, IdiomKind::BlockCopy, format!("copy {n} from {} to {} ({t}, 21 T-states a byte)", at(hl, "HL"), at(de, "DE")));
                }
            }
            // IM 2.
            if t == "IM 2" {
                let table = back.iter().rev().zip(back.iter().rev().skip(1)).find_map(|(b, a)| (b.text == "LD I,A").then(|| imm8(&a.text, "LD A,")).flatten());
                let c = match (table, isr) {
                    (Some(p), Some(r)) => format!("IM 2 set-up: vector table at ${:04X}, the interrupt routine at ${r:04X}", (p as u16) << 8),
                    (Some(p), None) => format!("IM 2 set-up: vector table at ${:04X}", (p as u16) << 8),
                    _ => "IM 2 set-up".into(),
                };
                push(&mut out, i.addr, IdiomKind::Im2Setup, c);
            }
            if Some(i.addr) == isr {
                push(&mut out, i.addr, IdiomKind::InterruptRoutine, "the interrupt routine (IM 2's vector): runs 50 times a second".into());
            }
            // Ports.
            if t == "IN A,($FE)" {
                let row = back.iter().rev().find_map(|j| imm8(&j.text, "LD A,"));
                let c = match row.and_then(names::key_row) {
                    Some(r) => format!("keyboard row read: half-row {r} (port ${:02X}FE)", row.unwrap_or(0)),
                    None => "keyboard read (port $FE)".into(),
                };
                push(&mut out, i.addr, IdiomKind::KeyboardRow, c);
            }
            if t.starts_with("IN ")
                && t.ends_with(",(C)")
                && let Some(bc) = back.iter().rev().find_map(|j| imm16(&j.text, "LD BC,"))
            {
                if bc & 0xFF == 0xFE {
                    let hi = (bc >> 8) as u8;
                    let c = match names::key_row(hi) {
                        Some(r) => format!("keyboard row read: half-row {r} (port ${bc:04X})"),
                        None => format!("keyboard read (port ${bc:04X})"),
                    };
                    push(&mut out, i.addr, IdiomKind::KeyboardRow, c);
                } else if bc & 0xFF == 0x1F {
                    push(&mut out, i.addr, IdiomKind::Kempston, "Kempston joystick read (port $1F)".into());
                }
            }
            if t == "IN A,($1F)" {
                push(&mut out, i.addr, IdiomKind::Kempston, "Kempston joystick read: bits fire, up, down, left, right".into());
            }
            if t.starts_with("OUT (C),") {
                let bc = back.iter().rev().find_map(|j| imm16(&j.text, "LD BC,"));
                let b = back.iter().rev().find_map(|j| imm8(&j.text, "LD B,"));
                if bc == Some(0xFFFD) || (b == Some(0xFF) && bc.is_none()) {
                    push(&mut out, i.addr, IdiomKind::AySelect, "AY register select (port $FFFD)".into());
                } else if bc == Some(0xBFFD) || b == Some(0xBF) {
                    push(&mut out, i.addr, IdiomKind::AyWrite, "AY register write (port $BFFD)".into());
                }
            }
            if t == "OUT ($FE),A" {
                if back.iter().any(|j| j.text == "XOR $10" || j.text == "XOR $18") {
                    push(&mut out, i.addr, IdiomKind::Beeper, "beeper toggle: bit 4 of port $FE moves the speaker".into());
                } else {
                    push(&mut out, i.addr, IdiomKind::Border, "border colour (bits 0-2) and speaker (bit 4), port $FE".into());
                }
            }
            // The stack as a pointer.
            if t.starts_with("LD SP,") && t != "LD SP,$" {
                let pops = win.iter().skip(1).filter(|j| j.op() == "POP" || j.op() == "PUSH").count();
                if pops >= 4 {
                    push(&mut out, i.addr, IdiomKind::StackSprite, format!("stack-based copy: SP points into data and {pops} POP/PUSH move 2 bytes each (a sprite or screen routine; interrupts must be off or harmless)"));
                }
            }
            // Loops with a trip count.
            if i.op() == "DJNZ"
                && let Some(tg) = i.target()
                && tg <= i.addr
            {
                // The LD B,n just before the loop's start.
                let start = run.iter().position(|j| j.addr == tg);
                let n = start.and_then(|s| run[s.saturating_sub(3)..s].iter().rev().find_map(|j| imm8(&j.text, "LD B,")));
                let c = match n {
                    Some(0) => "loop: runs 256 times (LD B,0 then DJNZ)".to_string(),
                    Some(n) => format!("loop: runs {n} times (LD B,{n} then DJNZ)"),
                    None => "loop: DJNZ counts B down".to_string(),
                };
                push(&mut out, i.addr, IdiomKind::Loop, c);
            }
        }
    }
    out.sort_by_key(|i| i.addr);
    out
}
