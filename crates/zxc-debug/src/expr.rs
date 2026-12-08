//! Source-language expressions for the debugger (DESIGN.md section 7):
//! watches, hover values and breakpoint conditions written in the file's
//! language, C (`p->x > 100 && hit`, `grid[3][4]`) or BASIC (`lives = 0 AND
//! x > 10`, `grid(3, 4)`, `name$ = "HERO"`).
//!
//! * [`parse`] reads an expression; [`evaluate`] shows its value with the
//!   registers and memory of a stop (typed, expandable: [`expand`]);
//! * [`compile`] types a condition at a code address, with the variables'
//!   locations there; [`Cond::lower`] then writes it in the emulator's
//!   condition language (`peek`, `wpeek`, registers, integer arithmetic),
//!   so it is tested at full speed in the emulation thread, and
//!   [`Cond::eval`] evaluates it here (the same rules), for the conditions
//!   the emulator cannot test (Float, strings): the debugger tests those
//!   each time the address is hit.
//!
//! Rules. C: 16-bit `int`, the usual arithmetic conversions, results
//! wrap to their type as on the machine. BASIC: integers are compared and
//! computed exactly (no wrapping; conditions rarely overflow). Fixed
//! values compare as 32-bit integers (literals are scaled by 65536);
//! Float compares as the ROM's numbers. Division by zero gives 0. A
//! variable optimised out at the address is an error, never a guess.

use crate::{Addr, DebugInfo, Dim, FrameReg, Location, Regs, Type, TypeId, VarId};

/// Which language's syntax an expression is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    C,
    Basic,
}

impl Syntax {
    /// The syntax of a file's language (asm files take C's).
    pub fn of(lang: crate::Lang) -> Syntax {
        if lang == crate::Lang::Basic { Syntax::Basic } else { Syntax::C }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    /// Logical not (`!`, `NOT`).
    Not,
    /// Bitwise not (`~`, `bNOT`).
    BitNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Mul,
    Div,
    Mod,
    Add,
    Sub,
    Shl,
    Shr,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    BitAnd,
    BitXor,
    BitOr,
    And,
    Or,
    /// BASIC's logical XOR.
    Xor,
}

/// A parsed expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Int(i64, IntLit),
    Real(f64),
    Str(Vec<u8>),
    Name(String),
    Member(Box<Expr>, String),
    Arrow(Box<Expr>, String),
    Index(Box<Expr>, Vec<Expr>),
    Deref(Box<Expr>),
    AddrOf(Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
}

/// How an integer literal was written (C gives hex literals and `u`
/// suffixes unsigned types).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct IntLit {
    pub hex: bool,
    pub unsigned: bool,
    pub long: bool,
}

// ------------------------------------------------------------------ lexer

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Int(i64, IntLit),
    Real(f64),
    Str(Vec<u8>),
    Ident(String),
    Op(&'static str),
}

const OPS: [&str; 30] = [
    "->", "<<", ">>", "<=", ">=", "==", "!=", "<>", "&&", "||", "+", "-", "*", "/", "%", "<", ">", "=", "&", "^", "|", "!",
    "~", ".", "[", "]", "(", ")", ",", "@",
];

fn lex(s: &str, syntax: Syntax) -> Result<Vec<Tok>, String> {
    let b: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '"' {
            let mut v = Vec::new();
            i += 1;
            loop {
                match b.get(i) {
                    None => return Err("a string has no closing quote".into()),
                    Some('"') if syntax == Syntax::Basic && b.get(i + 1) == Some(&'"') => {
                        v.push(b'"');
                        i += 2;
                    }
                    Some('"') => {
                        i += 1;
                        break;
                    }
                    Some('\\') if syntax == Syntax::C => {
                        let e = b.get(i + 1).copied().unwrap_or('\\');
                        v.push(match e {
                            'n' => b'\n',
                            't' => b'\t',
                            '0' => 0,
                            c => c as u8,
                        });
                        i += 2;
                    }
                    Some(&ch) => {
                        v.push(ch as u32 as u8);
                        i += 1;
                    }
                }
            }
            out.push(Tok::Str(v));
            continue;
        }
        // Numbers: 42, 0x2A, $2A, %101, 0b101, 1.5, .5, 2Ah is not taken
        // (ambiguous with names).
        let starts_num = c.is_ascii_digit()
            || (c == '.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
            || (c == '$' && b.get(i + 1).is_some_and(|d| d.is_ascii_hexdigit()))
            || (c == '%'
                && b.get(i + 1).is_some_and(|d| *d == '0' || *d == '1')
                && (syntax == Syntax::Basic || prev_is_operator(&out)));
        if starts_num {
            let start = i;
            let (radix, skip) = if c == '$' {
                (16, 1)
            } else if c == '%' {
                (2, 1)
            } else if c == '0' && matches!(b.get(i + 1), Some('x' | 'X')) {
                (16, 2)
            } else if c == '0' && matches!(b.get(i + 1), Some('b' | 'B')) && b.get(i + 2).is_some_and(|d| *d == '0' || *d == '1') {
                (2, 2)
            } else {
                (10, 0)
            };
            i += skip;
            let ds = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || (radix == 10 && b[i] == '.')) {
                i += 1;
            }
            let mut text: String = b[ds..i].iter().collect();
            let mut lit = IntLit { hex: radix == 16, ..Default::default() };
            if radix == 10 && (text.contains('.') || text.contains('e') || text.contains('E')) && !text.starts_with("0x") {
                let v: f64 = text.parse().map_err(|_| format!("bad number '{}'", b[start..i].iter().collect::<String>()))?;
                out.push(Tok::Real(v));
                continue;
            }
            // C suffixes.
            while let Some(last) = text.chars().last() {
                match last {
                    'u' | 'U' if radix != 16 || !last.is_ascii_hexdigit() => lit.unsigned = true,
                    'l' | 'L' => lit.long = true,
                    _ => break,
                }
                text.pop();
            }
            let v = i64::from_str_radix(&text, radix)
                .map_err(|_| format!("bad number '{}'", b[start..i].iter().collect::<String>()))?;
            out.push(Tok::Int(v, lit));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            // BASIC string variables end in `$`.
            if syntax == Syntax::Basic && b.get(i) == Some(&'$') {
                i += 1;
            }
            out.push(Tok::Ident(b[start..i].iter().collect()));
            continue;
        }
        let two: String = b[i..(i + 2).min(b.len())].iter().collect();
        if let Some(op) = OPS.iter().find(|o| o.len() == 2 && **o == two) {
            out.push(Tok::Op(op));
            i += 2;
            continue;
        }
        if let Some(op) = OPS.iter().find(|o| o.len() == 1 && o.starts_with(c)) {
            out.push(Tok::Op(op));
            i += 1;
            continue;
        }
        return Err(format!("unexpected character '{c}'"));
    }
    Ok(out)
}

fn prev_is_operator(out: &[Tok]) -> bool {
    matches!(out.last(), None | Some(Tok::Op(_))) && !matches!(out.last(), Some(Tok::Op(")" | "]")))
}

// ------------------------------------------------------------------ parser

struct Parser {
    t: Vec<Tok>,
    i: usize,
    syntax: Syntax,
}

