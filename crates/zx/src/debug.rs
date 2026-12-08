//! Debugger support: watchpoints, conditional breakpoints, stepping, trace
//! and profiling. Everything here costs nothing until it is switched on.

use z80::Z80;

/// What a watchpoint watches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WatchKind {
    /// Memory read (including opcode fetches).
    Read,
    /// Memory write.
    Write,
    /// Port read: matches when `port & mask == value & mask`.
    In,
    /// Port write.
    Out,
}

/// A watchpoint. For memory, `start..=end` is an address range; for ports,
/// `start` is the port value and `end` the mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Watchpoint {
    pub kind: WatchKind,
    pub start: u16,
    pub end: u16,
}

impl Watchpoint {
    pub fn memory(kind: WatchKind, start: u16, end: u16) -> Watchpoint {
        Watchpoint { kind, start, end }
    }

    /// A port watchpoint: matches ports with `port & mask == value & mask`.
    pub fn port(kind: WatchKind, value: u16, mask: u16) -> Watchpoint {
        Watchpoint { kind, start: value, end: mask }
    }
}

/// Why `run_frame` stopped early (see `Machine::stop_reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// An execution breakpoint (its condition, if any, was true).
    Breakpoint { pc: u16 },
    /// A watchpoint was hit by the instruction at `pc`, which has completed.
    Watch { kind: WatchKind, address: u16, value: u8, pc: u16 },
    /// A step over / step out / run to finished.
    Step { pc: u16 },
}

/// One executed instruction in the trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceEntry {
    pub pc: u16,
    pub af: u16,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    /// T-state in the frame at which the instruction started.
    pub t: u32,
    pub frame: u64,
}

/// Watchpoint bitmaps, kept in the bus so the memory/IO paths can check
/// them cheaply.
#[derive(Clone, Default)]
pub(crate) struct Watches {
    pub any: bool,
    read: Vec<u64>,
    write: Vec<u64>,
    ports: Vec<Watchpoint>,
    /// First hit since the flag was cleared.
    pub hit: Option<(WatchKind, u16, u8)>,
}

impl Watches {
    pub fn set(&mut self, list: &[Watchpoint]) {
        self.read = vec![0; 1024];
        self.write = vec![0; 1024];
        self.ports.clear();
        for w in list {
            match w.kind {
                WatchKind::Read | WatchKind::Write => {
                    let map = if w.kind == WatchKind::Read { &mut self.read } else { &mut self.write };
                    let (a, b) = (w.start.min(w.end), w.start.max(w.end));
                    for addr in a..=b {
                        map[(addr >> 6) as usize] |= 1 << (addr & 63);
                    }
                }
                WatchKind::In | WatchKind::Out => self.ports.push(*w),
            }
        }
        self.any = !list.is_empty();
        if !self.any {
            self.read = Vec::new();
            self.write = Vec::new();
        }
        self.hit = None;
    }

    #[inline]
    pub fn mem(&mut self, kind: WatchKind, addr: u16, value: u8) {
        let map = if kind == WatchKind::Read { &self.read } else { &self.write };
        if !map.is_empty() && map[(addr >> 6) as usize] & (1 << (addr & 63)) != 0 && self.hit.is_none() {
            self.hit = Some((kind, addr, value));
        }
    }

    #[inline]
    pub fn port(&mut self, kind: WatchKind, port: u16, value: u8) {
        if self.hit.is_none()
            && self.ports.iter().any(|w| w.kind == kind && port & w.end == w.start & w.end)
        {
            self.hit = Some((kind, port, value));
        }
    }
}

// ------------------------------------------------------------ expressions

