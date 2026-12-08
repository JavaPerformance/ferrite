//! Instruction encoding: every documented and undocumented Z80 instruction.
//!
//! The number of bytes never depends on operand values, so addresses are
//! known after the first pass even with forward references. Operand values
//! that cannot be evaluated yet are encoded as 0 and the error is returned
//! beside the bytes.

use crate::expr::{Expr, Scope, eval};
use crate::lex::Diag;
use crate::parse::{Operand, Opk, Reg};

/// An 8-bit operand in the `r` field of an opcode.
#[derive(Clone, Copy)]
enum R8Kind {
    /// B C D E H L A
    Plain,
    /// (HL)
    MemHl,
    /// IXH IXL IYH IYL
    Half,
    /// (IX+d) (IY+d)
    Indexed,
}

#[derive(Clone, Copy)]
struct R8<'a> {
    code: u8,
    kind: R8Kind,
    prefix: Option<u8>,
    /// Displacement and its column.
    disp: Option<(&'a Expr, usize)>,
}

fn prefix_of(r: Reg) -> u8 {
    if matches!(r, Reg::Ix | Reg::Ixh | Reg::Ixl) { 0xDD } else { 0xFD }
}

fn r8(op: &Operand) -> Option<R8<'_>> {
    let plain = |code| Some(R8 { code, kind: R8Kind::Plain, prefix: None, disp: None });
    match &op.kind {
        Opk::Reg(r) => match r {
            Reg::B => plain(0),
            Reg::C => plain(1),
            Reg::D => plain(2),
            Reg::E => plain(3),
            Reg::H => plain(4),
            Reg::L => plain(5),
            Reg::A => plain(7),
            Reg::Ixh | Reg::Iyh | Reg::Ixl | Reg::Iyl => Some(R8 {
                code: if matches!(r, Reg::Ixh | Reg::Iyh) { 4 } else { 5 },
                kind: R8Kind::Half,
                prefix: Some(prefix_of(*r)),
                disp: None,
            }),
            _ => None,
        },
        Opk::Ind(Reg::Hl) => Some(R8 { code: 6, kind: R8Kind::MemHl, prefix: None, disp: None }),
        Opk::Idx(r, d) => {
            let disp = d.as_ref().map(|(e, c)| (e, *c));
            Some(R8 { code: 6, kind: R8Kind::Indexed, prefix: Some(prefix_of(*r)), disp })
        }
        _ => None,
    }
}

/// BC DE HL SP (and IX IY in the HL slot): (prefix, p field).
fn rp(op: &Operand) -> Option<(Option<u8>, u8)> {
    match op.kind {
        Opk::Reg(Reg::Bc) => Some((None, 0)),
        Opk::Reg(Reg::De) => Some((None, 1)),
        Opk::Reg(Reg::Hl) => Some((None, 2)),
        Opk::Reg(Reg::Sp) => Some((None, 3)),
        Opk::Reg(r @ (Reg::Ix | Reg::Iy)) => Some((Some(prefix_of(r)), 2)),
        _ => None,
    }
}

/// Condition code: NZ Z NC C PO PE P M.
fn cond(op: &Operand) -> Option<u8> {
    match &op.kind {
        Opk::Reg(Reg::C) => Some(3),
        Opk::Imm(Expr::Sym(n, _)) => {
            ["NZ", "Z", "NC", "C", "PO", "PE", "P", "M"].iter().position(|c| n.eq_ignore_ascii_case(c)).map(|p| p as u8)
        }
        _ => None,
    }
}

fn is(op: &Operand, r: Reg) -> bool {
    matches!(op.kind, Opk::Reg(x) if x == r)
}

fn imm(op: &Operand) -> Option<&Expr> {
    match &op.kind {
        Opk::Imm(e) => Some(e),
        _ => None,
    }
}

pub(crate) struct Enc<'a> {
    scope: &'a dyn Scope,
    here: i64,
    out: Vec<u8>,
    /// First error evaluating an operand value.
    verr: Option<Diag>,
}