/// Parse an expression in a language's syntax.
pub fn parse(text: &str, syntax: Syntax) -> Result<Expr, String> {
    let t = lex(text, syntax)?;
    if t.is_empty() {
        return Err("empty expression".into());
    }
    let mut p = Parser { t, i: 0, syntax };
    let e = p.expr(0)?;
    if p.i < p.t.len() {
        return Err(format!("unexpected {}", p.describe()));
    }
    Ok(e)
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn describe(&self) -> String {
        match self.peek() {
            None => "end".into(),
            Some(Tok::Op(o)) => format!("'{o}'"),
            Some(Tok::Ident(s)) => format!("'{s}'"),
            Some(Tok::Int(v, _)) => format!("'{v}'"),
            Some(Tok::Real(v)) => format!("'{v}'"),
            Some(Tok::Str(_)) => "a string".into(),
        }
    }

    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(o)) if *o == op)
    }

    /// A BASIC keyword operator (case-insensitive).
    fn is_word(&self, w: &str) -> bool {
        self.syntax == Syntax::Basic && matches!(self.peek(), Some(Tok::Ident(s)) if s.eq_ignore_ascii_case(w))
    }

    fn expect(&mut self, op: &str) -> Result<(), String> {
        if self.is_op(op) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected '{op}', found {}", self.describe()))
        }
    }

    /// The binary operator at this level, if the next token is one.
    fn binop(&self, level: usize) -> Option<BinOp> {
        let op = |o: &str| self.is_op(o);
        let w = |x: &str| self.is_word(x);
        match (self.syntax, level) {
            (Syntax::C, 0) => op("||").then_some(BinOp::Or),
            (Syntax::C, 1) => op("&&").then_some(BinOp::And),
            (Syntax::C, 2) => op("|").then_some(BinOp::BitOr),
            (Syntax::C, 3) => op("^").then_some(BinOp::BitXor),
            (Syntax::C, 4) => op("&").then_some(BinOp::BitAnd),
            (Syntax::C, 5) => {
                if op("==") {
                    Some(BinOp::Eq)
                } else if op("!=") {
                    Some(BinOp::Ne)
                } else {
                    None
                }
            }
            (Syntax::C, 6) => self.rel(),
            (Syntax::C, 7) => self.shift(),
            (Syntax::C, 8) => self.add(),
            (Syntax::C, 9) => self.mul(),
            (Syntax::Basic, 0) => {
                if w("OR") || op("||") {
                    Some(BinOp::Or)
                } else if w("XOR") {
                    Some(BinOp::Xor)
                } else {
                    None
                }
            }
            (Syntax::Basic, 1) => (w("AND") || op("&&")).then_some(BinOp::And),
            // (2: NOT, a prefix at this level)
            (Syntax::Basic, 3) => {
                if op("=") || op("==") {
                    Some(BinOp::Eq)
                } else if op("<>") || op("!=") {
                    Some(BinOp::Ne)
                } else {
                    self.rel()
                }
            }
            (Syntax::Basic, 4) => {
                if w("bOR") {
                    Some(BinOp::BitOr)
                } else if w("bXOR") {
                    Some(BinOp::BitXor)
                } else {
                    None
                }
            }
            (Syntax::Basic, 5) => w("bAND").then_some(BinOp::BitAnd),
            (Syntax::Basic, 6) => {
                if w("SHL") || op("<<") {
                    Some(BinOp::Shl)
                } else if w("SHR") || op(">>") {
                    Some(BinOp::Shr)
                } else {
                    None
                }
            }
            (Syntax::Basic, 7) => self.add(),
            (Syntax::Basic, 8) => {
                if w("MOD") {
                    Some(BinOp::Mod)
                } else {
                    self.mul()
                }
            }
            _ => None,
        }
    }

    fn rel(&self) -> Option<BinOp> {
        [("<=", BinOp::Le), (">=", BinOp::Ge), ("<", BinOp::Lt), (">", BinOp::Gt)]
            .iter()
            .find(|(o, _)| self.is_op(o))
            .map(|(_, b)| *b)
    }

    fn shift(&self) -> Option<BinOp> {
        if self.is_op("<<") {
            Some(BinOp::Shl)
        } else if self.is_op(">>") {
            Some(BinOp::Shr)
        } else {
            None
        }
    }

    fn add(&self) -> Option<BinOp> {
        if self.is_op("+") {
            Some(BinOp::Add)
        } else if self.is_op("-") {
            Some(BinOp::Sub)
        } else {
            None
        }
    }

    fn mul(&self) -> Option<BinOp> {
        if self.is_op("*") {
            Some(BinOp::Mul)
        } else if self.is_op("/") {
            Some(BinOp::Div)
        } else if self.is_op("%") && self.syntax == Syntax::C {
            Some(BinOp::Mod)
        } else {
            None
        }
    }

    fn levels(&self) -> usize {
        if self.syntax == Syntax::C { 10 } else { 9 }
    }

    fn expr(&mut self, level: usize) -> Result<Expr, String> {
        if level >= self.levels() {
            return self.unary();
        }
        if self.syntax == Syntax::Basic && level == 2 {
            if self.is_word("NOT") {
                self.i += 1;
                let e = self.expr(2)?;
                return Ok(Expr::Unary(UnOp::Not, Box::new(e)));
            }
            return self.expr(3);
        }
        let mut lhs = self.expr(level + 1)?;
        while let Some(op) = self.binop(level) {
            self.i += 1;
            let rhs = self.expr(level + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        let un = |p: &mut Parser, op: UnOp| -> Result<Expr, String> {
            p.i += 1;
            Ok(Expr::Unary(op, Box::new(p.unary()?)))
        };
        if self.is_op("-") {
            // A negative number literal is a literal.
            match self.t.get(self.i + 1).cloned() {
                Some(Tok::Int(v, lit)) if !matches!(self.t.get(self.i + 2), Some(Tok::Op("." | "[" | "->"))) => {
                    self.i += 2;
                    return Ok(Expr::Int(-v, lit));
                }
                Some(Tok::Real(v)) => {
                    self.i += 2;
                    return Ok(Expr::Real(-v));
                }
                _ => return un(self, UnOp::Neg),
            }
        }
        if self.is_op("+") {
            self.i += 1;
            return self.unary();
        }
        match self.syntax {
            Syntax::C => {
                if self.is_op("!") {
                    return un(self, UnOp::Not);
                }
                if self.is_op("~") {
                    return un(self, UnOp::BitNot);
                }
                if self.is_op("*") {
                    self.i += 1;
                    return Ok(Expr::Deref(Box::new(self.unary()?)));
                }
                if self.is_op("&") {
                    self.i += 1;
                    return Ok(Expr::AddrOf(Box::new(self.unary()?)));
                }
            }
            Syntax::Basic => {
                if self.is_word("bNOT") {
                    return un(self, UnOp::BitNot);
                }
                if self.is_op("@") {
                    self.i += 1;
                    return Ok(Expr::AddrOf(Box::new(self.unary()?)));
                }
            }
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Expr, String> {
        let mut e = self.atom()?;
        loop {
            if self.is_op(".") {
                self.i += 1;
                e = Expr::Member(Box::new(e), self.field()?);
            } else if self.is_op("->") && self.syntax == Syntax::C {
                self.i += 1;
                e = Expr::Arrow(Box::new(e), self.field()?);
            } else if self.is_op("[") {
                self.i += 1;
                let mut idx = vec![self.expr(0)?];
                // grid[3, 4] is accepted for grid[3][4].
                while self.is_op(",") {
                    self.i += 1;
                    idx.push(self.expr(0)?);
                }
                self.expect("]")?;
                e = Expr::Index(Box::new(e), idx);
            } else if self.is_op("(") && self.syntax == Syntax::Basic && matches!(e, Expr::Name(_) | Expr::Member(..)) {
                self.i += 1;
                let mut idx = vec![self.expr(0)?];
                while self.is_op(",") {
                    self.i += 1;
                    idx.push(self.expr(0)?);
                }
                self.expect(")")?;
                e = Expr::Index(Box::new(e), idx);
            } else if self.is_op("(") {
                return Err("function calls are not evaluated by the debugger".into());
            } else {
                return Ok(e);
            }
        }
    }

    fn field(&mut self) -> Result<String, String> {
        match self.peek().cloned() {
            Some(Tok::Ident(s)) => {
                self.i += 1;
                Ok(s)
            }
            _ => Err(format!("expected a field name, found {}", self.describe())),
        }
    }

    fn atom(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Tok::Int(v, lit)) => {
                self.i += 1;
                Ok(Expr::Int(v, lit))
            }
            Some(Tok::Real(v)) => {
                self.i += 1;
                Ok(Expr::Real(v))
            }
            Some(Tok::Str(s)) => {
                self.i += 1;
                Ok(Expr::Str(s))
            }
            Some(Tok::Ident(s)) => {
                self.i += 1;
                if self.syntax == Syntax::C && (s == "true" || s == "false") {
                    return Ok(Expr::Int((s == "true") as i64, IntLit::default()));
                }
                Ok(Expr::Name(s))
            }
            Some(Tok::Op("(")) => {
                self.i += 1;
                let e = self.expr(0)?;
                self.expect(")")?;
                Ok(e)
            }
            _ => Err(format!("expected a value, found {}", self.describe())),
        }
    }
}

// ------------------------------------------------------------------ types

/// A type: one of the debug info's, or an array with some dimensions
/// already indexed (`grid(3)` of a two-dimensional array).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Id(TypeId),
    Sub { elem: TypeId, dims: Vec<Dim> },
}

/// Where a value is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Mem(u16),
    /// Read from registers or a constant.
    Bytes(Vec<u8>),
}

/// A scalar's kind, for arithmetic and comparisons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scalar {
    /// An integer of `size` bytes (0: exact, BASIC's arithmetic).
    Int { size: u8, signed: bool },
    Bool,
    Fixed,
    Float,
    Str,
}

const EXACT: Scalar = Scalar::Int { size: 0, signed: true };
const C_INT: Scalar = Scalar::Int { size: 2, signed: true };

fn strip(d: &DebugInfo, mut t: TypeId) -> TypeId {
    for _ in 0..16 {
        match d.types.get(t as usize) {
            Some(Type::Typedef { ty, .. }) => t = *ty,
            _ => break,
        }
    }
    t
}

fn ty_size(d: &DebugInfo, t: &Ty) -> u32 {
    match t {
        Ty::Id(t) => d.size_of(*t),
        Ty::Sub { elem, dims } => d.size_of(*elem) * dims.iter().map(|x| x.count).product::<u32>(),
    }
}

/// The scalar kind of a type, if it is one.
fn scalar_of(d: &DebugInfo, t: &Ty) -> Option<Scalar> {
    let Ty::Id(t) = t else { return None };
    Some(match d.types.get(strip(d, *t) as usize)? {
        Type::Int { size, signed, .. } => Scalar::Int { size: *size, signed: *signed },
        Type::Bool => Scalar::Bool,
        Type::Char { signed } => Scalar::Int { size: 1, signed: *signed },
        Type::Enum { size, .. } => Scalar::Int { size: *size, signed: true },
        Type::Pointer { .. } | Type::Function { .. } => Scalar::Int { size: 2, signed: false },
        Type::Fixed => Scalar::Fixed,
        Type::Float => Scalar::Float,
        Type::BasicString => Scalar::Str,
        _ => return None,
    })
}

/// A type's name for people (`unsigned int`, `UByte`, `struct pt`,
/// `int[3][4]`, `fr_task *`).
pub fn type_name(d: &DebugInfo, t: &Ty) -> String {
    match t {
        Ty::Sub { elem, dims } => {
            format!("{}{}", type_name(d, &Ty::Id(*elem)), dims.iter().map(|x| format!("[{}]", x.count)).collect::<String>())
        }
        Ty::Id(t) => match d.types.get(*t as usize) {
            None => "?".into(),
            Some(Type::Void) => "void".into(),
            Some(Type::Int { name, .. }) => name.clone(),
            Some(Type::Bool) => "bool".into(),
            Some(Type::Char { signed }) => if *signed { "signed char" } else { "char" }.into(),
            Some(Type::Fixed) => "Fixed".into(),
            Some(Type::Float) => "Float".into(),
            Some(Type::Pointer { to: Some(to) }) => format!("{} *", type_name(d, &Ty::Id(*to))),
            Some(Type::Pointer { to: None }) => "void *".into(),
            Some(Type::Array { elem, dims }) => type_name(d, &Ty::Sub { elem: *elem, dims: dims.clone() }),
            Some(Type::Struct { name, union, .. }) => format!("{} {name}", if *union { "union" } else { "struct" }),
            Some(Type::Enum { name, .. }) => format!("enum {name}"),
            Some(Type::Function { .. }) => "function".into(),
            Some(Type::Typedef { name, .. }) => name.clone(),
            Some(Type::BasicString) => "String".into(),
            Some(Type::BitField { ty, bits, .. }) => format!("{}:{bits}", type_name(d, &Ty::Id(*ty))),
            // A BASIC array with run-time bounds (as BASIC writes an array
            // parameter): `UByte()`.
            Some(Type::DynArray { elem, .. }) => format!("{}()", type_name(d, &Ty::Id(*elem))),
            // As the contract writes it (`;@ field x:i16.8`).
            Some(Type::Fixed8 { signed }) => if *signed { "i16.8" } else { "u16.8" }.into(),
        },
    }
}

