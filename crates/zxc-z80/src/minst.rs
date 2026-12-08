//! The backend's machine instructions: real Z80 instructions with
//! symbolic operands, printed as z80-asm text, with the exact size and
//! T-states of each (uncontended). The cost table is checked against the
//! Z80 core and z80-asm in `tests/cost_table.rs`.

use std::fmt;

/// 8-bit registers the backend uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum R8 {
    A,
    B,
    C,
    D,
    E,
    H,
    L,
    Ixh,
    Ixl,
    Iyh,
    Iyl,
}

impl R8 {
    pub const GP: [R8; 7] = [R8::A, R8::B, R8::C, R8::D, R8::E, R8::H, R8::L];
    pub fn name(self) -> &'static str {
        match self {
            R8::A => "a",
            R8::B => "b",
            R8::C => "c",
            R8::D => "d",
            R8::E => "e",
            R8::H => "h",
            R8::L => "l",
            R8::Ixh => "ixh",
            R8::Ixl => "ixl",
            R8::Iyh => "iyh",
            R8::Iyl => "iyl",
        }
    }
    /// Index among the 7 general registers.
    pub fn idx(self) -> usize {
        match self {
            R8::A => 0,
            R8::B => 1,
            R8::C => 2,
            R8::D => 3,
            R8::E => 4,
            R8::H => 5,
            R8::L => 6,
            _ => 7,
        }
    }
    pub fn is_index_half(self) -> bool {
        matches!(self, R8::Ixh | R8::Ixl | R8::Iyh | R8::Iyl)
    }
    pub fn parse(s: &str) -> Option<R8> {
        Some(match s.to_ascii_uppercase().as_str() {
            "A" => R8::A,
            "B" => R8::B,
            "C" => R8::C,
            "D" => R8::D,
            "E" => R8::E,
            "H" => R8::H,
            "L" => R8::L,
            "IXH" => R8::Ixh,
            "IXL" => R8::Ixl,
            "IYH" => R8::Iyh,
            "IYL" => R8::Iyl,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum R16 {
    BC,
    DE,
    HL,
    SP,
    AF,
    IX,
    IY,
}

impl R16 {
    pub fn name(self) -> &'static str {
        match self {
            R16::BC => "bc",
            R16::DE => "de",
            R16::HL => "hl",
            R16::SP => "sp",
            R16::AF => "af",
            R16::IX => "ix",
            R16::IY => "iy",
        }
    }
    /// (high, low) halves for BC, DE, HL.
    pub fn halves(self) -> (R8, R8) {
        match self {
            R16::BC => (R8::B, R8::C),
            R16::DE => (R8::D, R8::E),
            R16::HL => (R8::H, R8::L),
            R16::IX => (R8::Ixh, R8::Ixl),
            R16::IY => (R8::Iyh, R8::Iyl),
            _ => panic!("no halves for {self:?}"),
        }
    }
    pub fn is_index(self) -> bool {
        matches!(self, R16::IX | R16::IY)
    }
    pub fn parse(s: &str) -> Option<R16> {
        Some(match s.to_ascii_uppercase().as_str() {
            "BC" => R16::BC,
            "DE" => R16::DE,
            "HL" => R16::HL,
            "SP" => R16::SP,
            "AF" => R16::AF,
            "IX" => R16::IX,
            "IY" => R16::IY,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cc {
    Nz,
    Z,
    Nc,
    C,
    Po,
    Pe,
    P,
    M,
}

impl Cc {
    pub fn name(self) -> &'static str {
        match self {
            Cc::Nz => "nz",
            Cc::Z => "z",
            Cc::Nc => "nc",
            Cc::C => "c",
            Cc::Po => "po",
            Cc::Pe => "pe",
            Cc::P => "p",
            Cc::M => "m",
        }
    }
    pub fn inverse(self) -> Cc {
        match self {
            Cc::Nz => Cc::Z,
            Cc::Z => Cc::Nz,
            Cc::Nc => Cc::C,
            Cc::C => Cc::Nc,
            Cc::Po => Cc::Pe,
            Cc::Pe => Cc::Po,
            Cc::P => Cc::M,
            Cc::M => Cc::P,
        }
    }
    /// JR supports only NZ, Z, NC, C.
    pub fn jr_ok(self) -> bool {
        matches!(self, Cc::Nz | Cc::Z | Cc::Nc | Cc::C)
    }
}

/// A symbolic number: `sym + off`, or just `off`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Imm {
    pub sym: Option<String>,
    pub off: i32,
}

impl Imm {
    pub fn num(n: i32) -> Imm {
        Imm { sym: None, off: n }
    }
    pub fn sym(s: &str, off: i32) -> Imm {
        Imm { sym: Some(s.to_string()), off }
    }
    pub fn as_num(&self) -> Option<i32> {
        if self.sym.is_none() { Some(self.off) } else { None }
    }
}

impl fmt::Display for Imm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.sym {
            None => write!(f, "{}", self.off),
            Some(s) if self.off == 0 => f.write_str(s),
            Some(s) if self.off > 0 => write!(f, "{s}+{}", self.off),
            Some(s) => write!(f, "{s}-{}", -(self.off as i64)),
        }
    }
}

/// An operand.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    R(R8),
    RR(R16),
    /// `af'` (EX AF,AF').
    AfAlt,
    Imm(Imm),
    /// `(nn)`.
    Mem(Imm),
    /// `(bc)`, `(de)`, `(hl)`, `(sp)`.
    Ind(R16),
    /// `(ix+d)`, `(iy+d)`.
    Idx(R16, i16),
    Cond(Cc),
    /// `(c)` for IN/OUT.
    PortC,
    /// `(n)` for IN A,(n) / OUT (n),A.
    Port(u8),
    /// A label (jump target).
    Label(String),
}

impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Op::R(r) => f.write_str(r.name()),
            Op::RR(r) => f.write_str(r.name()),
            Op::AfAlt => f.write_str("af'"),
            Op::Imm(i) => write!(f, "{i}"),
            Op::Mem(i) => write!(f, "({i})"),
            Op::Ind(r) => write!(f, "({})", r.name()),
            Op::Idx(r, d) => {
                if *d >= 0 {
                    write!(f, "({}+{d})", r.name())
                } else {
                    write!(f, "({}-{})", r.name(), -d)
                }
            }
            Op::Cond(c) => f.write_str(c.name()),
            Op::PortC => f.write_str("(c)"),
            Op::Port(n) => write!(f, "({n})"),
            Op::Label(l) => f.write_str(l),
        }
    }
}