/// Result of encoding: the bytes (always the instruction's full length)
/// and possibly an error about an operand value.
pub(crate) type Encoded = (Vec<u8>, Option<Diag>);

impl Enc<'_> {
    fn b(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    fn value(&mut self, e: &Expr) -> Option<i64> {
        match eval(e, self.scope) {
            Ok(v) => Some(v),
            Err(d) => {
                self.fail(d);
                None
            }
        }
    }

    fn fail(&mut self, d: Diag) {
        if self.verr.is_none() {
            self.verr = Some(d);
        }
    }

    fn ranged(&mut self, e: &Expr, col: usize, lo: i64, hi: i64, what: &str) -> i64 {
        match self.value(e) {
            Some(v) if (lo..=hi).contains(&v) => v,
            Some(v) => {
                self.fail(Diag::new(col, format!("{what} {v} out of range ({lo}..{hi})")));
                0
            }
            None => 0,
        }
    }

    fn n(&mut self, e: &Expr, col: usize) {
        let v = self.ranged(e, col, -128, 255, "byte value");
        self.out.push(v as u8);
    }

    fn nn(&mut self, e: &Expr, col: usize) {
        let v = self.ranged(e, col, -32768, 65535, "word value");
        self.out.extend_from_slice(&(v as u16).to_le_bytes());
    }

    fn disp(&mut self, d: Option<(&Expr, usize)>) {
        let v = match d {
            Some((e, col)) => self.ranged(e, col, -128, 127, "index offset"),
            None => 0,
        };
        self.out.push(v as u8);
    }

    /// Relative jump displacement for a 2-byte instruction at `here`.
    fn rel(&mut self, e: &Expr, col: usize) {
        let target = self.ranged(e, col, -32768, 65535, "jump target");
        let mut d = 0;
        if self.verr.is_none() {
            let off = (target - (self.here + 2)).rem_euclid(0x10000) as u16 as i16;
            if (-128..=127).contains(&off) {
                d = off;
            } else {
                self.fail(Diag::new(
                    col,
                    format!("relative jump out of range: target is {off} bytes away (allowed -128..127)"),
                ));
            }
        }
        self.out.push(d as u8);
    }

    /// prefix, opcode, displacement for an (IX+d) operand.
    fn with_r8(&mut self, r: R8, opcode: u8) {
        if let Some(p) = r.prefix {
            self.out.push(p);
        }
        self.out.push(opcode);
        if let R8Kind::Indexed = r.kind {
            self.disp(r.disp);
        }
    }
}

fn op_list(ops: &[Operand]) -> String {
    ops.iter().map(|o| o.text.as_str()).collect::<Vec<_>>().join(",")
}