// ------------------------------------------------------------------ places

/// An address computed at run time (for conditions).
#[derive(Clone, Debug, PartialEq)]
pub enum AddrExpr {
    Abs(u16),
    Reg(FrameReg, i16),
    /// A pointer's value.
    Ptr(Box<CExpr>),
    /// `base + offset`.
    Off(Box<AddrExpr>, u32),
    /// `base + (index - lo) * stride`.
    Index(Box<AddrExpr>, Box<CExpr>, i32, u32),
}

/// An lvalue: where it is and its type.
#[derive(Clone, Debug, PartialEq)]
pub enum LPlace {
    Mem(AddrExpr),
    /// Register bytes, lowest first, or constant bytes (`Err` names).
    Regs(Vec<String>),
    Const(Vec<u8>),
}

/// A typed condition (see [`compile`]).
#[derive(Clone, Debug, PartialEq)]
pub enum CExpr {
    Load(LPlace, Scalar),
    Int(i64, Scalar),
    Real(f64),
    Str(Vec<u8>),
    /// Convert a value of the first kind to the second (wrap, or an
    /// integer to Fixed / Float).
    Conv(Box<CExpr>, Scalar, Scalar),
    Unary(UnOp, Box<CExpr>, Scalar),
    /// Operands converted to the first kind; the result is the second.
    Bin(BinOp, Box<CExpr>, Box<CExpr>, Scalar, Scalar),
}

/// A 16.8 value as a Fixed (16.16): the integer word times 65536 plus
/// the fraction byte times 256 (the same in the emulator's conditions).
fn fixed8(place: LPlace, signed: bool) -> CExpr {
    let part = |off: usize| match &place {
        LPlace::Mem(a) => LPlace::Mem(AddrExpr::Off(Box::new(a.clone()), off as u32)),
        LPlace::Regs(r) => LPlace::Regs(r.get(off..).unwrap_or(&[]).to_vec()),
        LPlace::Const(b) => LPlace::Const(b.get(off..).unwrap_or(&[]).to_vec()),
    };
    let int = |v: i64| Box::new(CExpr::Int(v, EXACT));
    let frac = CExpr::Load(part(0), Scalar::Int { size: 1, signed: false });
    let whole = CExpr::Load(part(1), Scalar::Int { size: 2, signed });
    let hi = CExpr::Bin(BinOp::Shl, Box::new(whole), int(16), EXACT, EXACT);
    let lo = CExpr::Bin(BinOp::Shl, Box::new(frac), int(8), EXACT, EXACT);
    // (An unsigned value past 32767 wraps as a Fixed does.)
    CExpr::Bin(BinOp::Add, Box::new(hi), Box::new(lo), Scalar::Fixed, Scalar::Fixed)
}

/// What a lookup resolved to.
struct Resolved {
    place: LPlace,
    ty: Ty,
}

/// The variables in scope at an address, for compiling.
struct Ctx<'a> {
    d: &'a DebugInfo,
    at: Addr,
    syntax: Syntax,
    /// Registers that are not known (an outer frame): register-held
    /// variables are optimised out there.
    outer: bool,
}