/// A breakpoint condition, e.g. `A == 0 && (HL) > $80`, `BC != DE`,
/// `peek($5C3A) & 1`, `zf && !cf`, `wpeek(SP) == $1234`, `t < 14336`.
///
/// Values: numbers (`42`, `$2A`, `0x2A`, `#2A`, `2Ah`, `%101010`), registers
/// (A F B C D E H L I R, AF BC DE HL IX IY SP PC, IXH IXL IYH IYL, AF' BC'
/// DE' HL', IFF1 IFF2 IM, WZ), flags (`cf nf pf vf hf zf sf`), `t` (T-state
/// in the frame), `frame`, `(expr)` peeks a byte when it stands where a
/// value is expected after an opening parenthesis that holds a register
/// pair... to keep it unambiguous use `peek(x)` / `wpeek(x)`; `(HL)`,
/// `(BC)`, `(DE)`, `(SP)`, `(IX+d)`, `(IY+d)`, `(nn)` are also accepted as
/// byte peeks when the whole parenthesised text starts with a register pair
/// or a number. Operators (C precedence): `! ~ -` unary, `* / %`, `+ -`,
/// `<< >>`, `< <= > >=`, `== !=`, `&`, `^`, `|`, `&&`, `||`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    source: String,
    expr: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Expr {
    Num(i64),
    Reg(Reg),
    Peek(Box<Expr>),
    WPeek(Box<Expr>),
    Unary(char, Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reg {
    A, F, B, C, D, E, H, L, I, R, Af, Bc, De, Hl, Ix, Iy, Sp, Pc, Ixh, Ixl, Iyh, Iyl, Af2, Bc2, De2, Hl2,
    Iff1, Iff2, Im, Wz, Cf, Nf, Pf, Hf, Zf, Sf, T, Frame,
}

/// What a condition can look at.
pub(crate) struct Ctx<'a> {
    pub cpu: &'a Z80,
    pub peek: &'a dyn Fn(u16) -> u8,
    pub t: u32,
    pub frame: u64,
}

impl Condition {
    pub fn parse(text: &str) -> Result<Condition, String> {
        let tokens = lex(text)?;
        let mut p = Parser { t: tokens, i: 0 };
        let expr = p.expr(0)?;
        if p.i != p.t.len() {
            return Err(format!("unexpected '{}'", p.t[p.i]));
        }
        Ok(Condition { source: text.trim().to_string(), expr })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub(crate) fn eval(&self, c: &Ctx) -> bool {
        eval(&self.expr, c) != 0
    }

    /// The condition's value with these registers and memory (`t`: the
    /// T-state in the frame, `frame`: the frame count), as the machine
    /// computes it at a breakpoint.
    pub fn value(&self, cpu: &Z80, peek: &dyn Fn(u16) -> u8, t: u32, frame: u64) -> i64 {
        eval(&self.expr, &Ctx { cpu, peek, t, frame })
    }
}

fn reg_value(r: Reg, c: &Ctx) -> i64 {
    let z = c.cpu;
    let f = z.f();
    (match r {
        Reg::A => z.a() as u64,
        Reg::F => f as u64,
        Reg::B => z.b() as u64,
        Reg::C => z.c() as u64,
        Reg::D => z.d() as u64,
        Reg::E => z.e() as u64,
        Reg::H => z.h() as u64,
        Reg::L => z.l() as u64,
        Reg::I => z.i as u64,
        Reg::R => z.r as u64,
        Reg::Af => z.af as u64,
        Reg::Bc => z.bc as u64,
        Reg::De => z.de as u64,
        Reg::Hl => z.hl as u64,
        Reg::Ix => z.ix as u64,
        Reg::Iy => z.iy as u64,
        Reg::Sp => z.sp as u64,
        Reg::Pc => z.pc as u64,
        Reg::Ixh => (z.ix >> 8) as u64,
        Reg::Ixl => (z.ix & 0xFF) as u64,
        Reg::Iyh => (z.iy >> 8) as u64,
        Reg::Iyl => (z.iy & 0xFF) as u64,
        Reg::Af2 => z.af_alt as u64,
        Reg::Bc2 => z.bc_alt as u64,
        Reg::De2 => z.de_alt as u64,
        Reg::Hl2 => z.hl_alt as u64,
        Reg::Iff1 => z.iff1 as u64,
        Reg::Iff2 => z.iff2 as u64,
        Reg::Im => z.im as u64,
        Reg::Wz => z.wz as u64,
        Reg::Cf => (f & 0x01 != 0) as u64,
        Reg::Nf => (f & 0x02 != 0) as u64,
        Reg::Pf => (f & 0x04 != 0) as u64,
        Reg::Hf => (f & 0x10 != 0) as u64,
        Reg::Zf => (f & 0x40 != 0) as u64,
        Reg::Sf => (f & 0x80 != 0) as u64,
        Reg::T => c.t as u64,
        Reg::Frame => c.frame,
    }) as i64
}

fn eval(e: &Expr, c: &Ctx) -> i64 {
    match e {
        Expr::Num(n) => *n,
        Expr::Reg(r) => reg_value(*r, c),
        Expr::Peek(a) => (c.peek)(eval(a, c) as u16) as i64,
        Expr::WPeek(a) => {
            let a = eval(a, c) as u16;
            (c.peek)(a) as i64 | ((c.peek)(a.wrapping_add(1)) as i64) << 8
        }
        Expr::Unary(op, a) => {
            let v = eval(a, c);
            match op {
                '!' => (v == 0) as i64,
                '~' => !v & 0xFFFF,
                _ => -v,
            }
        }
        Expr::Bin(op, a, b) => {
            let x = eval(a, c);
            if *op == "&&" {
                return (x != 0 && eval(b, c) != 0) as i64;
            }
            if *op == "||" {
                return (x != 0 || eval(b, c) != 0) as i64;
            }
            let y = eval(b, c);
            match *op {
                "*" => x.wrapping_mul(y),
                "/" => if y == 0 { 0 } else { x / y },
                "%" => if y == 0 { 0 } else { x % y },
                "+" => x.wrapping_add(y),
                "-" => x.wrapping_sub(y),
                "<<" => x << (y & 63),
                ">>" => x >> (y & 63),
                "<" => (x < y) as i64,
                "<=" => (x <= y) as i64,
                ">" => (x > y) as i64,
                ">=" => (x >= y) as i64,
                "==" => (x == y) as i64,
                "!=" => (x != y) as i64,
                "&" => x & y,
                "^" => x ^ y,
                "|" => x | y,
                _ => 0,
            }
        }
    }
}

fn lex(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_alphanumeric() || c == '$' || c == '#' || c == '%' && i + 1 < b.len() && "01".contains(b[i + 1]) || c == '_' {
            let start = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_' || b[i] == '\'') {
                i += 1;
            }
            out.push(b[start..i].iter().collect());
            continue;
        }
        let two: String = b[i..(i + 2).min(b.len())].iter().collect();
        if ["&&", "||", "==", "!=", "<=", ">=", "<<", ">>"].contains(&two.as_str()) {
            out.push(two);
            i += 2;
            continue;
        }
        if "+-*/%&|^~!<>()".contains(c) {
            out.push(c.to_string());
            i += 1;
            continue;
        }
        return Err(format!("unexpected character '{c}'"));
    }
    Ok(out)
}