/// Encode an instruction at address `here`. `mnem` is upper case,
/// `spelled` as written (for messages).
pub(crate) fn encode(
    mnem: &str,
    spelled: &str,
    ops: &[Operand],
    col: usize,
    scope: &dyn Scope,
    here: i64,
) -> Result<Encoded, Diag> {
    let mut e = Enc { scope, here, out: Vec::with_capacity(4), verr: None };
    let invalid = || {
        let at = ops.first().map_or(col, |o| o.col);
        if ops.is_empty() {
            Diag::new(col, format!("{spelled} needs operands"))
        } else {
            Diag::new(at, format!("{spelled} {} is not a Z80 instruction", op_list(ops)))
        }
    };
    if let Some(bytes) = fixed(mnem) {
        if let Some(op) = ops.first() {
            return Err(Diag::new(op.col, format!("{spelled} takes no operands")));
        }
        e.b(bytes);
        return Ok((e.out, None));
    }
    let ok = match mnem {
        "LD" => ld(&mut e, ops),
        "PUSH" | "POP" => {
            let base = if mnem == "PUSH" { 0xC5 } else { 0xC1 };
            !ops.is_empty()
                && ops.iter().all(|op| {
                    let (pre, p) = match op.kind {
                        Opk::Reg(Reg::Bc) => (None, 0),
                        Opk::Reg(Reg::De) => (None, 1),
                        Opk::Reg(Reg::Hl) => (None, 2),
                        Opk::Reg(Reg::Af) => (None, 3),
                        Opk::Reg(r @ (Reg::Ix | Reg::Iy)) => (Some(prefix_of(r)), 2),
                        _ => return false,
                    };
                    e.b(pre.as_slice());
                    e.b(&[base | p << 4]);
                    true
                })
        }
        "EX" => match ops {
            [a, b] if is(a, Reg::Af) && (is(b, Reg::AfAlt) || is(b, Reg::Af)) => {
                e.b(&[0x08]);
                true
            }
            [a, b] if (is(a, Reg::De) && is(b, Reg::Hl)) || (is(a, Reg::Hl) && is(b, Reg::De)) => {
                e.b(&[0xEB]);
                true
            }
            [a, b] => {
                let (sp, other) = if matches!(a.kind, Opk::Ind(Reg::Sp)) { (a, b) } else { (b, a) };
                match (&sp.kind, &other.kind) {
                    (Opk::Ind(Reg::Sp), Opk::Reg(Reg::Hl)) => {
                        e.b(&[0xE3]);
                        true
                    }
                    (Opk::Ind(Reg::Sp), Opk::Reg(r @ (Reg::Ix | Reg::Iy))) => {
                        e.b(&[prefix_of(*r), 0xE3]);
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        },
        "ADD" | "ADC" | "SBC" if ops.len() == 2 && rp(&ops[0]).is_some() => {
            let (dst, src) = (rp(&ops[0]).unwrap(), rp(&ops[1]));
            match (mnem, dst, src) {
                // ADD HL,rr / ADD IX,rr (the HL slot of rr must be the same register)
                ("ADD", (dpre, 2), Some((spre, p))) if p != 2 || spre == dpre => {
                    e.b(dpre.as_slice());
                    e.b(&[0x09 | p << 4]);
                    true
                }
                ("ADC" | "SBC", (None, 2), Some((None, p))) => {
                    e.b(&[0xED, if mnem == "ADC" { 0x4A } else { 0x42 } | p << 4]);
                    true
                }
                _ => false,
            }
        }
        "ADD" | "ADC" | "SUB" | "SBC" | "AND" | "XOR" | "OR" | "CP" => {
            let y =
                ["ADD", "ADC", "SUB", "SBC", "AND", "XOR", "OR", "CP"].iter().position(|m| *m == mnem).unwrap() as u8;
            let src = match ops {
                [s] => Some(s),
                [a, s] if is(a, Reg::A) => Some(s),
                _ => None,
            };
            match src {
                Some(s) => {
                    if let Some(r) = r8(s) {
                        e.with_r8(r, 0x80 | y << 3 | r.code);
                        true
                    } else if let Some(v) = imm(s) {
                        e.b(&[0xC6 | y << 3]);
                        e.n(v, s.col);
                        true
                    } else {
                        false
                    }
                }
                None => false,
            }
        }
        "INC" | "DEC" => match ops {
            [op] => {
                let dec = mnem == "DEC";
                if let Some(r) = r8(op) {
                    e.with_r8(r, if dec { 0x05 } else { 0x04 } | r.code << 3);
                    true
                } else if let Some((pre, p)) = rp(op) {
                    e.b(pre.as_slice());
                    e.b(&[if dec { 0x0B } else { 0x03 } | p << 4]);
                    true
                } else {
                    false
                }
            }
            _ => false,
        },
        "RLC" | "RRC" | "RL" | "RR" | "SLA" | "SRA" | "SLL" | "SRL" => {
            let y =
                ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SLL", "SRL"].iter().position(|m| *m == mnem).unwrap() as u8;
            cb_op(&mut e, y << 3, ops)
        }
        "BIT" | "RES" | "SET" => match ops {
            [b, rest @ ..] if !rest.is_empty() && (mnem != "BIT" || rest.len() == 1) => match imm(b) {
                Some(bx) => {
                    let bit = e.ranged(bx, b.col, 0, 7, "bit number") as u8;
                    let group = match mnem {
                        "BIT" => 0x40,
                        "RES" => 0x80,
                        _ => 0xC0,
                    };
                    cb_op(&mut e, group | bit << 3, rest)
                }
                None => false,
            },
            _ => false,
        },
        "JP" => match ops {
            [op] => match &op.kind {
                Opk::Ind(Reg::Hl) | Opk::Reg(Reg::Hl) => {
                    e.b(&[0xE9]);
                    true
                }
                Opk::Idx(r, None) | Opk::Reg(r @ (Reg::Ix | Reg::Iy)) => {
                    e.b(&[prefix_of(*r), 0xE9]);
                    true
                }
                Opk::Imm(v) => {
                    e.b(&[0xC3]);
                    e.nn(v, op.col);
                    true
                }
                _ => false,
            },
            [c, op] => match (cond(c), imm(op)) {
                (Some(cc), Some(v)) => {
                    e.b(&[0xC2 | cc << 3]);
                    e.nn(v, op.col);
                    true
                }
                _ => false,
            },
            _ => false,
        },
        "CALL" => match ops {
            [op] => match imm(op) {
                Some(v) => {
                    e.b(&[0xCD]);
                    e.nn(v, op.col);
                    true
                }
                None => false,
            },
            [c, op] => match (cond(c), imm(op)) {
                (Some(cc), Some(v)) => {
                    e.b(&[0xC4 | cc << 3]);
                    e.nn(v, op.col);
                    true
                }
                _ => false,
            },
            _ => false,
        },
        "JR" | "DJNZ" => {
            let (opcode, target) = match (mnem, ops) {
                ("JR", [op]) => (Some(0x18), Some(op)),
                ("DJNZ", [op]) => (Some(0x10), Some(op)),
                ("JR", [c, op]) => (cond(c).filter(|&cc| cc < 4).map(|cc| 0x20 | cc << 3), Some(op)),
                _ => (None, None),
            };
            match (opcode, target.and_then(|t| imm(t).map(|v| (v, t.col)))) {
                (Some(o), Some((v, c))) => {
                    e.b(&[o]);
                    e.rel(v, c);
                    true
                }
                _ => false,
            }
        }
        "RET" => match ops {
            [] => {
                e.b(&[0xC9]);
                true
            }
            [c] => match cond(c) {
                Some(cc) => {
                    e.b(&[0xC0 | cc << 3]);
                    true
                }
                None => false,
            },
            _ => false,
        },
        "RST" => match ops {
            [op] => match imm(op) {
                Some(v) => {
                    let t = match e.value(v) {
                        Some(t @ 0..=7) => t << 3,
                        Some(t) if t & !0x38 == 0 => t,
                        Some(t) => {
                            e.fail(Diag::new(
                                op.col,
                                format!("RST {t}: the target must be 0-38h in steps of 8 (or 0-7)"),
                            ));
                            0
                        }
                        None => 0,
                    };
                    e.b(&[0xC7 | t as u8]);
                    true
                }
                None => false,
            },
            _ => false,
        },
        "IM" => match ops {
            [op] => match imm(op) {
                Some(v) => {
                    let m = e.ranged(v, op.col, 0, 2, "interrupt mode");
                    e.b(&[0xED, [0x46, 0x56, 0x5E][m as usize]]);
                    true
                }
                None => false,
            },
            _ => false,
        },
        "IN" => match ops {
            [p] if matches!(p.kind, Opk::Ind(Reg::C)) => {
                e.b(&[0xED, 0x70]);
                true
            }
            [r, p] => match (&r.kind, &p.kind) {
                (Opk::Reg(Reg::A), Opk::Mem(v)) => {
                    e.b(&[0xDB]);
                    e.n(v, p.col);
                    true
                }
                (Opk::Reg(Reg::F), Opk::Ind(Reg::C)) => {
                    e.b(&[0xED, 0x70]);
                    true
                }
                (_, Opk::Ind(Reg::C)) => match r8(r) {
                    Some(R8 { kind: R8Kind::Plain, code, .. }) => {
                        e.b(&[0xED, 0x40 | code << 3]);
                        true
                    }
                    _ => false,
                },
                _ => false,
            },
            _ => false,
        },
        "OUT" => match ops {
            [p, r] => match (&p.kind, &r.kind) {
                (Opk::Mem(v), Opk::Reg(Reg::A)) => {
                    e.b(&[0xD3]);
                    e.n(v, p.col);
                    true
                }
                (Opk::Ind(Reg::C), Opk::Imm(v)) => {
                    if let Some(x) = e.value(v)
                        && x != 0
                    {
                        e.fail(Diag::new(r.col, "only OUT (C),0 exists with a number"));
                    }
                    e.b(&[0xED, 0x71]);
                    true
                }
                (Opk::Ind(Reg::C), _) => match r8(r) {
                    Some(R8 { kind: R8Kind::Plain, code, .. }) => {
                        e.b(&[0xED, 0x41 | code << 3]);
                        true
                    }
                    _ => false,
                },
                _ => false,
            },
            _ => false,
        },
        _ => return Err(Diag::new(col, format!("unknown instruction '{mnem}'"))),
    };
    if !ok {
        return Err(invalid());
    }
    Ok((e.out, e.verr))
}

/// CB-prefixed operation `base` (rotate: y<<3; BIT/RES/SET: group|b<<3) on
/// `r`, `(HL)`, `(IX+d)`, or `(IX+d),r` / `r,(IX+d)` (undocumented copy).
fn cb_op(e: &mut Enc, base: u8, ops: &[Operand]) -> bool {
    let is_bit = base & 0xC0 == 0x40;
    match ops {
        [op] => match r8(op) {
            Some(r @ R8 { kind: R8Kind::Plain | R8Kind::MemHl, .. }) => {
                e.b(&[0xCB, base | r.code]);
                true
            }
            Some(r @ R8 { kind: R8Kind::Indexed, .. }) => {
                e.b(&[r.prefix.unwrap(), 0xCB]);
                e.disp(r.disp);
                e.b(&[base | 6]);
                true
            }
            _ => false,
        },
        [a, b] if !is_bit => {
            let (m, r) = match (r8(a), r8(b)) {
                (Some(m @ R8 { kind: R8Kind::Indexed, .. }), Some(r @ R8 { kind: R8Kind::Plain, .. })) => (m, r),
                (Some(r @ R8 { kind: R8Kind::Plain, .. }), Some(m @ R8 { kind: R8Kind::Indexed, .. })) => (m, r),
                _ => return false,
            };
            e.b(&[m.prefix.unwrap(), 0xCB]);
            e.disp(m.disp);
            e.b(&[base | r.code]);
            true
        }
        _ => false,
    }
}

fn ld(e: &mut Enc, ops: &[Operand]) -> bool {
    let [d, s] = ops else { return false };
    match (&d.kind, &s.kind) {
        (Opk::Reg(Reg::A), Opk::Ind(Reg::Bc)) => e.b(&[0x0A]),
        (Opk::Reg(Reg::A), Opk::Ind(Reg::De)) => e.b(&[0x1A]),
        (Opk::Ind(Reg::Bc), Opk::Reg(Reg::A)) => e.b(&[0x02]),
        (Opk::Ind(Reg::De), Opk::Reg(Reg::A)) => e.b(&[0x12]),
        (Opk::Reg(Reg::A), Opk::Mem(v)) => {
            e.b(&[0x3A]);
            e.nn(v, s.col);
        }
        (Opk::Mem(v), Opk::Reg(Reg::A)) => {
            e.b(&[0x32]);
            e.nn(v, d.col);
        }
        (Opk::Reg(Reg::A), Opk::Reg(Reg::I)) => e.b(&[0xED, 0x57]),
        (Opk::Reg(Reg::A), Opk::Reg(Reg::R)) => e.b(&[0xED, 0x5F]),
        (Opk::Reg(Reg::I), Opk::Reg(Reg::A)) => e.b(&[0xED, 0x47]),
        (Opk::Reg(Reg::R), Opk::Reg(Reg::A)) => e.b(&[0xED, 0x4F]),
        (Opk::Reg(Reg::Sp), Opk::Reg(r @ (Reg::Hl | Reg::Ix | Reg::Iy))) => {
            if *r != Reg::Hl {
                e.b(&[prefix_of(*r)]);
            }
            e.b(&[0xF9]);
        }
        (_, Opk::Imm(v)) if rp(d).is_some() => {
            let (pre, p) = rp(d).unwrap();
            e.b(pre.as_slice());
            e.b(&[0x01 | p << 4]);
            e.nn(v, s.col);
        }
        (_, Opk::Mem(v)) if rp(d).is_some() => {
            match rp(d).unwrap() {
                (pre, 2) => {
                    e.b(pre.as_slice());
                    e.b(&[0x2A]);
                }
                (_, p) => e.b(&[0xED, 0x4B | p << 4]),
            }
            e.nn(v, s.col);
        }
        (Opk::Mem(v), _) if rp(s).is_some() => {
            match rp(s).unwrap() {
                (pre, 2) => {
                    e.b(pre.as_slice());
                    e.b(&[0x22]);
                }
                (_, p) => e.b(&[0xED, 0x43 | p << 4]),
            }
            e.nn(v, d.col);
        }
        _ => {
            let Some(dr) = r8(d) else { return false };
            if let Opk::Imm(v) = &s.kind {
                e.with_r8(dr, 0x06 | dr.code << 3);
                e.n(v, s.col);
                return true;
            }
            let Some(sr) = r8(s) else { return false };
            use R8Kind::*;
            let r = match (dr.kind, sr.kind) {
                (MemHl | Indexed, MemHl | Indexed) => return false,
                (Indexed, Plain) => dr,
                (Plain, Indexed) => sr,
                (Indexed, _) | (_, Indexed) => return false,
                (Half, Half) if dr.prefix != sr.prefix => return false,
                (Half, Half) => dr,
                // With an index prefix H and L mean IXH/IXL: LD IXH,H is impossible.
                (Half, Plain) if sr.code == 4 || sr.code == 5 => return false,
                (Plain, Half) if dr.code == 4 || dr.code == 5 => return false,
                (Half, Plain) => dr,
                (Plain, Half) => sr,
                (Half, MemHl) | (MemHl, Half) => return false,
                _ => dr,
            };
            e.with_r8(r, 0x40 | dr.code << 3 | sr.code);
        }
    }
    true
}

/// Instructions without operands.
fn fixed(m: &str) -> Option<&'static [u8]> {
    Some(match m {
        "NOP" => &[0x00],
        "RLCA" => &[0x07],
        "RRCA" => &[0x0F],
        "RLA" => &[0x17],
        "RRA" => &[0x1F],
        "DAA" => &[0x27],
        "CPL" => &[0x2F],
        "SCF" => &[0x37],
        "CCF" => &[0x3F],
        "HALT" => &[0x76],
        "EXX" => &[0xD9],
        "DI" => &[0xF3],
        "EI" => &[0xFB],
        "NEG" => &[0xED, 0x44],
        "RETN" => &[0xED, 0x45],
        "RETI" => &[0xED, 0x4D],
        "RRD" => &[0xED, 0x67],
        "RLD" => &[0xED, 0x6F],
        "LDI" => &[0xED, 0xA0],
        "CPI" => &[0xED, 0xA1],
        "INI" => &[0xED, 0xA2],
        "OUTI" => &[0xED, 0xA3],
        "LDD" => &[0xED, 0xA8],
        "CPD" => &[0xED, 0xA9],
        "IND" => &[0xED, 0xAA],
        "OUTD" => &[0xED, 0xAB],
        "LDIR" => &[0xED, 0xB0],
        "CPIR" => &[0xED, 0xB1],
        "INIR" => &[0xED, 0xB2],
        "OTIR" => &[0xED, 0xB3],
        "LDDR" => &[0xED, 0xB8],
        "CPDR" => &[0xED, 0xB9],
        "INDR" => &[0xED, 0xBA],
        "OTDR" => &[0xED, 0xBB],
        _ => return None,
    })
}