impl Ctx<'_> {
    fn lookup(&self, name: &str) -> Result<Resolved, String> {
        let d = self.d;
        let vars = d.visible_variables(self.at);
        let find = |exact: bool| -> Option<(VarId, Location)> {
            vars.iter()
                .find(|(v, _)| {
                    let n = &d.variables[*v as usize].name;
                    if exact { n == name } else { n.eq_ignore_ascii_case(name) }
                })
                .cloned()
        };
        // BASIC: names are not case sensitive, and `s$` is the String `s`.
        let bare = name.strip_suffix('$').filter(|_| self.syntax == Syntax::Basic);
        let find_bare = |exact: bool| -> Option<(VarId, Location)> {
            let b = bare?;
            vars.iter()
                .find(|(v, _)| {
                    let n = &d.variables[*v as usize].name;
                    let is_str = |t: TypeId| d.types.get(strip(d, t) as usize) == Some(&Type::BasicString);
                    // A String, or an array of them.
                    let t = d.variables[*v as usize].ty;
                    let strs = is_str(t)
                        || match d.types.get(strip(d, t) as usize) {
                            Some(Type::Array { elem, .. } | Type::DynArray { elem, .. }) => is_str(*elem),
                            Some(Type::Pointer { to: Some(p) }) => {
                                matches!(d.types.get(strip(d, *p) as usize), Some(Type::DynArray { elem, .. }) if is_str(*elem))
                            }
                            _ => false,
                        };
                    (if exact { n == b } else { n.eq_ignore_ascii_case(b) }) && strs
                })
                .cloned()
        };
        let hit = find(true).or_else(|| if self.syntax == Syntax::Basic { find(false).or_else(|| find_bare(true)).or_else(|| find_bare(false)) } else { None });
        if let Some((v, loc)) = hit {
            let ty = Ty::Id(d.variables[v as usize].ty);
            let size = ty_size(d, &ty) as usize;
            let place = match loc {
                Location::Static(a) => LPlace::Mem(AddrExpr::Abs(a.addr)),
                Location::Frame(r, o) => LPlace::Mem(AddrExpr::Reg(r, o)),
                Location::Regs(_) if self.outer => return Err(format!("{name} is optimised out in this frame")),
                Location::Regs(names) => LPlace::Regs(names),
                Location::Const(c) => LPlace::Const((0..size.max(1)).map(|i| (c >> (8 * i.min(7))) as u8).collect()),
                Location::OptimisedOut => return Err(format!("{name} is optimised out here")),
            };
            // BASIC has no pointers: a BYREF parameter (the address of
            // the value) reads through.
            if self.syntax == Syntax::Basic
                && let Ty::Id(t) = ty
                && let Some(Type::Pointer { to: Some(to) }) = d.types.get(strip(d, t) as usize)
            {
                let p = CExpr::Load(place, Scalar::Int { size: 2, signed: false });
                return Ok(Resolved { place: LPlace::Mem(AddrExpr::Ptr(Box::new(p))), ty: Ty::Id(*to) });
            }
            return Ok(Resolved { place, ty });
        }
        // Typed data symbols (asm `;@ var` labels are variables already).
        let sym = d.symbols.iter().find(|s| s.name == name).or_else(|| {
            (self.syntax == Syntax::Basic).then(|| d.symbols.iter().find(|s| s.name.eq_ignore_ascii_case(name))).flatten()
        });
        if let Some(s) = sym {
            return match s.ty {
                Some(t) => Ok(Resolved { place: LPlace::Mem(AddrExpr::Abs(s.addr.addr)), ty: Ty::Id(t) }),
                None => Err(format!("{name} is a label without a type (its address is ${:04X})", s.addr.addr)),
            };
        }
        Err(format!("no variable '{name}' here"))
    }

    fn place(&self, e: &Expr) -> Result<Resolved, String> {
        let d = self.d;
        match e {
            Expr::Name(n) => self.lookup(n),
            Expr::Member(b, f) => {
                let r = self.place(b)?;
                // `p.x` through a pointer to a record: BASIC's TYPE PTR
                // (the debugger reads it as the program does).
                if let Ty::Id(t) = &r.ty
                    && let Some(Type::Pointer { to: Some(to) }) = d.types.get(strip(d, *t) as usize)
                    && matches!(d.types.get(strip(d, *to) as usize), Some(Type::Struct { .. }))
                {
                    let to = *to;
                    let p = self.load(r)?;
                    return self.field(Resolved { place: LPlace::Mem(AddrExpr::Ptr(Box::new(p))), ty: Ty::Id(to) }, f);
                }
                self.field(r, f)
            }
            Expr::Arrow(b, f) => {
                let r = self.deref(b)?;
                self.field(r, f)
            }
            Expr::Deref(b) => self.deref(b),
            Expr::Index(b, idx) => {
                let mut r = self.place(b)?;
                // A BASIC array parameter: the caller's array, through its
                // descriptor.
                if let Ty::Id(t) = &r.ty
                    && let Some(Type::Pointer { to: Some(to) }) = d.types.get(strip(d, *t) as usize)
                    && matches!(d.types.get(strip(d, *to) as usize), Some(Type::DynArray { .. }))
                {
                    let to = *to;
                    let p = self.load(r)?;
                    r = Resolved { place: LPlace::Mem(AddrExpr::Ptr(Box::new(p))), ty: Ty::Id(to) };
                }
                if let Ty::Id(t) = &r.ty
                    && let Some(Type::DynArray { elem, dims }) = d.types.get(strip(d, *t) as usize)
                {
                    return self.dyn_index(r, *elem, *dims, idx);
                }
                // A pointer indexes what it points to (C).
                if let Ty::Id(t) = &r.ty
                    && let Some(Type::Pointer { to }) = d.types.get(strip(d, *t) as usize)
                {
                    let to = to.ok_or("indexing a void pointer")?;
                    let p = self.load(r)?;
                    let stride = d.size_of(to);
                    let i = self.value(&idx[0])?;
                    let i = self.convert(i, EXACT)?;
                    let mut out = Resolved {
                        place: LPlace::Mem(AddrExpr::Index(Box::new(AddrExpr::Ptr(Box::new(p))), Box::new(i), 0, stride)),
                        ty: Ty::Id(to),
                    };
                    for k in &idx[1..] {
                        out = self.index(out, k)?;
                    }
                    return Ok(out);
                }
                for k in idx {
                    r = self.index(r, k)?;
                }
                Ok(r)
            }
            _ => Err("not a variable".into()),
        }
    }

    fn deref(&self, e: &Expr) -> Result<Resolved, String> {
        let d = self.d;
        let r = self.place(e)?;
        let to = match &r.ty {
            Ty::Id(t) => match d.types.get(strip(d, *t) as usize) {
                Some(Type::Pointer { to: Some(to) }) => *to,
                Some(Type::Pointer { to: None }) => return Err("a void pointer has no target type".into()),
                _ => return Err("not a pointer".into()),
            },
            _ => return Err("not a pointer".into()),
        };
        let p = self.load(r)?;
        Ok(Resolved { place: LPlace::Mem(AddrExpr::Ptr(Box::new(p))), ty: Ty::Id(to) })
    }

    fn field(&self, r: Resolved, f: &str) -> Result<Resolved, String> {
        let d = self.d;
        let Ty::Id(t) = r.ty else { return Err(format!("no field '{f}' in an array")) };
        let Some(Type::Struct { fields, name, .. }) = d.types.get(strip(d, t) as usize) else {
            return Err(format!("'.{f}': not a record"));
        };
        let fl = fields
            .iter()
            .find(|x| x.name == f)
            .or_else(|| fields.iter().find(|x| x.name.eq_ignore_ascii_case(f)))
            .ok_or_else(|| format!("{name} has no field '{f}'"))?;
        let size = d.size_of(fl.ty) as usize;
        let o = fl.offset as usize;
        let place = match r.place {
            LPlace::Mem(a) => LPlace::Mem(AddrExpr::Off(Box::new(a), fl.offset)),
            LPlace::Regs(n) => LPlace::Regs(n.get(o..o + size).ok_or("field outside the register value")?.to_vec()),
            LPlace::Const(b) => LPlace::Const(b.get(o..o + size).ok_or("field outside the value")?.to_vec()),
        };
        Ok(Resolved { place, ty: Ty::Id(fl.ty) })
    }

    fn index(&self, r: Resolved, k: &Expr) -> Result<Resolved, String> {
        let d = self.d;
        let (elem, dims) = match &r.ty {
            Ty::Sub { elem, dims } => (*elem, dims.clone()),
            Ty::Id(t) => match d.types.get(strip(d, *t) as usize) {
                Some(Type::Array { elem, dims }) => (*elem, dims.clone()),
                _ => return Err("not an array".into()),
            },
        };
        let Some(first) = dims.first().copied() else { return Err("not an array".into()) };
        let rest: Vec<Dim> = dims[1..].to_vec();
        let ty = if rest.is_empty() { Ty::Id(elem) } else { Ty::Sub { elem, dims: rest.clone() } };
        let stride = ty_size(d, &ty);
        let LPlace::Mem(base) = r.place else { return Err("arrays in registers are not indexed".into()) };
        let i = self.value(k)?;
        // A constant index is checked against the bounds now.
        if let CExpr::Int(v, _) = i {
            let lo = first.lo as i64;
            if v < lo || v >= lo + first.count as i64 {
                return Err(format!("index {v} is outside {lo}..{}", lo + first.count as i64 - 1));
            }
            return Ok(Resolved { place: LPlace::Mem(AddrExpr::Off(Box::new(base), ((v - lo) as u32) * stride)), ty });
        }
        let i = self.convert(i, EXACT)?;
        Ok(Resolved { place: LPlace::Mem(AddrExpr::Index(Box::new(base), Box::new(i), first.lo, stride)), ty })
    }

    /// An element of a BASIC array with run-time bounds: its descriptor
    /// read when the expression is evaluated.
    fn dyn_index(&self, r: Resolved, elem: TypeId, dims: u8, idx: &[Expr]) -> Result<Resolved, String> {
        if dims != 0 && idx.len() != dims as usize {
            return Err(format!("the array has {dims} dimensions, {} indexes given", idx.len()));
        }
        let LPlace::Mem(base) = r.place else { return Err("arrays in registers are not indexed".into()) };
        let i16s = Scalar::Int { size: 2, signed: true };
        let u16s = Scalar::Int { size: 2, signed: false };
        let at = |off: u32, s: Scalar| CExpr::Load(LPlace::Mem(AddrExpr::Off(Box::new(base.clone()), off)), s);
        let mut off: Option<CExpr> = None;
        for (k, e) in idx.iter().enumerate() {
            let i = self.value(e)?;
            let i = self.convert(i, EXACT)?;
            let lo = self.convert(at(3 + 4 * k as u32, i16s), EXACT)?;
            let t = CExpr::Bin(BinOp::Sub, Box::new(i), Box::new(lo), EXACT, EXACT);
            off = Some(match off {
                None => t,
                Some(o) => {
                    let c = self.convert(at(5 + 4 * k as u32, u16s), EXACT)?;
                    let m = CExpr::Bin(BinOp::Mul, Box::new(o), Box::new(c), EXACT, EXACT);
                    CExpr::Bin(BinOp::Add, Box::new(m), Box::new(t), EXACT, EXACT)
                }
            });
        }
        let off = off.ok_or("an index is needed")?;
        let data = at(0, u16s);
        Ok(Resolved {
            place: LPlace::Mem(AddrExpr::Index(Box::new(AddrExpr::Ptr(Box::new(data))), Box::new(off), 0, self.d.size_of(elem))),
            ty: Ty::Id(elem),
        })
    }

    fn load(&self, r: Resolved) -> Result<CExpr, String> {
        if let Ty::Id(t) = &r.ty
            && let Some(Type::BitField { ty, bit, bits }) = self.d.types.get(strip(self.d, *t) as usize)
        {
            return self.bitfield(r.place, *ty, *bit, *bits);
        }
        if let Ty::Id(t) = &r.ty
            && let Some(Type::Fixed8 { signed }) = self.d.types.get(strip(self.d, *t) as usize)
        {
            return Ok(fixed8(r.place, *signed));
        }
        let s = scalar_of(self.d, &r.ty).ok_or_else(|| format!("a {} is not a single value", type_name(self.d, &r.ty)))?;
        Ok(CExpr::Load(r.place, s))
    }

    /// A bit-field's value: its bits of the storage unit, extended by the
    /// declared type's signedness, as a value of the declared type.
    fn bitfield(&self, place: LPlace, declared: TypeId, bit: u8, bits: u8) -> Result<CExpr, String> {
        let to = scalar_of(self.d, &Ty::Id(declared)).ok_or("a bit-field of a non-integer type")?;
        let signed = matches!(to, Scalar::Int { signed: true, .. });
        // C's promotion: a field narrower than int (or a signed 16-bit
        // one) is an int.
        let to = match to {
            Scalar::Int { signed, .. } if bits < 16 || (bits == 16 && signed) => Scalar::Int { size: 2, signed: true },
            k => k,
        };
        let unit = crate::bitfield_unit(bit, bits) as u8;
        let raw = CExpr::Conv(Box::new(CExpr::Load(place, Scalar::Int { size: unit, signed: false })), Scalar::Int { size: unit, signed: false }, EXACT);
        let w = (bits as u32).clamp(1, 32);
        let int = |v: i64| Box::new(CExpr::Int(v, EXACT));
        let shifted = if bit == 0 { raw } else { CExpr::Bin(BinOp::Shr, Box::new(raw), int(bit as i64), EXACT, EXACT) };
        let mut v = CExpr::Bin(BinOp::BitAnd, Box::new(shifted), int((1i64 << w) - 1), EXACT, EXACT);
        if signed {
            let half = 1i64 << (w - 1);
            v = CExpr::Bin(BinOp::Sub, Box::new(CExpr::Bin(BinOp::BitXor, Box::new(v), int(half), EXACT, EXACT)), int(half), EXACT, EXACT);
        }
        Ok(CExpr::Conv(Box::new(v), EXACT, to))
    }

    /// An rvalue.
    fn value(&self, e: &Expr) -> Result<CExpr, String> {
        match e {
            Expr::Int(v, lit) => Ok(CExpr::Int(*v, self.literal_kind(*v, *lit))),
            Expr::Real(v) => Ok(CExpr::Real(*v)),
            Expr::Str(s) => Ok(CExpr::Str(s.clone())),
            Expr::AddrOf(b) => {
                let r = self.place(b)?;
                match r.place {
                    LPlace::Mem(AddrExpr::Abs(a)) => Ok(CExpr::Int(a as i64, Scalar::Int { size: 2, signed: false })),
                    LPlace::Mem(a) => Ok(CExpr::Conv(Box::new(addr_value(a)), EXACT, Scalar::Int { size: 2, signed: false })),
                    _ => Err("this value has no address here (it is in registers)".into()),
                }
            }
            Expr::Unary(op, a) => {
                let a = self.value(a)?;
                let k = kind(&a);
                match op {
                    UnOp::Not => Ok(CExpr::Unary(UnOp::Not, Box::new(self.truth(a)?), Scalar::Bool)),
                    UnOp::Neg | UnOp::BitNot => {
                        if *op == UnOp::BitNot && matches!(k, Scalar::Fixed | Scalar::Float) {
                            return Err("bitwise NOT of a non-integer".into());
                        }
                        if k == Scalar::Str {
                            return Err("arithmetic on a string".into());
                        }
                        let t = self.promote(k);
                        let a = self.convert(a, t)?;
                        Ok(CExpr::Unary(*op, Box::new(a), t))
                    }
                }
            }
            Expr::Binary(op, a, b) => self.binary(*op, a, b),
            Expr::Name(n) => match self.place(e) {
                Ok(r) => self.load(r),
                // An enumerator (C enums).
                Err(err) => self.enumerator(n).ok_or(err),
            },
            _ => {
                let r = self.place(e)?;
                self.load(r)
            }
        }
    }

    fn enumerator(&self, name: &str) -> Option<CExpr> {
        self.d.types.iter().find_map(|t| match t {
            Type::Enum { values, size, .. } => values
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| CExpr::Int(*v, if self.syntax == Syntax::C { C_INT } else { Scalar::Int { size: *size, signed: true } })),
            _ => None,
        })
    }

    fn literal_kind(&self, v: i64, lit: IntLit) -> Scalar {
        if self.syntax == Syntax::Basic {
            return EXACT;
        }
        let u = lit.unsigned;
        if !lit.long && !u && (-32768..=32767).contains(&v) {
            C_INT
        } else if !lit.long && (u || lit.hex) && (0..=65535).contains(&v) {
            Scalar::Int { size: 2, signed: false }
        } else if !u && (-(1 << 31)..(1 << 31)).contains(&v) {
            Scalar::Int { size: 4, signed: true }
        } else {
            Scalar::Int { size: 4, signed: false }
        }
    }

    /// Integer promotion (C: below int becomes int; BASIC: exact).
    fn promote(&self, k: Scalar) -> Scalar {
        match (self.syntax, k) {
            (_, Scalar::Fixed | Scalar::Float | Scalar::Str) => k,
            (Syntax::Basic, _) => EXACT,
            (Syntax::C, Scalar::Bool) => C_INT,
            (Syntax::C, Scalar::Int { size, .. }) if size < 2 => C_INT,
            (Syntax::C, k) => k,
        }
    }

    /// The type both operands of an arithmetic operator or a comparison
    /// are converted to.
    fn common(&self, a: Scalar, b: Scalar) -> Result<Scalar, String> {
        let (a, b) = (self.promote(a), self.promote(b));
        if a == Scalar::Str || b == Scalar::Str {
            return if a == b { Ok(Scalar::Str) } else { Err("a string compared with a number".into()) };
        }
        if a == Scalar::Float || b == Scalar::Float {
            return Ok(Scalar::Float);
        }
        if a == Scalar::Fixed || b == Scalar::Fixed {
            return Ok(Scalar::Fixed);
        }
        if self.syntax == Syntax::Basic {
            return Ok(EXACT);
        }
        let (Scalar::Int { size: sa, signed: ga }, Scalar::Int { size: sb, signed: gb }) = (a, b) else { return Ok(C_INT) };
        let size = sa.max(sb);
        let signed = if sa == sb {
            ga && gb
        } else if sa > sb {
            ga
        } else {
            gb
        };
        Ok(Scalar::Int { size, signed })
    }

    fn convert(&self, e: CExpr, to: Scalar) -> Result<CExpr, String> {
        let from = kind(&e);
        if from == to {
            return Ok(e);
        }
        // Number literals convert now (a fraction only to Fixed or Float).
        if let CExpr::Real(v) = e {
            return match to {
                Scalar::Fixed => Ok(CExpr::Int((v * 65536.0).round() as i64, Scalar::Fixed)),
                Scalar::Int { .. } if v.fract() == 0.0 => Ok(CExpr::Int(wrap(v as i64, to), to)),
                Scalar::Bool => Ok(CExpr::Int((v != 0.0) as i64, Scalar::Bool)),
                Scalar::Str => Err("a number where a string is needed".into()),
                _ => Err("a number with a fraction where an integer is needed".into()),
            };
        }
        match (from, to) {
            (Scalar::Str, _) | (_, Scalar::Str) => Err("a string where a number is needed".into()),
            (Scalar::Float, Scalar::Int { .. } | Scalar::Bool | Scalar::Fixed) => {
                Err("a Float where an integer is needed".into())
            }
            (Scalar::Fixed, Scalar::Int { .. }) => Err("a Fixed where an integer is needed".into()),
            (_, Scalar::Bool) => self.truth(e),
            _ => Ok(match e {
                // Literals convert now.
                CExpr::Int(v, _) if matches!(to, Scalar::Int { .. }) => CExpr::Int(wrap(v, to), to),
                CExpr::Int(v, _) if to == Scalar::Fixed => CExpr::Int(v << 16, Scalar::Fixed),
                CExpr::Real(v) if to == Scalar::Fixed => CExpr::Int((v * 65536.0).round() as i64, Scalar::Fixed),
                CExpr::Real(v) if to == Scalar::Float => CExpr::Real(v),
                CExpr::Real(v) if v.fract() == 0.0 && matches!(to, Scalar::Int { .. }) => CExpr::Int(wrap(v as i64, to), to),
                CExpr::Real(_) => return Err("a number with a fraction where an integer is needed".into()),
                e => CExpr::Conv(Box::new(e), from, to),
            }),
        }
    }

    /// A value used as a truth value (0 is false).
    fn truth(&self, e: CExpr) -> Result<CExpr, String> {
        match kind(&e) {
            Scalar::Bool => Ok(e),
            Scalar::Str => Err("a string is not a truth value".into()),
            k => {
                let zero = self.convert(CExpr::Int(0, EXACT), k)?;
                Ok(CExpr::Bin(BinOp::Ne, Box::new(e), Box::new(zero), k, Scalar::Bool))
            }
        }
    }

    fn binary(&self, op: BinOp, a: &Expr, b: &Expr) -> Result<CExpr, String> {
        let (a, b) = (self.value(a)?, self.value(b)?);
        let (ka, kb) = (kind(&a), kind(&b));
        match op {
            BinOp::And | BinOp::Or | BinOp::Xor => {
                let (a, b) = (self.truth(a)?, self.truth(b)?);
                Ok(CExpr::Bin(op, Box::new(a), Box::new(b), Scalar::Bool, Scalar::Bool))
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne => {
                // A bare real literal against an integer: compare as Fixed
                // if it has a fraction (exact), else as the integer.
                let t = match (&a, &b, ka, kb) {
                    (CExpr::Real(v), _, _, Scalar::Int { .. }) | (_, CExpr::Real(v), Scalar::Int { .. }, _)
                        if v.fract() != 0.0 =>
                    {
                        Scalar::Fixed
                    }
                    (CExpr::Real(_), _, _, k) | (_, CExpr::Real(_), k, _) if k != Scalar::Float => self.common(k, k)?,
                    _ => self.common(ka, kb)?,
                };
                if t == Scalar::Str && !matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
                    return Err("strings are only compared".into());
                }
                let (a, b) = (self.convert(a, t)?, self.convert(b, t)?);
                Ok(CExpr::Bin(op, Box::new(a), Box::new(b), t, Scalar::Bool))
            }
            BinOp::Shl | BinOp::Shr => {
                let t = self.promote(ka);
                if !matches!(t, Scalar::Int { .. }) {
                    return Err("shifting a non-integer".into());
                }
                let a = self.convert(a, t)?;
                let b = self.convert(b, EXACT)?;
                Ok(CExpr::Bin(op, Box::new(a), Box::new(b), t, t))
            }
            _ => {
                // A number literal with a fraction: Fixed with a Fixed,
                // else Float (exact for any integer's range).
                let (real_a, real_b) = (matches!(a, CExpr::Real(_)), matches!(b, CExpr::Real(_)));
                let t = if real_a || real_b {
                    let (other, lit) = match (real_a, real_b) {
                        (true, true) => (Scalar::Float, &a),
                        (true, false) => (kb, &a),
                        _ => (ka, &b),
                    };
                    match other {
                        Scalar::Fixed => Scalar::Fixed,
                        Scalar::Int { .. } | Scalar::Bool => match lit {
                            CExpr::Real(v) if v.fract() == 0.0 => self.common(other, other)?,
                            _ => Scalar::Float,
                        },
                        _ => Scalar::Float,
                    }
                } else {
                    self.common(ka, kb)?
                };
                if t == Scalar::Str {
                    return Err("arithmetic on strings".into());
                }
                if matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) && !matches!(t, Scalar::Int { .. }) {
                    return Err("bitwise operators need integers".into());
                }
                let (a, b) = (self.convert(a, t)?, self.convert(b, t)?);
                Ok(CExpr::Bin(op, Box::new(a), Box::new(b), t, t))
            }
        }
    }
}