fn number(t: &str) -> Option<i64> {
    let l = t.to_ascii_lowercase();
    let (digits, radix) = if let Some(h) = l.strip_prefix('$').or(l.strip_prefix('#')).or(l.strip_prefix("0x")) {
        (h.to_string(), 16)
    } else if let Some(b) = l.strip_prefix('%').or(l.strip_prefix("0b")) {
        (b.to_string(), 2)
    } else if l.ends_with('h') && l.chars().next()?.is_ascii_digit() {
        (l[..l.len() - 1].to_string(), 16)
    } else {
        (l.clone(), 10)
    };
    if digits.is_empty() {
        return None;
    }
    i64::from_str_radix(&digits, radix).ok()
}

fn register(t: &str) -> Option<Reg> {
    Some(match t.to_ascii_lowercase().as_str() {
        "a" => Reg::A,
        "f" => Reg::F,
        "b" => Reg::B,
        "c" => Reg::C,
        "d" => Reg::D,
        "e" => Reg::E,
        "h" => Reg::H,
        "l" => Reg::L,
        "i" => Reg::I,
        "r" => Reg::R,
        "af" => Reg::Af,
        "bc" => Reg::Bc,
        "de" => Reg::De,
        "hl" => Reg::Hl,
        "ix" => Reg::Ix,
        "iy" => Reg::Iy,
        "sp" => Reg::Sp,
        "pc" => Reg::Pc,
        "ixh" => Reg::Ixh,
        "ixl" => Reg::Ixl,
        "iyh" => Reg::Iyh,
        "iyl" => Reg::Iyl,
        "af'" => Reg::Af2,
        "bc'" => Reg::Bc2,
        "de'" => Reg::De2,
        "hl'" => Reg::Hl2,
        "iff1" => Reg::Iff1,
        "iff2" => Reg::Iff2,
        "im" => Reg::Im,
        "wz" | "memptr" => Reg::Wz,
        "cf" => Reg::Cf,
        "nf" => Reg::Nf,
        "pf" | "vf" => Reg::Pf,
        "hf" => Reg::Hf,
        "zf" => Reg::Zf,
        "sf" => Reg::Sf,
        "t" => Reg::T,
        "frame" => Reg::Frame,
        _ => return None,
    })
}