/// Mnemonics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mn {
    Ld,
    Push,
    Pop,
    Ex,
    Exx,
    Add,
    Adc,
    Sub,
    Sbc,
    And,
    Or,
    Xor,
    Cp,
    Inc,
    Dec,
    Neg,
    Cpl,
    Scf,
    Ccf,
    Rlca,
    Rla,
    Rrca,
    Rra,
    Rlc,
    Rl,
    Rrc,
    Rr,
    Sla,
    Sra,
    Srl,
    Bit,
    Set,
    Res,
    Jp,
    Jr,
    Djnz,
    Call,
    Ret,
    Ldir,
    Lddr,
    Ldi,
    Halt,
    Di,
    Ei,
    Nop,
    In,
    Out,
}

impl Mn {
    pub fn name(self) -> &'static str {
        match self {
            Mn::Ld => "ld",
            Mn::Push => "push",
            Mn::Pop => "pop",
            Mn::Ex => "ex",
            Mn::Exx => "exx",
            Mn::Add => "add",
            Mn::Adc => "adc",
            Mn::Sub => "sub",
            Mn::Sbc => "sbc",
            Mn::And => "and",
            Mn::Or => "or",
            Mn::Xor => "xor",
            Mn::Cp => "cp",
            Mn::Inc => "inc",
            Mn::Dec => "dec",
            Mn::Neg => "neg",
            Mn::Cpl => "cpl",
            Mn::Scf => "scf",
            Mn::Ccf => "ccf",
            Mn::Rlca => "rlca",
            Mn::Rla => "rla",
            Mn::Rrca => "rrca",
            Mn::Rra => "rra",
            Mn::Rlc => "rlc",
            Mn::Rl => "rl",
            Mn::Rrc => "rrc",
            Mn::Rr => "rr",
            Mn::Sla => "sla",
            Mn::Sra => "sra",
            Mn::Srl => "srl",
            Mn::Bit => "bit",
            Mn::Set => "set",
            Mn::Res => "res",
            Mn::Jp => "jp",
            Mn::Jr => "jr",
            Mn::Djnz => "djnz",
            Mn::Call => "call",
            Mn::Ret => "ret",
            Mn::Ldir => "ldir",
            Mn::Lddr => "lddr",
            Mn::Ldi => "ldi",
            Mn::Halt => "halt",
            Mn::Di => "di",
            Mn::Ei => "ei",
            Mn::Nop => "nop",
            Mn::In => "in",
            Mn::Out => "out",
        }
    }
}