fn addr_value(a: AddrExpr) -> CExpr {
    // An address as a number: (base + offset) through a Load of nothing;
    // represented as an Index of a zero stride for uniformity.
    CExpr::Load(LPlace::Mem(a), Scalar::Int { size: 0, signed: false })
}

fn kind(e: &CExpr) -> Scalar {
    match e {
        CExpr::Load(_, s) | CExpr::Int(_, s) | CExpr::Unary(_, _, s) | CExpr::Bin(_, _, _, _, s) => *s,
        CExpr::Conv(_, _, to) => *to,
        CExpr::Real(_) => Scalar::Float,
        CExpr::Str(_) => Scalar::Str,
    }
}

/// `v` as an integer of kind `k` (wrapped to its size; exact when 0).
fn wrap(v: i64, k: Scalar) -> i64 {
    match k {
        Scalar::Int { size: 0, .. } => v,
        Scalar::Int { size, signed } => {
            let bits = 8 * size.min(8) as u32;
            if bits >= 64 {
                return v;
            }
            let m = v & ((1i64 << bits) - 1);
            if signed && m >> (bits - 1) != 0 { m - (1i64 << bits) } else { m }
        }
        Scalar::Bool => (v != 0) as i64,
        _ => v,
    }
}

// ------------------------------------------------------------------ conditions

/// A condition typed at a code address.
#[derive(Clone, Debug, PartialEq)]
pub struct Cond {
    pub expr: CExpr,
}

/// What a condition becomes for the emulator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lowered {
    /// The emulator's condition language (`zx::Condition`).
    Machine(String),
    /// The emulator cannot test it (Float, strings): the debugger
    /// evaluates [`Cond::eval`] each time the address is hit. The text says
    /// why.
    Host(String),
}

/// Type a condition written in `syntax` at code address `at`, with the
/// variables visible there. Errors name the problem (an unknown variable,
/// one optimised out at this address...).
pub fn compile(d: &DebugInfo, text: &str, syntax: Syntax, at: Addr) -> Result<Cond, String> {
    let e = parse(text, syntax)?;
    let ctx = Ctx { d, at, syntax, outer: false };
    let v = ctx.value(&e)?;
    Ok(Cond { expr: ctx.truth(v)? })
}

impl Cond {
    /// The condition in the emulator's language, or why it cannot be.
    pub fn lower(&self) -> Lowered {
        match lower(&self.expr) {
            Ok(s) => Lowered::Machine(s),
            Err(why) => Lowered::Host(why),
        }
    }