struct Parser {
    t: Vec<String>,
    i: usize,
}

const LEVELS: [&[&str]; 10] = [
    &["||"],
    &["&&"],
    &["|"],
    &["^"],
    &["&"],
    &["==", "!="],
    &["<", "<=", ">", ">="],
    &["<<", ">>"],
    &["+", "-"],
    &["*", "/", "%"],
];

impl Parser {
    fn peek(&self) -> Option<&str> {
        self.t.get(self.i).map(|s| s.as_str())
    }

    fn expr(&mut self, level: usize) -> Result<Expr, String> {
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut lhs = self.expr(level + 1)?;
        while let Some(op) = self.peek().and_then(|p| LEVELS[level].iter().find(|o| **o == p)) {
            self.i += 1;
            let rhs = self.expr(level + 1)?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some(op @ ("!" | "~" | "-")) => {
                let c = op.chars().next().unwrap();
                self.i += 1;
                Ok(Expr::Unary(c, Box::new(self.unary()?)))
            }
            _ => self.atom(),
        }
    }

    fn atom(&mut self) -> Result<Expr, String> {
        let tok = self.peek().ok_or("expression ends too early")?.to_string();
        self.i += 1;
        if tok == "(" {
            // "(HL)", "(IX+5)", "($5C3A)": a byte from memory, as in
            // assembly; any other parenthesised expression is grouping.
            let memory = self.peek().is_some_and(|t| {
                matches!(register(t), Some(Reg::Bc | Reg::De | Reg::Hl | Reg::Sp | Reg::Ix | Reg::Iy))
                    || (number(t).is_some() && self.t.get(self.i + 1).map(|s| s.as_str()) == Some(")"))
            });
            let inner = self.expr(0)?;
            if self.peek() != Some(")") {
                return Err("missing ')'".into());
            }
            self.i += 1;
            return Ok(if memory { Expr::Peek(Box::new(inner)) } else { inner });
        }
        let lower = tok.to_ascii_lowercase();
        if lower == "peek" || lower == "wpeek" {
            if self.peek() != Some("(") {
                return Err(format!("{lower} needs (address)"));
            }
            self.i += 1;
            let inner = self.expr(0)?;
            if self.peek() != Some(")") {
                return Err("missing ')'".into());
            }
            self.i += 1;
            return Ok(if lower == "peek" { Expr::Peek(Box::new(inner)) } else { Expr::WPeek(Box::new(inner)) });
        }
        if let Some(r) = register(&tok) {
            return Ok(Expr::Reg(r));
        }
        if let Some(n) = number(&tok) {
            return Ok(Expr::Num(n));
        }
        Err(format!("unknown name '{tok}'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(src: &str, cpu: &Z80, mem: &[u8]) -> bool {
        let c = Condition::parse(src).unwrap();
        let peek = |a: u16| mem[a as usize];
        c.eval(&Ctx { cpu, peek: &peek, t: 100, frame: 7 })
    }

    #[test]
    fn conditions() {
        let mut cpu = Z80::new();
        cpu.set_a(0);
        cpu.hl = 0x8000;
        cpu.bc = 0x1234;
        cpu.set_f(0x40);
        let mut mem = vec![0u8; 65536];
        mem[0x8000] = 0x90;
        mem[0x8001] = 0x12;
        assert!(check("A == 0 && (HL) > $80", &cpu, &mem));
        assert!(check("zf && !cf", &cpu, &mem));
        assert!(check("wpeek(HL) == $1290", &cpu, &mem));
        assert!(check("BC == 0x1234 || A", &cpu, &mem));
        assert!(check("(1 + 2) * 3 == 9", &cpu, &mem));
        assert!(check("($8000) == 90h", &cpu, &mem));
        assert!(check("t < 101 && frame == 7", &cpu, &mem));
        assert!(!check("B == %00010010 && C != $34", &cpu, &mem));
        assert!(Condition::parse("A ==").is_err());
        assert!(Condition::parse("Q == 1").is_err());
    }
}