/// One machine instruction.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MInst {
    pub mn: Mn,
    pub ops: Vec<Op>,
}

impl fmt::Display for MInst {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.mn.name())?;
        for (i, o) in self.ops.iter().enumerate() {
            f.write_str(if i == 0 { " " } else { "," })?;
            write!(f, "{o}")?;
        }
        Ok(())
    }
}

/// Size and timing of an instruction. Conditional jumps, calls and returns
/// and DJNZ have a taken and a not-taken time; LDIR/LDDR give the time per
/// repeated byte (`t`) and for the last byte (`t_not`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub bytes: u8,
    pub t: u16,
    pub t_not: u16,
}

impl Cost {
    const fn new(bytes: u8, t: u16) -> Cost {
        Cost { bytes, t, t_not: t }
    }
    const fn branch(bytes: u8, t: u16, t_not: u16) -> Cost {
        Cost { bytes, t, t_not }
    }
}

fn is_ix(o: &Op) -> bool {
    match o {
        Op::RR(r) => r.is_index(),
        Op::R(r) => r.is_index_half(),
        Op::Idx(..) => true,
        _ => false,
    }
}

impl MInst {
    pub fn new(mn: Mn, ops: Vec<Op>) -> MInst {
        MInst { mn, ops }
    }

    /// The exact size and T-states (uncontended). Panics on a form the
    /// backend never emits (a bug).
    pub fn cost(&self) -> Cost {
        self.try_cost().unwrap_or_else(|| panic!("no cost for '{self}'"))
    }

    /// Parse one instruction of hand-written assembler (operands: registers,
    /// `(hl)`, `(ix+d)`, `(nn)`, numbers, `symbol[+-n]`, conditions,
    /// labels). `None` for anything else, or a form without a known cost.
    pub fn parse(text: &str) -> Option<MInst> {
        let t = text.trim();
        let (m, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        let m = m.to_ascii_lowercase();
        const ALL: [Mn; 46] = [
            Mn::Ld, Mn::Push, Mn::Pop, Mn::Ex, Mn::Exx, Mn::Add, Mn::Adc, Mn::Sub, Mn::Sbc, Mn::And, Mn::Or, Mn::Xor,
            Mn::Cp, Mn::Inc, Mn::Dec, Mn::Neg, Mn::Cpl, Mn::Scf, Mn::Ccf, Mn::Rlca, Mn::Rla, Mn::Rrca, Mn::Rra, Mn::Rlc,
            Mn::Rl, Mn::Rrc, Mn::Rr, Mn::Sla, Mn::Sra, Mn::Srl, Mn::Bit, Mn::Set, Mn::Res, Mn::Jp, Mn::Jr, Mn::Djnz,
            Mn::Call, Mn::Ret, Mn::Ldir, Mn::Lddr, Mn::Ldi, Mn::Halt, Mn::Di, Mn::Ei, Mn::Nop, Mn::In,
        ];
        let mn = ALL.into_iter().chain([Mn::Out]).find(|x| x.name() == m)?;
        let raw: Vec<&str> = if rest.trim().is_empty() { Vec::new() } else { rest.split(',').map(str::trim).collect() };
        let branch = matches!(mn, Mn::Jp | Mn::Jr | Mn::Call | Mn::Ret);
        let mut ops = Vec::new();
        for (k, o) in raw.iter().enumerate() {
            let lo = o.to_ascii_lowercase();
            let cond = branch && (k == 0 && (raw.len() == 2 || mn == Mn::Ret));
            let op = if cond {
                let c = [Cc::Nz, Cc::Z, Cc::Nc, Cc::C, Cc::Po, Cc::Pe, Cc::P, Cc::M].into_iter().find(|c| c.name() == lo)?;
                Op::Cond(c)
            } else if lo == "af'" {
                Op::AfAlt
            } else if let Some(r) = R8::parse(&lo) {
                Op::R(r)
            } else if let Some(r) = R16::parse(&lo) {
                Op::RR(r)
            } else if let Some(inner) = lo.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
                let inner = inner.trim();
                if inner == "c" {
                    Op::PortC
                } else if let Some(r) = R16::parse(inner) {
                    Op::Ind(r)
                } else if let Some(r) = ["ix", "iy"].iter().find(|r| inner.starts_with(**r)) {
                    let d = inner[2..].replace(' ', "");
                    let d: i16 = if d.is_empty() { 0 } else { d.strip_prefix('+').unwrap_or(&d).parse().ok()? };
                    Op::Idx(R16::parse(r)?, d)
                } else if matches!(mn, Mn::In | Mn::Out) {
                    Op::Port(number(inner)? as u8)
                } else {
                    Op::Mem(imm_expr(&o.trim()[1..o.trim().len() - 1])?)
                }
            } else if matches!(mn, Mn::Jp | Mn::Jr | Mn::Djnz | Mn::Call) && (o.starts_with('.') || imm(o).is_some_and(|i| i.sym.is_some())) {
                Op::Label(o.to_string())
            } else {
                Op::Imm(imm_expr(o)?)
            };
            ops.push(op);
        }
        let i = MInst { mn, ops };
        i.try_cost()?;
        Some(i)
    }