    /// Evaluate with these registers and memory (a stop at the address
    /// the condition was compiled for).
    pub fn eval(&self, regs: &Regs, mem: &dyn Fn(u16) -> u8) -> Result<bool, String> {
        Ok(eval(&self.expr, regs, mem)?.truthy())
    }
}

fn reg_text(r: FrameReg) -> &'static str {
    match r {
        FrameReg::Ix => "IX",
        FrameReg::Sp => "SP",
    }
}

/// A parenthesised group in the emulator's language. Its parser reads
/// `(HL)`, `(IX+5)` and `(1234)` as memory, as in assembly: a group that
/// would start with a register pair or hold a lone number starts with
/// `0 +` instead.
fn group(s: String) -> String {
    let first: String = s.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '\'').collect();
    let pair = matches!(first.to_ascii_lowercase().as_str(), "bc" | "de" | "hl" | "sp" | "ix" | "iy");
    if pair || s.chars().all(|c| c.is_ascii_digit()) { format!("(0 + {s})") } else { format!("({s})") }
}

fn lower_addr(a: &AddrExpr) -> Result<String, String> {
    Ok(match a {
        AddrExpr::Abs(v) => format!("{v}"),
        AddrExpr::Reg(r, o) => {
            if *o < 0 {
                format!("{} - {}", reg_text(*r), o.unsigned_abs())
            } else {
                format!("{} + {o}", reg_text(*r))
            }
        }
        AddrExpr::Ptr(p) => lower(p)?,
        AddrExpr::Off(b, o) => format!("{} + {o}", group(lower_addr(b)?)),
        AddrExpr::Index(b, i, lo, stride) => {
            let i = if *lo == 0 { lower(i)? } else { format!("{} - {}", group(lower(i)?), group(lo.to_string())) };
            format!("{} + {} * {stride}", group(lower_addr(b)?), group(i))
        }
    })
}

fn load_text(place: &LPlace, size: u8) -> Result<String, String> {
    Ok(match place {
        LPlace::Mem(a) => {
            let a = lower_addr(a)?;
            match size {
                0 => a,
                1 => format!("peek({a})"),
                2 => format!("wpeek({a})"),
                4 => format!("(wpeek({a}) | (wpeek({} + 2) << 16))", group(a.clone())),
                n => return Err(format!("a {n}-byte value")),
            }
        }
        LPlace::Regs(names) => {
            let parts: Vec<String> = names
                .iter()
                .take(size as usize)
                .enumerate()
                .map(|(i, n)| if i == 0 { n.clone() } else { group(format!("{n} << {}", 8 * i)) })
                .collect();
            group(parts.join(" | "))
        }
        LPlace::Const(b) => {
            let v = (0..size as usize).fold(0i64, |acc, i| acc | (*b.get(i).unwrap_or(&0) as i64) << (8 * i));
            format!("{v}")
        }
    })
}

/// Sign-extend or mask `x` (a raw unsigned value of `size` bytes, or any
/// integer) to an integer kind.
fn wrap_text(x: String, k: Scalar) -> String {
    match k {
        Scalar::Int { size: 0, .. } => x,
        Scalar::Int { size, signed } => {
            let bits = 8 * size as u32;
            let mask = (1i64 << bits) - 1;
            if signed {
                let half = 1i64 << (bits - 1);
                format!("({} ^ {half}) - {half}", group(format!("{} & {mask}", group(x))))
            } else {
                format!("{} & {mask}", group(x))
            }
        }
        Scalar::Fixed => wrap_text(x, Scalar::Int { size: 4, signed: true }),
        _ => x,
    }
}

fn lower(e: &CExpr) -> Result<String, String> {
    const FLOAT: &str = "Float values are compared by the debugger";
    const STRING: &str = "strings are compared by the debugger";
    Ok(match e {
        CExpr::Load(p, k) => match k {
            Scalar::Int { size: 0, .. } => load_text(p, 0)?,
            Scalar::Int { size, signed } => {
                let raw = load_text(p, *size)?;
                if *signed { group(wrap_text(raw, *k)) } else { raw }
            }
            Scalar::Bool => group(format!("{} != 0", load_text(p, 1)?)),
            Scalar::Fixed => group(wrap_text(load_text(p, 4)?, Scalar::Fixed)),
            Scalar::Float => return Err(FLOAT.into()),
            Scalar::Str => return Err(STRING.into()),
        },
        CExpr::Int(v, _) => {
            if *v < 0 {
                format!("(0 - {})", v.unsigned_abs())
            } else {
                format!("{v}")
            }
        }
        CExpr::Real(_) => return Err(FLOAT.into()),
        CExpr::Str(_) => return Err(STRING.into()),
        CExpr::Conv(a, from, to) => {
            let x = lower(a)?;
            match (from, to) {
                (_, Scalar::Float) => return Err(FLOAT.into()),
                (Scalar::Bool, Scalar::Int { .. }) => x,
                (_, Scalar::Fixed) => group(format!("{} << 16", group(x))),
                (_, Scalar::Int { .. }) => group(wrap_text(x, *to)),
                _ => x,
            }
        }
        CExpr::Unary(op, a, k) => {
            let x = group(lower(a)?);
            match op {
                UnOp::Not => format!("(!{x})"),
                UnOp::Neg => group(wrap_text(format!("0 - {x}"), *k)),
                // (zx's `~` masks to 16 bits: use -1 - x.)
                UnOp::BitNot => group(wrap_text(format!("-1 - {x}"), *k)),
            }
        }
        CExpr::Bin(op, a, b, t, _) => {
            if *t == Scalar::Float {
                return Err(FLOAT.into());
            }
            if *t == Scalar::Str {
                return Err(STRING.into());
            }
            if *t == Scalar::Fixed && matches!(op, BinOp::Mul | BinOp::Div | BinOp::Mod) {
                return Err("Fixed multiplication and division are evaluated by the debugger".into());
            }
            let (x, y) = (group(lower(a)?), group(lower(b)?));
            let sym = match op {
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Mod => "%",
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Shl => "<<",
                BinOp::Shr => ">>",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::BitAnd => "&",
                BinOp::BitXor => "^",
                BinOp::BitOr => "|",
                BinOp::And => "&&",
                BinOp::Or => "||",
                BinOp::Xor => return Ok(format!("(({x} != 0) != ({y} != 0))")),
            };
            let raw = format!("{x} {sym} {y}");
            match op {
                BinOp::Mul
                | BinOp::Div
                | BinOp::Mod
                | BinOp::Add
                | BinOp::Sub
                | BinOp::Shl
                | BinOp::BitAnd
                | BinOp::BitXor
                | BinOp::BitOr => group(wrap_text(raw, *t)),
                _ => format!("({raw})"),
            }
        }
    })
}

/// A value computed by [`Cond::eval`].
#[derive(Clone, Debug, PartialEq)]
enum HVal {
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
}

impl HVal {
    fn truthy(&self) -> bool {
        match self {
            HVal::Int(v) => *v != 0,
            HVal::Float(f) => *f != 0.0,
            HVal::Str(s) => !s.is_empty(),
        }
    }
    fn int(&self) -> i64 {
        match self {
            HVal::Int(v) => *v,
            HVal::Float(f) => *f as i64,
            HVal::Str(_) => 0,
        }
    }
    fn float(&self) -> f64 {
        match self {
            HVal::Int(v) => *v as f64,
            HVal::Float(f) => *f,
            HVal::Str(_) => 0.0,
        }
    }
}

fn eval_addr(a: &AddrExpr, regs: &Regs, mem: &dyn Fn(u16) -> u8) -> Result<i64, String> {
    Ok(match a {
        AddrExpr::Abs(v) => *v as i64,
        AddrExpr::Reg(r, o) => {
            (match r {
                FrameReg::Ix => regs.ix,
                FrameReg::Sp => regs.sp,
            }) as i64
                + *o as i64
        }
        AddrExpr::Ptr(p) => eval(p, regs, mem)?.int(),
        AddrExpr::Off(b, o) => eval_addr(b, regs, mem)? + *o as i64,
        AddrExpr::Index(b, i, lo, stride) => eval_addr(b, regs, mem)? + (eval(i, regs, mem)?.int() - *lo as i64) * *stride as i64,
    })
}

fn read_bytes(p: &LPlace, n: usize, regs: &Regs, mem: &dyn Fn(u16) -> u8) -> Result<Vec<u8>, String> {
    Ok(match p {
        LPlace::Mem(a) => {
            let a = eval_addr(a, regs, mem)? as u16;
            (0..n).map(|i| mem(a.wrapping_add(i as u16))).collect()
        }
        LPlace::Regs(names) => names.iter().take(n).map(|r| regs.reg8(r).ok_or(format!("register {r}"))).collect::<Result<_, _>>()?,
        LPlace::Const(b) => (0..n).map(|i| *b.get(i).unwrap_or(&0)).collect(),
    })
}

fn le(b: &[u8]) -> i64 {
    b.iter().enumerate().fold(0i64, |acc, (i, x)| acc | (*x as i64) << (8 * i))
}