    /// [`MInst::cost`], or `None` for a form without one.
    pub fn try_cost(&self) -> Option<Cost> {
        use Op::*;
        let o = &self.ops;
        let pre = o.iter().any(is_ix) as u8; // DD/FD prefix
        let p4 = pre as u16 * 4;
        let r8 = |x: &Op| matches!(x, R(_));
        Some(match (self.mn, o.as_slice()) {
            // 8-bit loads
            (Mn::Ld, [R(_), R(_)]) => Cost::new(1 + pre, 4 + p4),
            (Mn::Ld, [R(_), Imm(_)]) => Cost::new(2 + pre, 7 + p4),
            (Mn::Ld, [R(_), Ind(R16::HL)]) | (Mn::Ld, [Ind(R16::HL), R(_)]) => Cost::new(1, 7),
            (Mn::Ld, [R(R8::A), Ind(_)]) | (Mn::Ld, [Ind(_), R(R8::A)]) => Cost::new(1, 7),
            (Mn::Ld, [Ind(R16::HL), Imm(_)]) => Cost::new(2, 10),
            (Mn::Ld, [R(_), Idx(..)]) | (Mn::Ld, [Idx(..), R(_)]) => Cost::new(3, 19),
            (Mn::Ld, [Idx(..), Imm(_)]) => Cost::new(4, 19),
            (Mn::Ld, [R(R8::A), Mem(_)]) | (Mn::Ld, [Mem(_), R(R8::A)]) => Cost::new(3, 13),
            // 16-bit loads
            (Mn::Ld, [RR(r), Imm(_)]) => Cost::new(if r.is_index() { 4 } else { 3 }, if r.is_index() { 14 } else { 10 }),
            (Mn::Ld, [RR(R16::HL), Mem(_)]) | (Mn::Ld, [Mem(_), RR(R16::HL)]) => Cost::new(3, 16),
            (Mn::Ld, [RR(_), Mem(_)]) | (Mn::Ld, [Mem(_), RR(_)]) => Cost::new(4, 20),
            (Mn::Ld, [RR(R16::SP), RR(r)]) => Cost::new(if r.is_index() { 2 } else { 1 }, if r.is_index() { 10 } else { 6 }),
            (Mn::Push, [RR(r)]) => Cost::new(if r.is_index() { 2 } else { 1 }, if r.is_index() { 15 } else { 11 }),
            (Mn::Pop, [RR(r)]) => Cost::new(if r.is_index() { 2 } else { 1 }, if r.is_index() { 14 } else { 10 }),
            (Mn::Ex, [RR(R16::DE), RR(R16::HL)]) => Cost::new(1, 4),
            (Mn::Ex, [RR(R16::AF), AfAlt]) => Cost::new(1, 4),
            (Mn::Ex, [Ind(R16::SP), RR(r)]) => Cost::new(if r.is_index() { 2 } else { 1 }, if r.is_index() { 23 } else { 19 }),
            (Mn::Exx, []) => Cost::new(1, 4),
            // 8-bit arithmetic: A op x
            (Mn::Add | Mn::Adc | Mn::Sub | Mn::Sbc | Mn::And | Mn::Or | Mn::Xor | Mn::Cp, ops) if ops.last().is_some_and(|x| !matches!(x, RR(_))) => {
                match ops.last().unwrap() {
                    R(_) => Cost::new(1 + pre, 4 + p4),
                    Imm(_) => Cost::new(2, 7),
                    Ind(R16::HL) => Cost::new(1, 7),
                    Idx(..) => Cost::new(3, 19),
                    x => panic!("no {} with {x}", self.mn.name()),
                }
            }
            // 16-bit arithmetic
            (Mn::Add, [RR(d), RR(_)]) => {
                if d.is_index() {
                    Cost::new(2, 15)
                } else {
                    Cost::new(1, 11)
                }
            }
            (Mn::Adc | Mn::Sbc, [RR(R16::HL), RR(_)]) => Cost::new(2, 15),
            (Mn::Inc | Mn::Dec, [R(_)]) => Cost::new(1 + pre, 4 + p4),
            (Mn::Inc | Mn::Dec, [Ind(R16::HL)]) => Cost::new(1, 11),
            (Mn::Inc | Mn::Dec, [Idx(..)]) => Cost::new(3, 23),
            (Mn::Inc | Mn::Dec, [RR(r)]) => Cost::new(if r.is_index() { 2 } else { 1 }, if r.is_index() { 10 } else { 6 }),
            (Mn::Neg, []) => Cost::new(2, 8),
            (Mn::Cpl | Mn::Scf | Mn::Ccf | Mn::Rlca | Mn::Rla | Mn::Rrca | Mn::Rra | Mn::Nop | Mn::Di | Mn::Ei | Mn::Halt, []) => {
                Cost::new(1, 4)
            }
            (Mn::Rlc | Mn::Rl | Mn::Rrc | Mn::Rr | Mn::Sla | Mn::Sra | Mn::Srl, [x]) if r8(x) => Cost::new(2, 8),
            (Mn::Rlc | Mn::Rl | Mn::Rrc | Mn::Rr | Mn::Sla | Mn::Sra | Mn::Srl, [Ind(R16::HL)]) => Cost::new(2, 15),
            (Mn::Rlc | Mn::Rl | Mn::Rrc | Mn::Rr | Mn::Sla | Mn::Sra | Mn::Srl, [Idx(..)]) => Cost::new(4, 23),
            (Mn::Bit, [Imm(_), R(_)]) => Cost::new(2, 8),
            (Mn::Bit, [Imm(_), Ind(R16::HL)]) => Cost::new(2, 12),
            (Mn::Bit, [Imm(_), Idx(..)]) => Cost::new(4, 20),
            (Mn::Set | Mn::Res, [Imm(_), R(_)]) => Cost::new(2, 8),
            (Mn::Set | Mn::Res, [Imm(_), Ind(R16::HL)]) => Cost::new(2, 15),
            (Mn::Set | Mn::Res, [Imm(_), Idx(..)]) => Cost::new(4, 23),
            // Control flow
            (Mn::Jp, [Label(_) | Imm(_)]) => Cost::new(3, 10),
            (Mn::Jp, [Cond(_), _]) => Cost::branch(3, 10, 10),
            (Mn::Jp, [Ind(R16::HL)]) => Cost::new(1, 4),
            (Mn::Jp, [Ind(_)]) => Cost::new(2, 8),
            (Mn::Jr, [Label(_) | Imm(_)]) => Cost::new(2, 12),
            (Mn::Jr, [Cond(_), _]) => Cost::branch(2, 12, 7),
            (Mn::Djnz, [_]) => Cost::branch(2, 13, 8),
            (Mn::Call, [Label(_) | Imm(_)]) => Cost::new(3, 17),
            (Mn::Call, [Cond(_), _]) => Cost::branch(3, 17, 10),
            (Mn::Ret, []) => Cost::new(1, 10),
            (Mn::Ret, [Cond(_)]) => Cost::branch(1, 11, 5),
            (Mn::Ldir | Mn::Lddr, []) => Cost::branch(2, 21, 16),
            (Mn::Ldi, []) => Cost::new(2, 16),
            (Mn::In, [R(R8::A), Port(_)]) => Cost::new(2, 11),
            (Mn::In, [R(_), PortC]) => Cost::new(2, 12),
            (Mn::Out, [Port(_), R(R8::A)]) => Cost::new(2, 11),
            (Mn::Out, [PortC, R(_)]) => Cost::new(2, 12),
            _ => return None,
        })
    }

    /// Does it end a straight-line run (unconditional jump or return)?
    pub fn is_barrier(&self) -> bool {
        matches!((self.mn, self.ops.as_slice()), (Mn::Jp | Mn::Jr, [_]) | (Mn::Ret, []))
    }

    /// Change of SP in bytes (negative = pushed).
    pub fn sp_delta(&self) -> i16 {
        match self.mn {
            Mn::Push => -2,
            Mn::Pop => 2,
            _ => 0,
        }
    }
}

/// Convenience constructors.
pub mod build {
    use super::*;
    pub fn r(x: R8) -> Op {
        Op::R(x)
    }
    pub fn rr(x: R16) -> Op {
        Op::RR(x)
    }
    pub fn imm(n: i32) -> Op {
        Op::Imm(Imm::num(n))
    }
    pub fn mem(i: Imm) -> Op {
        Op::Mem(i)
    }
    pub fn i(mn: Mn, ops: Vec<Op>) -> MInst {
        MInst::new(mn, ops)
    }
}

/// A number in z80-asm syntax (`12`, `$1F`, `0x1F`, `1Fh`, `%101`).
fn number(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(x) => (true, x),
        None => (false, s),
    };
    let lo = s.to_ascii_lowercase();
    let v = if let Some(h) = lo.strip_prefix('$').or_else(|| lo.strip_prefix("0x")) {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(h) = lo.strip_suffix('h').filter(|h| h.starts_with(|c: char| c.is_ascii_digit())) {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(b) = lo.strip_prefix('%') {
        i64::from_str_radix(b, 2).ok()?
    } else {
        lo.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

/// `number`, `symbol`, `symbol+n` or `symbol-n`.
fn imm(s: &str) -> Option<Imm> {
    let s = s.trim();
    if let Some(n) = number(s) {
        return Some(Imm::num(n as i32));
    }
    let (name, off) = match s.find(['+', '-']) {
        Some(k) => (s[..k].trim(), number(&s[k..].replace([' ', '+'], ""))?),
        None => (s, 0),
    };
    let ok = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
    ok.then(|| Imm::sym(name, off as i32))
}

/// [`imm`], or a constant expression (`TABLE/256`, `A*8+B`) kept as text
/// for the assembler: identifiers and decimal numbers joined by `+ - * /`.
fn imm_expr(s: &str) -> Option<Imm> {
    if let Some(i) = imm(s) {
        return Some(i);
    }
    let s = s.trim();
    let ok = s.chars().all(|c| c.is_ascii_alphanumeric() || "_.+-*/ ".contains(c))
        && s.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && s.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && s.contains(|c: char| c.is_ascii_alphabetic() || c == '_');
    ok.then(|| Imm::sym(&s.replace(' ', ""), 0))
}

#[cfg(test)]
mod parse_tests {
    use super::*;

    #[test]
    fn parses_hand_written_forms() {
        for t in ["ld a,(hl)", "ld (ix+3),a", "jr nz,.loop", "djnz .l", "add hl,de", "ld hl,table+2", "out ($FE),a", "ret", "ret z", "ex af,af'", "in a,(c)", "call foo", "ld (var),hl", "bit 7,h"] {
            let i = MInst::parse(t).unwrap_or_else(|| panic!("{t}"));
            assert_eq!(i.to_string().replace(' ', "").to_ascii_lowercase(), t.replace(' ', "").replace("$fe", "254").replace("$FE", "254"), "{t}");
        }
        assert_eq!(MInst::parse("ld a,TAB/256").unwrap().to_string().replace(' ', ""), "lda,TAB/256");
        assert!(MInst::parse("ld a,(foo+(bar))").is_none());
        assert!(MInst::parse("ld (hl),(hl)").is_none());
    }
}