fn eval(e: &CExpr, regs: &Regs, mem: &dyn Fn(u16) -> u8) -> Result<HVal, String> {
    Ok(match e {
        CExpr::Load(p, k) => match k {
            Scalar::Int { size: 0, .. } => match p {
                LPlace::Mem(a) => HVal::Int(eval_addr(a, regs, mem)?),
                _ => HVal::Int(0),
            },
            Scalar::Int { size, .. } => HVal::Int(wrap(le(&read_bytes(p, *size as usize, regs, mem)?), *k)),
            Scalar::Bool => HVal::Int((le(&read_bytes(p, 1, regs, mem)?) != 0) as i64),
            Scalar::Fixed => HVal::Int(wrap(le(&read_bytes(p, 4, regs, mem)?), Scalar::Int { size: 4, signed: true })),
            Scalar::Float => {
                let b = read_bytes(p, 5, regs, mem)?;
                HVal::Float(zx_romfp::to_f64([b[0], b[1], b[2], b[3], b[4]]))
            }
            Scalar::Str => {
                let b = read_bytes(p, 2, regs, mem)?;
                let h = le(&b) as u16;
                if h == 0 {
                    HVal::Str(Vec::new())
                } else {
                    let n = mem(h) as u16 | (mem(h.wrapping_add(1)) as u16) << 8;
                    HVal::Str((0..n).map(|i| mem(h.wrapping_add(2 + i))).collect())
                }
            }
        },
        CExpr::Int(v, _) => HVal::Int(*v),
        CExpr::Real(v) => HVal::Float(*v),
        CExpr::Str(s) => HVal::Str(s.clone()),
        CExpr::Conv(a, from, to) => {
            let v = eval(a, regs, mem)?;
            match (from, to) {
                (_, Scalar::Float) if *from == Scalar::Fixed => HVal::Float(v.int() as f64 / 65536.0),
                (_, Scalar::Float) => HVal::Float(v.float()),
                (_, Scalar::Fixed) => HVal::Int(v.int() << 16),
                (_, Scalar::Bool) => HVal::Int(v.truthy() as i64),
                (_, k) => HVal::Int(wrap(v.int(), *k)),
            }
        }
        CExpr::Unary(op, a, k) => {
            let v = eval(a, regs, mem)?;
            match (op, v) {
                (UnOp::Not, v) => HVal::Int(!v.truthy() as i64),
                (UnOp::Neg, HVal::Float(f)) => HVal::Float(-f),
                (UnOp::Neg, v) => HVal::Int(wrap(v.int().wrapping_neg(), fixed_as_int(*k))),
                (UnOp::BitNot, v) => HVal::Int(wrap(-1 - v.int(), *k)),
            }
        }
        CExpr::Bin(op, a, b, t, _) => {
            let x = eval(a, regs, mem)?;
            // Short-circuit like the emulator.
            if *op == BinOp::And && !x.truthy() {
                return Ok(HVal::Int(0));
            }
            if *op == BinOp::Or && x.truthy() {
                return Ok(HVal::Int(1));
            }
            let y = eval(b, regs, mem)?;
            match t {
                Scalar::Float => {
                    let (x, y) = (x.float(), y.float());
                    match op {
                        BinOp::Lt => HVal::Int((x < y) as i64),
                        BinOp::Le => HVal::Int((x <= y) as i64),
                        BinOp::Gt => HVal::Int((x > y) as i64),
                        BinOp::Ge => HVal::Int((x >= y) as i64),
                        BinOp::Eq => HVal::Int((x == y) as i64),
                        BinOp::Ne => HVal::Int((x != y) as i64),
                        BinOp::Add => HVal::Float(x + y),
                        BinOp::Sub => HVal::Float(x - y),
                        BinOp::Mul => HVal::Float(x * y),
                        BinOp::Div => HVal::Float(if y == 0.0 { 0.0 } else { x / y }),
                        _ => return Err("this operator needs integers".into()),
                    }
                }
                Scalar::Str => {
                    let (HVal::Str(x), HVal::Str(y)) = (x, y) else { return Err("string comparison".into()) };
                    let o = x.cmp(&y);
                    HVal::Int(match op {
                        BinOp::Lt => o.is_lt(),
                        BinOp::Le => o.is_le(),
                        BinOp::Gt => o.is_gt(),
                        BinOp::Ge => o.is_ge(),
                        BinOp::Eq => o.is_eq(),
                        _ => o.is_ne(),
                    } as i64)
                }
                _ => {
                    let (x, y) = (x.int(), y.int());
                    let k = fixed_as_int(*t);
                    let w = |v: i64| HVal::Int(wrap(v, k));
                    match op {
                        BinOp::Mul if *t == Scalar::Fixed => w(x.wrapping_mul(y) >> 16),
                        BinOp::Div if *t == Scalar::Fixed => w(if y == 0 { 0 } else { (x << 16) / y }),
                        BinOp::Mul => w(x.wrapping_mul(y)),
                        BinOp::Div => w(if y == 0 { 0 } else { x.wrapping_div(y) }),
                        BinOp::Mod => w(if y == 0 { 0 } else { x.wrapping_rem(y) }),
                        BinOp::Add => w(x.wrapping_add(y)),
                        BinOp::Sub => w(x.wrapping_sub(y)),
                        BinOp::Shl => w(x << (y & 63)),
                        BinOp::Shr => w(x >> (y & 63)),
                        BinOp::BitAnd => w(x & y),
                        BinOp::BitXor => w(x ^ y),
                        BinOp::BitOr => w(x | y),
                        BinOp::Lt => HVal::Int((x < y) as i64),
                        BinOp::Le => HVal::Int((x <= y) as i64),
                        BinOp::Gt => HVal::Int((x > y) as i64),
                        BinOp::Ge => HVal::Int((x >= y) as i64),
                        BinOp::Eq => HVal::Int((x == y) as i64),
                        BinOp::Ne => HVal::Int((x != y) as i64),
                        BinOp::And => HVal::Int((x != 0 && y != 0) as i64),
                        BinOp::Or => HVal::Int((x != 0 || y != 0) as i64),
                        BinOp::Xor => HVal::Int(((x != 0) != (y != 0)) as i64),
                    }
                }
            }
        }
    })
}

/// Fixed arithmetic wraps as a signed 32-bit integer.
fn fixed_as_int(k: Scalar) -> Scalar {
    if k == Scalar::Fixed { Scalar::Int { size: 4, signed: true } } else { k }
}

// ------------------------------------------------------------------ watches

/// Registers and memory of the frame an expression is evaluated in.
pub struct Scope<'a> {
    pub regs: Regs,
    pub mem: &'a dyn Fn(u16) -> u8,
    /// An outer frame of the call stack: only PC, SP and IX are known, so
    /// register-held variables are optimised out there.
    pub outer: bool,
}

/// A value for people: a watch, a local, a hover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The expression or name.
    pub name: String,
    pub type_name: String,
    /// The value, or why there is none ("optimised out here").
    pub value: Result<String, String>,
    /// Expandable: what [`expand`] opens.
    pub children: Option<(Ty, Place)>,
}

/// Evaluate an expression in a frame for display. Errors (a syntax
/// error, an unknown name, a value optimised out) are in `value`.
pub fn evaluate(d: &DebugInfo, text: &str, syntax: Syntax, scope: &Scope) -> Shown {
    let name = text.trim().to_string();
    let fail = |e: String| Shown { name: name.clone(), type_name: String::new(), value: Err(e), children: None };
    let e = match parse(text, syntax) {
        Ok(e) => e,
        Err(e) => return fail(e),
    };
    let ctx = Ctx { d, at: Addr::flat(scope.regs.pc), syntax, outer: scope.outer };
    // An lvalue is shown whole (records, arrays); anything else as a
    // computed value.
    if let Ok(r) = ctx.place(&e) {
        return show_place(d, name, &r.ty, &r.place, scope);
    }
    match ctx.value(&e) {
        Ok(v) => {
            let k = kind(&v);
            match eval(&v, &scope.regs, scope.mem) {
                Ok(h) => Shown { name, type_name: scalar_name(k).into(), value: Ok(show_hval(&h, k)), children: None },
                Err(e) => fail(e),
            }
        }
        Err(e) => fail(e),
    }
}

fn scalar_name(k: Scalar) -> &'static str {
    match k {
        Scalar::Int { size: 0, .. } => "integer",
        Scalar::Int { size: 1, signed: true } => "signed char",
        Scalar::Int { size: 1, .. } => "unsigned char",
        Scalar::Int { size: 2, signed: true } => "int",
        Scalar::Int { size: 2, .. } => "unsigned int",
        Scalar::Int { signed: true, .. } => "long",
        Scalar::Int { .. } => "unsigned long",
        Scalar::Bool => "bool",
        Scalar::Fixed => "Fixed",
        Scalar::Float => "Float",
        Scalar::Str => "String",
    }
}

fn show_hval(h: &HVal, k: Scalar) -> String {
    match (h, k) {
        (HVal::Int(v), Scalar::Bool) => if *v != 0 { "true" } else { "false" }.into(),
        (HVal::Int(v), Scalar::Fixed) => crate::fixed_text(*v as i32),
        (HVal::Int(v), _) => v.to_string(),
        (HVal::Float(f), _) => format!("{f}"),
        (HVal::Str(s), _) => format!("\"{}\"", String::from_utf8_lossy(s)),
    }
}

/// Resolve an lvalue's place to concrete memory or bytes.
fn concrete(p: &LPlace, size: usize, scope: &Scope) -> Result<Place, String> {
    Ok(match p {
        LPlace::Mem(a) => Place::Mem(eval_addr(a, &scope.regs, scope.mem)? as u16),
        p => Place::Bytes(read_bytes(p, size, &scope.regs, scope.mem)?),
    })
}

fn place_bytes(p: &Place, n: usize, mem: &dyn Fn(u16) -> u8) -> Vec<u8> {
    match p {
        Place::Mem(a) => (0..n).map(|i| mem(a.wrapping_add(i as u16))).collect(),
        Place::Bytes(b) => (0..n).map(|i| *b.get(i).unwrap_or(&0)).collect(),
    }
}

fn show_place(d: &DebugInfo, name: String, ty: &Ty, p: &LPlace, scope: &Scope) -> Shown {
    let size = ty_size(d, ty).min(4096) as usize;
    match concrete(p, size, scope) {
        Ok(place) => show_value(d, name, ty, &place, scope.mem),
        Err(e) => Shown { name, type_name: type_name(d, ty), value: Err(e), children: None },
    }
}

/// A typed value at a place, for display.
pub fn show_value(d: &DebugInfo, name: String, ty: &Ty, place: &Place, mem: &dyn Fn(u16) -> u8) -> Shown {
    let size = ty_size(d, ty).min(4096) as usize;
    let bytes = place_bytes(place, size, mem);
    let value = match ty {
        Ty::Id(t) => d.format_value_in(*t, &bytes, mem),
        Ty::Sub { elem, dims } => format_sub(d, *elem, dims, &bytes, mem),
    };
    let children = expandable(d, ty, &bytes).then(|| (ty.clone(), place.clone()));
    Shown { name, type_name: type_name(d, ty), value: Ok(value), children }
}

fn format_sub(d: &DebugInfo, elem: TypeId, dims: &[Dim], b: &[u8], mem: &dyn Fn(u16) -> u8) -> String {
    let Some(first) = dims.first() else { return d.format_value_in(elem, b, mem) };
    let stride = (d.size_of(elem) * dims[1..].iter().map(|x| x.count).product::<u32>()) as usize;
    let mut parts = Vec::new();
    for i in 0..(first.count as usize).min(16) {
        let s = &b[(i * stride).min(b.len())..((i + 1) * stride).min(b.len())];
        parts.push(format_sub(d, elem, &dims[1..], s, mem));
    }
    if first.count > 16 {
        parts.push("...".into());
    }
    format!("[{}]", parts.join(", "))
}

fn expandable(d: &DebugInfo, ty: &Ty, bytes: &[u8]) -> bool {
    match ty {
        Ty::Sub { .. } => true,
        Ty::Id(t) => match d.types.get(strip(d, *t) as usize) {
            Some(Type::Struct { .. } | Type::Array { .. }) => true,
            Some(Type::Pointer { to: Some(to) }) => le(&bytes[..bytes.len().min(2)]) != 0 && d.size_of(*to) > 0,
            Some(Type::DynArray { dims, .. }) => crate::dyn_bounds(bytes, *dims).is_some(),
            _ => false,
        },
    }
}

/// The parts of an expandable value: fields, elements (up to 256), the
/// target of a pointer.
pub fn expand(d: &DebugInfo, ty: &Ty, place: &Place, mem: &dyn Fn(u16) -> u8) -> Vec<Shown> {
    let sub = |p: &Place, off: u32| match p {
        Place::Mem(a) => Place::Mem(a.wrapping_add(off as u16)),
        Place::Bytes(b) => Place::Bytes(b.get(off as usize..).unwrap_or(&[]).to_vec()),
    };
    let (elem, dims) = match ty {
        Ty::Sub { elem, dims } => (*elem, dims.clone()),
        Ty::Id(t) => match d.types.get(strip(d, *t) as usize) {
            Some(Type::Array { elem, dims }) => (*elem, dims.clone()),
            Some(Type::Struct { fields, .. }) => {
                return fields.iter().map(|f| show_value(d, f.name.clone(), &Ty::Id(f.ty), &sub(place, f.offset), mem)).collect();
            }
            Some(Type::Pointer { to: Some(to) }) => {
                let b = place_bytes(place, 2, mem);
                let a = le(&b) as u16;
                return vec![show_value(d, format!("*(${a:04X})"), &Ty::Id(*to), &Place::Mem(a), mem)];
            }
            Some(Type::DynArray { elem, dims }) => {
                // The elements are where the descriptor points.
                let b = place_bytes(place, d.size_of(strip(d, *t)) as usize, mem);
                let Some((data, ds)) = crate::dyn_bounds(&b, *dims) else { return Vec::new() };
                return expand(d, &Ty::Sub { elem: *elem, dims: ds }, &Place::Mem(data), mem);
            }
            _ => return Vec::new(),
        },
    };
    let Some(first) = dims.first().copied() else { return Vec::new() };
    let rest: Vec<Dim> = dims[1..].to_vec();
    let ety = if rest.is_empty() { Ty::Id(elem) } else { Ty::Sub { elem, dims: rest } };
    let stride = ty_size(d, &ety);
    (0..first.count.min(256))
        .map(|i| show_value(d, format!("[{}]", first.lo as i64 + i as i64), &ety, &sub(place, i * stride), mem))
        .collect()
}

/// The variables to show in a frame: its scopes' variables, innermost
/// first, then the globals (with `globals`), each with its value or
/// "optimised out".
pub fn locals(d: &DebugInfo, scope: &Scope, globals: bool) -> Vec<Shown> {
    let at = Addr::flat(scope.regs.pc);
    let mut out = Vec::new();
    for (v, loc) in d.visible_variables(at) {
        let var = &d.variables[v as usize];
        let is_global = d.scopes.get(var.scope as usize).is_some_and(|s| matches!(s.kind, crate::ScopeKind::Program | crate::ScopeKind::File));
        if is_global != globals {
            continue;
        }
        let ty = Ty::Id(var.ty);
        let size = ty_size(d, &ty) as usize;
        let place = match loc {
            Location::Static(a) => Ok(LPlace::Mem(AddrExpr::Abs(a.addr))),
            Location::Frame(r, o) => Ok(LPlace::Mem(AddrExpr::Reg(r, o))),
            Location::Regs(_) if scope.outer => Err("optimised out in this frame".to_string()),
            Location::Regs(n) => Ok(LPlace::Regs(n)),
            Location::Const(c) => Ok(LPlace::Const((0..size.max(1)).map(|i| (c >> (8 * i.min(7))) as u8).collect())),
            Location::OptimisedOut => Err("optimised out".to_string()),
        };
        out.push(match place {
            Ok(p) => show_place(d, var.name.clone(), &ty, &p, scope),
            Err(e) => Shown { name: var.name.clone(), type_name: type_name(d, &ty), value: Err(e), children: None },
        });
    }
    out
}

/// The address and size of a variable (or any lvalue expression) at code
/// address `at`, if it is in memory there: what a data breakpoint
/// watches. `regs` gives IX and SP for frame variables.
pub fn address_of(d: &DebugInfo, text: &str, syntax: Syntax, scope: &Scope) -> Result<(u16, u16, Ty), String> {
    let e = parse(text, syntax)?;
    let ctx = Ctx { d, at: Addr::flat(scope.regs.pc), syntax, outer: scope.outer };
    let r = ctx.place(&e)?;
    let size = ty_size(d, &r.ty).max(1);
    match concrete(&r.place, size as usize, scope)? {
        Place::Mem(a) => Ok((a, size.min(0xFFFF) as u16, r.ty)),
        Place::Bytes(_) => Err(format!("{} is in registers here: a data breakpoint needs it in memory (a debug build keeps every variable there)", text.trim())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str, x: Syntax) -> Expr {
        parse(s, x).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    fn name(n: &str) -> Box<Expr> {
        Box::new(Expr::Name(n.into()))
    }

    fn int(v: i64) -> Box<Expr> {
        Box::new(Expr::Int(v, IntLit::default()))
    }

    #[test]
    fn c_precedence_and_postfix() {
        assert_eq!(
            p("a + b * 2 == c && !d", Syntax::C),
            Expr::Binary(
                BinOp::And,
                Box::new(Expr::Binary(
                    BinOp::Eq,
                    Box::new(Expr::Binary(BinOp::Add, name("a"), Box::new(Expr::Binary(BinOp::Mul, name("b"), int(2))))),
                    name("c")
                )),
                Box::new(Expr::Unary(UnOp::Not, name("d")))
            )
        );
        assert_eq!(
            p("p->pos.x[3]", Syntax::C),
            Expr::Index(Box::new(Expr::Member(Box::new(Expr::Arrow(name("p"), "pos".into())), "x".into())), vec![Expr::Int(3, IntLit::default())])
        );
        assert_eq!(p("*q", Syntax::C), Expr::Deref(name("q")));
        assert_eq!(p("&v", Syntax::C), Expr::AddrOf(name("v")));
        assert_eq!(p("0x1F", Syntax::C), Expr::Int(31, IntLit { hex: true, ..Default::default() }));
        assert_eq!(p("10u", Syntax::C), Expr::Int(10, IntLit { unsigned: true, ..Default::default() }));
        assert_eq!(p("-5", Syntax::C), Expr::Int(-5, IntLit::default()));
        assert_eq!(p("x - -5", Syntax::C), Expr::Binary(BinOp::Sub, name("x"), int(-5)));
        assert_eq!(p("\"a\\n\"", Syntax::C), Expr::Str(b"a\n".to_vec()));
        assert!(parse("f(1)", Syntax::C).unwrap_err().contains("function calls"));
        assert!(parse("a +", Syntax::C).is_err());
        assert!(parse("", Syntax::C).is_err());
    }

    #[test]
    fn basic_syntax() {
        assert_eq!(
            p("lives = 0 AND x > 10", Syntax::Basic),
            Expr::Binary(
                BinOp::And,
                Box::new(Expr::Binary(BinOp::Eq, name("lives"), int(0))),
                Box::new(Expr::Binary(BinOp::Gt, name("x"), int(10)))
            )
        );
        assert_eq!(p("grid(3, 4)", Syntax::Basic), Expr::Index(name("grid"), vec![Expr::Int(3, IntLit::default()), Expr::Int(4, IntLit::default())]));
        assert_eq!(p("name$ <> \"A\"\"B\"", Syntax::Basic), Expr::Binary(BinOp::Ne, name("name$"), Box::new(Expr::Str(b"A\"B".to_vec()))));
        assert_eq!(p("not a or b", Syntax::Basic), Expr::Binary(BinOp::Or, Box::new(Expr::Unary(UnOp::Not, name("a"))), name("b")));
        assert_eq!(p("x MOD 3", Syntax::Basic), Expr::Binary(BinOp::Mod, name("x"), int(3)));
        assert_eq!(p("$FF bAND %101", Syntax::Basic), Expr::Binary(BinOp::BitAnd, Box::new(Expr::Int(255, IntLit { hex: true, ..Default::default() })), int(5)));
        assert_eq!(p("hero.score", Syntax::Basic), Expr::Member(name("hero"), "score".into()));
        assert_eq!(p("@buf", Syntax::Basic), Expr::AddrOf(name("buf")));
    }

    #[test]
    fn groups_never_read_as_memory() {
        assert_eq!(group("IX - 4".into()), "(0 + IX - 4)");
        assert_eq!(group("123".into()), "(0 + 123)");
        assert_eq!(group("peek(IX - 4)".into()), "(peek(IX - 4))");
        assert_eq!(group("hl'".into()), "(hl')");
    }
}
