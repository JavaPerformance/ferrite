//! Tokenised Sinclair BASIC to an AST, following the ROM's syntax rules
//! (SCANNING priorities, NEXT-CHAR skipping, statement numbering).

use std::collections::HashMap;

use crate::romfp;
use crate::tokens::*;
use crate::CompileError;

// ------------------------------------------------------------ AST

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumFn {
    Sin,
    Cos,
    Tan,
    Asn,
    Acs,
    Atn,
    Ln,
    Exp,
    Int,
    Sqr,
    Sgn,
    Abs,
    Peek,
    In,
    Usr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrNumFn {
    Code,
    Val,
    Len,
    UsrStr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumStrFn {
    Str,
    Chr,
}

/// One item inside a subscript/slice bracket.
#[derive(Clone, Debug)]
pub enum SubItem {
    /// A plain expression.
    Expr(Expr),
    /// `a TO b` with either side optional.
    Range(Option<Expr>, Option<Expr>),
}

#[derive(Clone, Debug)]
pub enum Expr {
    Num(f64),
    Str(Vec<u8>),
    /// Simple numeric variable (slot).
    NumVar(u32),
    /// Numeric array element.
    NumArr(u8, Vec<Expr>),
    /// String variable with subscript/slice groups (may be empty).
    StrVar(u8, Vec<Vec<SubItem>>),
    /// Slicing applied to a string expression: groups of one item each
    /// (an empty group is `()`).
    Slice(Box<Expr>, Vec<Vec<SubItem>>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    /// String binary: Add (concatenation) or a comparison.
    SBin(BinOp, Box<Expr>, Box<Expr>),
    /// `a$ AND n`.
    SAnd(Box<Expr>, Box<Expr>),
    Fn(NumFn, Box<Expr>),
    StrNum(StrNumFn, Box<Expr>),
    NumStr(NumStrFn, Box<Expr>),
    ValStr(Box<Expr>),
    Rnd,
    Pi,
    Inkey,
    Point(Box<Expr>, Box<Expr>),
    Attr(Box<Expr>, Box<Expr>),
    Screen(Box<Expr>, Box<Expr>),
    /// FN call: index of the DEF (None: no DEF FN found -> report P at run
    /// time), arguments.
    Call(Option<usize>, bool, Vec<Expr>),
    /// A DEF FN parameter inside its body.
    Param(usize, bool),
}

impl Expr {
    pub fn is_str(&self) -> bool {
        match self {
            Expr::Str(_)
            | Expr::StrVar(..)
            | Expr::Slice(..)
            | Expr::SBin(BinOp::Add, ..)
            | Expr::SAnd(..)
            | Expr::NumStr(..)
            | Expr::ValStr(_)
            | Expr::Inkey
            | Expr::Screen(..) => true,
            Expr::Call(_, s, _) => *s,
            Expr::Param(_, s) => *s,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Ink,
    Paper,
    Flash,
    Bright,
    Inverse,
    Over,
}

#[derive(Clone, Debug)]
pub enum PrintItem {
    Expr(Expr),
    /// `,` `;` `'`
    Comma,
    Semi,
    Apos,
    At(Expr, Expr),
    Tab(Expr),
    Colour(Colour, Expr),
    Stream(Expr),
}

#[derive(Clone, Debug)]
pub enum LValue {
    Num(u32),
    NumArr(u8, Vec<Expr>),
    Str(u8, Vec<Vec<SubItem>>),
}

#[derive(Clone, Debug)]
pub enum InputItem {
    /// Printed like a PRINT item (strings, AT, TAB, colours, separators,
    /// bracketed expressions).
    Print(PrintItem),
    Var(LValue),
    Line(LValue),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Empty,
    Rem,
    Let(LValue, Expr),
    Print(Vec<PrintItem>),
    Input(Vec<InputItem>),
    Cls,
    Border(Expr),
    Colour(Colour, Expr),
    Plot(Vec<(Colour, Expr)>, Expr, Expr),
    Draw(Vec<(Colour, Expr)>, Expr, Expr, Option<Expr>),
    Circle(Vec<(Colour, Expr)>, Expr, Expr, Expr),
    /// The statements after THEN follow in the same line.
    If(Expr),
    For { var: u8, slot: u32, from: Expr, to: Expr, step: Option<Expr>, next: Option<Pos> },
    Next { var: u8, slot: Option<u32> },
    GoTo(Expr),
    GoSub(Expr),
    Return,
    Stop,
    Run(Option<Expr>),
    Clear(Option<Expr>),
    DimNum(u8, Vec<Expr>),
    DimStr(u8, Vec<Expr>),
    Read(Vec<LValue>),
    Data,
    Restore(Option<Expr>),
    Randomize(Option<Expr>),
    DefFn,
    Poke(Expr, Expr),
    Out(Expr, Expr),
    Beep(Expr, Expr),
    Pause(Expr),
    Continue,
    /// A statement the native compiler does not support (it is reported
    /// when compiling).
    Unsupported(String),
}

/// A statement position: index into `Program::lines`, statement number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pos {
    pub line: usize,
    pub stmt: u8,
}

#[derive(Clone, Debug)]
pub struct Statement {
    pub number: u8,
    pub stmt: Stmt,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub number: u16,
    pub stmts: Vec<Statement>,
}

#[derive(Clone, Debug)]
pub struct DefFn {
    pub name: u8,
    pub is_str: bool,
    pub params: Vec<(u8, bool)>,
    pub body: Option<Expr>,
    pub line: u16,
}

#[derive(Clone, Debug)]
pub struct DataItem {
    pub expr: Option<Expr>,
    /// Index into `lines`.
    #[allow(dead_code)]
    pub line: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Symbols {
    pub num_names: Vec<String>,
    pub num_index: HashMap<String, u32>,
    /// Letters used as FOR control variables.
    pub for_letters: [bool; 26],
    pub num_arrays: [bool; 26],
    pub str_vars: [bool; 26],
}

impl Symbols {
    pub fn num_slot(&mut self, name: &str) -> u32 {
        if let Some(&s) = self.num_index.get(name) {
            return s;
        }
        let s = self.num_names.len() as u32;
        self.num_names.push(name.to_string());
        self.num_index.insert(name.to_string(), s);
        s
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub lines: Vec<Line>,
    pub syms: Symbols,
    pub defs: Vec<DefFn>,
    pub data: Vec<DataItem>,
    /// First DATA item index at or after each line (len = lines.len()+1).
    pub data_from_line: Vec<usize>,
}

impl Program {
    /// Index of the first line with number >= n.
    pub fn line_at_or_after(&self, n: u32) -> Option<usize> {
        let i = self.lines.partition_point(|l| (l.number as u32) < n);
        if i < self.lines.len() { Some(i) } else { None }
    }
}

// ------------------------------------------------------------ cursor

/// Byte cursor over one line's tokens, with NEXT-CHAR's skipping.
pub(crate) struct Cur<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Cur<'a> {
    /// Skip codes the ROM's SKIP-OVER passes by.
    fn skip(&mut self) {
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c >= 0x21 || c == 0x0D {
                break;
            }
            match c {
                0x10..=0x15 => self.i += 2,
                0x16 | 0x17 => self.i += 3,
                _ => self.i += 1,
            }
        }
    }

    /// RST 18: the current significant character (0x0D at the end).
    fn peek(&mut self) -> u8 {
        self.skip();
        *self.b.get(self.i).unwrap_or(&0x0D)
    }

    /// RST 20: advance past the current character.
    fn next(&mut self) -> u8 {
        self.skip();
        self.i += 1;
        self.peek()
    }

    fn at_end(&mut self) -> bool {
        matches!(self.peek(), 0x0D | b':')
    }
}

// ------------------------------------------------------------ parser

pub struct Parser<'p> {
    pub syms: &'p mut Symbols,
    depth: u32,
    /// DEF FN names -> definitions, found by a ROM-like search.
    def_lookup: &'p HashMap<(u8, bool), usize>,
    /// Inside a DEF FN body: its parameters.
    params: Option<Vec<(u8, bool)>>,
    #[allow(dead_code)]
    line: u16,
    #[allow(dead_code)]
    stmt: u8,
}

type PResult<T> = Result<T, String>;

fn letter_index(c: u8) -> u8 {
    (c | 0x20) - b'a'
}

fn is_alpha(c: u8) -> bool {
    c.is_ascii_alphabetic()
}

impl<'p> Parser<'p> {
    fn err<T>(&self, m: &str) -> PResult<T> {
        Err(m.to_string())
    }

    fn expect(&self, c: &mut Cur, ch: u8) -> PResult<()> {
        if c.peek() != ch {
            return self.err("C Nonsense in BASIC");
        }
        c.next();
        Ok(())
    }

    // ---------------------------------------------- expressions

    pub fn expr(&mut self, c: &mut Cur) -> PResult<Expr> {
        self.expr_prio(c, 0)
    }

    fn num_expr(&mut self, c: &mut Cur) -> PResult<Expr> {
        let e = self.expr(c)?;
        if e.is_str() {
            return self.err("C Nonsense in BASIC");
        }
        Ok(e)
    }

    fn binop(ch: u8) -> Option<(BinOp, u8)> {
        Some(match ch {
            b'+' => (BinOp::Add, 6),
            b'-' => (BinOp::Sub, 6),
            b'*' => (BinOp::Mul, 8),
            b'/' => (BinOp::Div, 8),
            0x5E => (BinOp::Pow, 10),
            b'=' => (BinOp::Eq, 5),
            b'>' => (BinOp::Gt, 5),
            b'<' => (BinOp::Lt, 5),
            T_LE => (BinOp::Le, 5),
            T_GE => (BinOp::Ge, 5),
            T_NE => (BinOp::Ne, 5),
            T_OR => (BinOp::Or, 2),
            T_AND => (BinOp::And, 3),
            _ => return None,
        })
    }

    fn expr_prio(&mut self, c: &mut Cur, min: u8) -> PResult<Expr> {
        self.depth += 1;
        if self.depth > 200 {
            return self.err("4 Out of memory (expression too deeply nested)");
        }
        let r = self.expr_prio_inner(c, min);
        self.depth -= 1;
        r
    }

    fn expr_prio_inner(&mut self, c: &mut Cur, min: u8) -> PResult<Expr> {
        let mut lhs = self.unary(c)?;
        loop {
            let ch = c.peek();
            let Some((op, p)) = Self::binop(ch) else { break };
            if p <= min {
                break;
            }
            c.next();
            let rhs = self.expr_prio(c, p)?;
            lhs = self.combine(op, lhs, rhs)?;
        }
        Ok(lhs)
    }

    fn combine(&self, op: BinOp, l: Expr, r: Expr) -> PResult<Expr> {
        let (ls, rs) = (l.is_str(), r.is_str());
        if !ls {
            if rs {
                return self.err("C Nonsense in BASIC");
            }
            return Ok(Expr::Bin(op, Box::new(l), Box::new(r)));
        }
        match op {
            BinOp::And => {
                if rs {
                    return self.err("C Nonsense in BASIC");
                }
                Ok(Expr::SAnd(Box::new(l), Box::new(r)))
            }
            BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Pow | BinOp::Or => self.err("C Nonsense in BASIC"),
            _ => {
                if !rs {
                    return self.err("C Nonsense in BASIC");
                }
                Ok(Expr::SBin(op, Box::new(l), Box::new(r)))
            }
        }
    }

    fn unary(&mut self, c: &mut Cur) -> PResult<Expr> {
        let ch = c.peek();
        match ch {
            b'+' => {
                c.next();
                self.unary(c)
            }
            b'-' => {
                c.next();
                let e = self.expr_prio(c, 9)?;
                if e.is_str() {
                    return self.err("C Nonsense in BASIC");
                }
                Ok(Expr::Neg(Box::new(e)))
            }
            T_NOT => {
                c.next();
                let e = self.expr_prio(c, 4)?;
                if e.is_str() {
                    return self.err("C Nonsense in BASIC");
                }
                Ok(Expr::Not(Box::new(e)))
            }
            T_VALS => {
                c.next();
                let e = self.expr_prio(c, 16)?;
                if !e.is_str() {
                    return self.err("C Nonsense in BASIC");
                }
                Ok(Expr::ValStr(Box::new(e)))
            }
            0xAF..=0xC2 => {
                c.next();
                let e = self.expr_prio(c, 16)?;
                let s = e.is_str();
                let b = Box::new(e);
                let num = |f: NumFn| -> PResult<Expr> {
                    if s { Err("C Nonsense in BASIC".into()) } else { Ok(Expr::Fn(f, b.clone())) }
                };
                match ch {
                    T_CODE | T_VAL | T_LEN => {
                        if !s {
                            return self.err("C Nonsense in BASIC");
                        }
                        let f = match ch {
                            T_CODE => StrNumFn::Code,
                            T_VAL => StrNumFn::Val,
                            _ => StrNumFn::Len,
                        };
                        Ok(Expr::StrNum(f, b))
                    }
                    T_STRS | T_CHRS => {
                        if s {
                            return self.err("C Nonsense in BASIC");
                        }
                        Ok(Expr::NumStr(if ch == T_STRS { NumStrFn::Str } else { NumStrFn::Chr }, b))
                    }
                    T_USR => {
                        if s {
                            Ok(Expr::StrNum(StrNumFn::UsrStr, b))
                        } else {
                            Ok(Expr::Fn(NumFn::Usr, b))
                        }
                    }
                    _ => {
                        let f = match ch {
                            0xB2 => NumFn::Sin,
                            0xB3 => NumFn::Cos,
                            0xB4 => NumFn::Tan,
                            0xB5 => NumFn::Asn,
                            0xB6 => NumFn::Acs,
                            0xB7 => NumFn::Atn,
                            0xB8 => NumFn::Ln,
                            0xB9 => NumFn::Exp,
                            0xBA => NumFn::Int,
                            0xBB => NumFn::Sqr,
                            0xBC => NumFn::Sgn,
                            0xBD => NumFn::Abs,
                            0xBE => NumFn::Peek,
                            _ => NumFn::In,
                        };
                        num(f)
                    }
                }
            }
            _ => {
                let p = self.primary(c)?;
                self.postfix(c, p)
            }
        }
    }

    /// Slicing after a string primary: `(...)` groups.
    fn postfix(&mut self, c: &mut Cur, e: Expr) -> PResult<Expr> {
        if !e.is_str() || c.peek() != b'(' {
            return Ok(e);
        }
        let mut groups = Vec::new();
        while c.peek() == b'(' {
            groups.push(self.sub_group(c)?);
        }
        Ok(match e {
            Expr::StrVar(v, mut g) => {
                g.extend(groups);
                Expr::StrVar(v, g)
            }
            Expr::Slice(inner, mut g) => {
                g.extend(groups);
                Expr::Slice(inner, g)
            }
            other => Expr::Slice(Box::new(other), groups),
        })
    }

    /// `( item, item TO item, ... )`.
    fn sub_group(&mut self, c: &mut Cur) -> PResult<Vec<SubItem>> {
        self.expect(c, b'(')?;
        let mut items = Vec::new();
        if c.peek() == b')' {
            c.next();
            return Ok(items);
        }
        loop {
            let first = if c.peek() == T_TO { None } else { Some(self.num_expr(c)?) };
            if c.peek() == T_TO {
                c.next();
                let second = if matches!(c.peek(), b')' | b',') { None } else { Some(self.num_expr(c)?) };
                items.push(SubItem::Range(first, second));
            } else {
                items.push(SubItem::Expr(first.unwrap()));
            }
            match c.peek() {
                b',' => {
                    c.next();
                }
                b')' => {
                    c.next();
                    break;
                }
                _ => return self.err("C Nonsense in BASIC"),
            }
        }
        Ok(items)
    }

    fn two_coords(&mut self, c: &mut Cur) -> PResult<(Expr, Expr)> {
        self.expect(c, b'(')?;
        let a = self.num_expr(c)?;
        self.expect(c, b',')?;
        let b = self.num_expr(c)?;
        self.expect(c, b')')?;
        Ok((a, b))
    }

    /// The hidden 5-byte number after the decimal text at the cursor.
    fn hidden_number(&self, c: &mut Cur) -> PResult<f64> {
        c.skip();
        let start = c.i;
        let mut j = start;
        while j < c.b.len() && c.b[j] != 0x0E {
            if c.b[j] == 0x0D {
                break;
            }
            j += 1;
        }
        if j + 6 > c.b.len() || c.b[j] != 0x0E {
            // No hidden form (e.g. a hand-made program): convert the text.
            let (n, len) = romfp::dec_to_fp(&c.b[start..], false).map_err(|_| "C Nonsense in BASIC".to_string())?;
            c.i = start + len;
            return Ok(romfp::to_f64(n));
        }
        let mut n = [0u8; 5];
        n.copy_from_slice(&c.b[j + 1..j + 6]);
        c.i = j + 6;
        Ok(romfp::to_f64(n))
    }

    fn primary(&mut self, c: &mut Cur) -> PResult<Expr> {
        let ch = c.peek();
        match ch {
            b'"' => {
                // S-QUOTE: "" inside is one quote
                let mut s = Vec::new();
                let b = c.b;
                let mut i = c.i + 1;
                loop {
                    if i >= b.len() || b[i] == 0x0D {
                        return self.err("C Nonsense in BASIC");
                    }
                    if b[i] == b'"' {
                        if b.get(i + 1) == Some(&b'"') {
                            s.push(b'"');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    s.push(b[i]);
                    i += 1;
                }
                c.i = i;
                Ok(Expr::Str(s))
            }
            b'(' => {
                c.next();
                let e = self.expr(c)?;
                self.expect(c, b')')?;
                Ok(e)
            }
            b'0'..=b'9' | b'.' => Ok(Expr::Num(self.hidden_number(c)?)),
            T_BIN => {
                c.next();
                Ok(Expr::Num(self.hidden_number(c)?))
            }
            T_RND => {
                c.next();
                Ok(Expr::Rnd)
            }
            T_PI => {
                c.next();
                Ok(Expr::Pi)
            }
            T_INKEY => {
                if c.next() == b'#' {
                    return self.err("INKEY$ # not supported natively");
                }
                Ok(Expr::Inkey)
            }
            T_SCREEN | T_ATTR | T_POINT => {
                c.next();
                let (a, b) = self.two_coords(c)?;
                let (a, b) = (Box::new(a), Box::new(b));
                Ok(match ch {
                    T_SCREEN => Expr::Screen(a, b),
                    T_ATTR => Expr::Attr(a, b),
                    _ => Expr::Point(a, b),
                })
            }
            T_FN => self.fn_call(c),
            _ if is_alpha(ch) => self.variable(c),
            _ => self.err("C Nonsense in BASIC"),
        }
    }

    fn fn_call(&mut self, c: &mut Cur) -> PResult<Expr> {
        let name = c.next();
        if !is_alpha(name) {
            return self.err("C Nonsense in BASIC");
        }
        let mut s = false;
        if c.next() == b'$' {
            s = true;
            c.next();
        }
        self.expect(c, b'(')?;
        let mut args = Vec::new();
        if c.peek() != b')' {
            loop {
                args.push(self.expr(c)?);
                if c.peek() == b',' {
                    c.next();
                    continue;
                }
                break;
            }
        }
        self.expect(c, b')')?;
        let def = self.def_lookup.get(&(letter_index(name), s)).copied();
        Ok(Expr::Call(def, s, args))
    }

    /// A variable reference in an expression.
    fn variable(&mut self, c: &mut Cur) -> PResult<Expr> {
        let first = c.peek();
        let l = letter_index(first);
        let second = c.next();
        if second == b'$' {
            c.next();
            if let Some(ps) = &self.params {
                if let Some(i) = ps.iter().position(|&(n, s)| s && n == l) {
                    return Ok(Expr::Param(i, true));
                }
            }
            self.syms.str_vars[l as usize] = true;
            let mut groups = Vec::new();
            while c.peek() == b'(' {
                groups.push(self.sub_group(c)?);
            }
            return Ok(Expr::StrVar(l, groups));
        }
        if second == b'(' {
            self.syms.num_arrays[l as usize] = true;
            let subs = self.num_subscripts(c)?;
            return Ok(Expr::NumArr(l, subs));
        }
        let mut name = String::new();
        name.push((first | 0x20) as char);
        if !c.peek().is_ascii_alphanumeric() {
            if let Some(ps) = &self.params {
                if let Some(i) = ps.iter().position(|&(n, s)| !s && n == l) {
                    return Ok(Expr::Param(i, false));
                }
            }
        }
        while c.peek().is_ascii_alphanumeric() {
            name.push((c.peek() | 0x20) as char);
            c.next();
        }
        Ok(Expr::NumVar(self.syms.num_slot(&name)))
    }

    fn num_subscripts(&mut self, c: &mut Cur) -> PResult<Vec<Expr>> {
        self.expect(c, b'(')?;
        let mut subs = Vec::new();
        loop {
            subs.push(self.num_expr(c)?);
            match c.peek() {
                b',' => {
                    c.next();
                }
                b')' => {
                    c.next();
                    break;
                }
                _ => return self.err("C Nonsense in BASIC"),
            }
        }
        Ok(subs)
    }

    /// A variable as an assignment target (LET, READ, INPUT).
    fn lvalue(&mut self, c: &mut Cur) -> PResult<LValue> {
        let first = c.peek();
        if !is_alpha(first) {
            return self.err("C Nonsense in BASIC");
        }
        let l = letter_index(first);
        let second = c.next();
        if second == b'$' {
            c.next();
            self.syms.str_vars[l as usize] = true;
            let mut groups = Vec::new();
            while c.peek() == b'(' {
                groups.push(self.sub_group(c)?);
            }
            return Ok(LValue::Str(l, groups));
        }
        if second == b'(' {
            self.syms.num_arrays[l as usize] = true;
            return Ok(LValue::NumArr(l, self.num_subscripts(c)?));
        }
        let mut name = String::new();
        name.push((first | 0x20) as char);
        while c.peek().is_ascii_alphanumeric() {
            name.push((c.peek() | 0x20) as char);
            c.next();
        }
        Ok(LValue::Num(self.syms.num_slot(&name)))
    }

    // ---------------------------------------------- statements

    fn colour_of(t: u8) -> Option<Colour> {
        Some(match t {
            0xD9 => Colour::Ink,
            0xDA => Colour::Paper,
            0xDB => Colour::Flash,
            0xDC => Colour::Bright,
            0xDD => Colour::Inverse,
            0xDE => Colour::Over,
            _ => return None,
        })
    }

    fn print_items(&mut self, c: &mut Cur, input: bool) -> PResult<(Vec<PrintItem>, Vec<InputItem>)> {
        let mut items = Vec::new();
        let mut inputs = Vec::new();
        let push = |items: &mut Vec<PrintItem>, inputs: &mut Vec<InputItem>, it: PrintItem| {
            if input {
                inputs.push(InputItem::Print(it));
            } else {
                items.push(it);
            }
        };
        loop {
            let ch = c.peek();
            match ch {
                0x0D | b':' => break,
                b';' => {
                    c.next();
                    push(&mut items, &mut inputs, PrintItem::Semi);
                    continue;
                }
                b',' => {
                    c.next();
                    push(&mut items, &mut inputs, PrintItem::Comma);
                    continue;
                }
                b'\'' => {
                    c.next();
                    push(&mut items, &mut inputs, PrintItem::Apos);
                    continue;
                }
                _ => {}
            }
            // One item, then a separator or the end must follow.
            if ch == T_AT {
                c.next();
                let y = self.num_expr(c)?;
                self.expect(c, b',')?;
                let x = self.num_expr(c)?;
                push(&mut items, &mut inputs, PrintItem::At(y, x));
            } else if ch == T_TAB {
                c.next();
                let n = self.num_expr(c)?;
                push(&mut items, &mut inputs, PrintItem::Tab(n));
            } else if let Some(col) = Self::colour_of(ch) {
                c.next();
                let n = self.num_expr(c)?;
                push(&mut items, &mut inputs, PrintItem::Colour(col, n));
            } else if ch == b'#' {
                c.next();
                let n = self.num_expr(c)?;
                push(&mut items, &mut inputs, PrintItem::Stream(n));
            } else if input {
                // INPUT: variables are input, strings and (expr) printed.
                if ch == T_LINE {
                    c.next();
                    let lv = self.lvalue(c)?;
                    if !matches!(lv, LValue::Str(..)) {
                        return self.err("C Nonsense in BASIC");
                    }
                    inputs.push(InputItem::Line(lv));
                } else if is_alpha(ch) {
                    let lv = self.lvalue(c)?;
                    inputs.push(InputItem::Var(lv));
                } else if ch == b'(' {
                    c.next();
                    let e = self.expr(c)?;
                    self.expect(c, b')')?;
                    inputs.push(InputItem::Print(PrintItem::Expr(e)));
                } else {
                    let e = self.expr(c)?;
                    inputs.push(InputItem::Print(PrintItem::Expr(e)));
                }
            } else {
                let e = self.expr(c)?;
                push(&mut items, &mut inputs, PrintItem::Expr(e));
            }
            if !matches!(c.peek(), 0x0D | b':' | b';' | b',' | b'\'') {
                return self.err("C Nonsense in BASIC");
            }
        }
        Ok((items, inputs))
    }

    fn colour_items(&mut self, c: &mut Cur) -> PResult<Vec<(Colour, Expr)>> {
        let mut v = Vec::new();
        while let Some(col) = Self::colour_of(c.peek()) {
            c.next();
            let e = self.num_expr(c)?;
            v.push((col, e));
            if !matches!(c.peek(), b';' | b',') {
                return self.err("C Nonsense in BASIC");
            }
            c.next();
        }
        Ok(v)
    }

    fn opt_num(&mut self, c: &mut Cur) -> PResult<Option<Expr>> {
        if c.at_end() { Ok(None) } else { Ok(Some(self.num_expr(c)?)) }
    }

    fn two_num(&mut self, c: &mut Cur) -> PResult<(Expr, Expr)> {
        let a = self.num_expr(c)?;
        self.expect(c, b',')?;
        let b = self.num_expr(c)?;
        Ok((a, b))
    }

    /// One statement starting at the command token. Returns the statement
    /// and whether it ends the line (REM, IF's THEN follows).
    fn statement(&mut self, c: &mut Cur) -> PResult<(Stmt, bool)> {
        let cmd = c.peek();
        if cmd < 0xCE {
            return self.err("C Nonsense in BASIC");
        }
        c.next();
        let unsupported = |name: &str| Ok((Stmt::Unsupported(format!("{name} not supported natively")), true));
        let s = match cmd {
            0xEA => return Ok((Stmt::Rem, true)), // REM
            0xF1 => {
                // LET
                let lv = self.lvalue(c)?;
                self.expect(c, b'=')?;
                let e = self.expr(c)?;
                let lv_str = matches!(lv, LValue::Str(..));
                if lv_str != e.is_str() {
                    return self.err("C Nonsense in BASIC");
                }
                Stmt::Let(lv, e)
            }
            0xF5 => Stmt::Print(self.print_items(c, false)?.0), // PRINT
            0xEE => Stmt::Input(self.print_items(c, true)?.1),  // INPUT
            0xFB => Stmt::Cls,
            0xE7 => Stmt::Border(self.num_expr(c)?),
            0xD9..=0xDE => {
                let col = Self::colour_of(cmd).unwrap();
                Stmt::Colour(col, self.num_expr(c)?)
            }
            0xF6 => {
                // PLOT
                let cols = self.colour_items(c)?;
                let (x, y) = self.two_num(c)?;
                Stmt::Plot(cols, x, y)
            }
            0xFC => {
                let cols = self.colour_items(c)?;
                let (x, y) = self.two_num(c)?;
                let a = if c.peek() == b',' {
                    c.next();
                    Some(self.num_expr(c)?)
                } else {
                    None
                };
                Stmt::Draw(cols, x, y, a)
            }
            0xD8 => {
                let cols = self.colour_items(c)?;
                let (x, y) = self.two_num(c)?;
                self.expect(c, b',')?;
                let r = self.num_expr(c)?;
                Stmt::Circle(cols, x, y, r)
            }
            0xFA => {
                // IF
                let e = self.num_expr(c)?;
                self.expect(c, T_THEN)?;
                return Ok((Stmt::If(e), false));
            }
            0xEB => {
                // FOR
                let v = c.peek();
                if !is_alpha(v) {
                    return self.err("C Nonsense in BASIC");
                }
                let n = c.next();
                if n.is_ascii_alphanumeric() || n == b'$' || n == b'(' {
                    return self.err("C Nonsense in BASIC");
                }
                let l = letter_index(v);
                let slot = self.syms.num_slot(&((v | 0x20) as char).to_string());
                self.syms.for_letters[l as usize] = true;
                self.expect(c, b'=')?;
                let from = self.num_expr(c)?;
                self.expect(c, T_TO)?;
                let to = self.num_expr(c)?;
                let step = if c.peek() == T_STEP {
                    c.next();
                    Some(self.num_expr(c)?)
                } else {
                    None
                };
                Stmt::For { var: l, slot, from, to, step, next: None }
            }
            0xF3 => {
                // NEXT
                let v = c.peek();
                if !is_alpha(v) {
                    return self.err("C Nonsense in BASIC");
                }
                let n = c.next();
                if n.is_ascii_alphanumeric() || n == b'$' || n == b'(' {
                    return self.err("C Nonsense in BASIC");
                }
                let l = letter_index(v);
                let name = ((v | 0x20) as char).to_string();
                let slot = self.syms.num_index.get(&name).copied();
                let slot = Some(slot.unwrap_or_else(|| self.syms.num_slot(&name)));
                Stmt::Next { var: l, slot }
            }
            0xEC => Stmt::GoTo(self.num_expr(c)?),
            0xED => Stmt::GoSub(self.num_expr(c)?),
            0xFE => Stmt::Return,
            0xE2 => Stmt::Stop,
            0xF7 => Stmt::Run(self.opt_num(c)?),
            0xFD => Stmt::Clear(self.opt_num(c)?),
            0xE9 => {
                // DIM
                let v = c.peek();
                if !is_alpha(v) {
                    return self.err("C Nonsense in BASIC");
                }
                let l = letter_index(v);
                let n = c.next();
                let is_str = n == b'$';
                if is_str {
                    c.next();
                }
                let dims = self.num_subscripts(c)?;
                if is_str {
                    self.syms.str_vars[l as usize] = true;
                    Stmt::DimStr(l, dims)
                } else {
                    self.syms.num_arrays[l as usize] = true;
                    Stmt::DimNum(l, dims)
                }
            }
            0xE3 => {
                // READ
                let mut v = Vec::new();
                loop {
                    v.push(self.lvalue(c)?);
                    if c.peek() == b',' {
                        c.next();
                        continue;
                    }
                    break;
                }
                Stmt::Read(v)
            }
            0xE4 => {
                // DATA: parsed separately; skip to the statement end
                skip_statement(c);
                Stmt::Data
            }
            0xE5 => Stmt::Restore(self.opt_num(c)?),
            0xF9 => Stmt::Randomize(self.opt_num(c)?),
            0xCE => {
                skip_statement(c);
                Stmt::DefFn
            }
            0xF4 => {
                let (a, b) = self.two_num(c)?;
                Stmt::Poke(a, b)
            }
            0xDF => {
                let (a, b) = self.two_num(c)?;
                Stmt::Out(a, b)
            }
            0xD7 => {
                let (a, b) = self.two_num(c)?;
                Stmt::Beep(a, b)
            }
            0xF2 => Stmt::Pause(self.num_expr(c)?),
            0xE8 => Stmt::Continue,
            0xE0 => return unsupported("LPRINT"),
            0xE1 => return unsupported("LLIST"),
            0xF0 => return unsupported("LIST"),
            0xE6 => return unsupported("NEW"),
            0xF8 => return unsupported("SAVE"),
            0xEF => return unsupported("LOAD"),
            0xD6 => return unsupported("VERIFY"),
            0xD5 => return unsupported("MERGE"),
            0xFF => return unsupported("COPY"),
            0xD3 => return unsupported("OPEN #"),
            0xD4 => return unsupported("CLOSE #"),
            0xCF => return unsupported("CAT"),
            0xD0 => return unsupported("FORMAT"),
            0xD1 => return unsupported("MOVE"),
            0xD2 => return unsupported("ERASE"),
            _ => return self.err("C Nonsense in BASIC"),
        };
        if !c.at_end() {
            return self.err("C Nonsense in BASIC");
        }
        Ok((s, false))
    }

    /// DATA items of one DATA statement (cursor after the token).
    fn data_items(&mut self, c: &mut Cur) -> Vec<Option<Expr>> {
        let mut v = Vec::new();
        loop {
            let start = c.i;
            match self.expr(c) {
                Ok(e) if matches!(c.peek(), b',' | b':' | 0x0D) => v.push(Some(e)),
                _ => {
                    // A bad item: report C when READ reaches it.
                    c.i = start;
                    skip_item(c);
                    v.push(None);
                }
            }
            if c.peek() == b',' {
                c.next();
                continue;
            }
            break;
        }
        v
    }
}

/// Skip to the ':' or 0x0D ending this statement (quotes respected).
fn skip_statement(c: &mut Cur) {
    let mut q = false;
    while c.i < c.b.len() {
        let ch = c.b[c.i];
        if ch == 0x0E {
            c.i += 6;
            continue;
        }
        if ch == b'"' {
            q = !q;
        }
        if !q && (ch == b':' || ch == 0x0D) {
            return;
        }
        c.i += 1;
    }
}

fn skip_item(c: &mut Cur) {
    let mut q = false;
    while c.i < c.b.len() {
        let ch = c.b[c.i];
        if ch == 0x0E {
            c.i += 6;
            continue;
        }
        if ch == b'"' {
            q = !q;
        }
        if !q && (ch == b':' || ch == 0x0D || ch == b',') {
            return;
        }
        c.i += 1;
    }
}

// ------------------------------------------------------------ program

/// Split raw program bytes into (line number, body including 0x0D).
pub fn split_lines(bytes: &[u8]) -> Result<Vec<(u16, &[u8])>, CompileError> {
    let mut v = Vec::new();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if bytes[i] & 0xC0 != 0 {
            break; // end marker / variables
        }
        let num = (bytes[i] as u16) << 8 | bytes[i + 1] as u16;
        let len = bytes[i + 2] as usize | (bytes[i + 3] as usize) << 8;
        let start = i + 4;
        if start + len > bytes.len() || len == 0 {
            return Err(CompileError { line: num, statement: 0, message: "corrupt program line".into() });
        }
        v.push((num, &bytes[start..start + len]));
        i = start + len;
    }
    Ok(v)
}

/// EACH-STMT style scan of a line body for statements starting with token
/// `tok`: returns (statement number, byte offset after the token).
fn statements_starting_with(body: &[u8], tok: u8) -> Vec<(u8, usize)> {
    let mut out = Vec::new();
    let mut c = Cur { b: body, i: 0 };
    let mut stmt: u8 = 1;
    loop {
        if c.peek() == tok {
            out.push((stmt, c.i + 1));
        }
        // scan to the end of the statement (':' or THEN outside quotes)
        let mut q = false;
        loop {
            if c.i >= body.len() {
                return out;
            }
            let ch = body[c.i];
            if ch == 0x0E {
                c.i += 6;
                continue;
            }
            if ch == b'"' {
                q = !q;
            }
            if !q && (ch == b':' || ch == T_THEN) {
                c.i += 1;
                stmt = stmt.wrapping_add(1);
                break;
            }
            if ch == 0x0D {
                return out;
            }
            c.i += 1;
        }
    }
}

/// Parse a whole program.
pub fn parse_program(bytes: &[u8]) -> Result<Program, CompileError> {
    let raw = split_lines(bytes)?;
    let mut syms = Symbols::default();
    // DEF FNs: in program order at statement starts (LOOK-PROG).
    let mut defs: Vec<DefFn> = Vec::new();
    let mut def_lookup: HashMap<(u8, bool), usize> = HashMap::new();
    for &(num, body) in &raw {
        for (_, off) in statements_starting_with(body, T_DEFFN) {
            let mut c = Cur { b: body, i: off };
            let name = c.peek();
            if !is_alpha(name) {
                continue;
            }
            let mut is_str = false;
            if c.next() == b'$' {
                is_str = true;
                c.next();
            }
            let mut params = Vec::new();
            let mut ok = c.peek() == b'(';
            if ok {
                c.next();
                if c.peek() != b')' {
                    loop {
                        let p = c.peek();
                        if !is_alpha(p) {
                            ok = false;
                            break;
                        }
                        // raw bytes: letter, optional '$', then the hidden
                        // 0x0E + 5 bytes the ROM inserted (any content)
                        c.skip();
                        c.i += 1;
                        let mut s = false;
                        if c.b.get(c.i) == Some(&b'$') {
                            s = true;
                            c.i += 1;
                        }
                        if c.b.get(c.i) == Some(&0x0E) {
                            c.i += 6;
                        }
                        params.push((letter_index(p), s));
                        match c.peek() {
                            b',' => {
                                c.next();
                            }
                            b')' => break,
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                    }
                }
                if ok {
                    c.next();
                    ok = c.peek() == b'=';
                    c.next();
                }
            }
            let key = (letter_index(name), is_str);
            let idx = defs.len();
            defs.push(DefFn { name: key.0, is_str, params, body: None, line: num });
            if ok {
                // body parsed below (needs the lookup table complete)
                defs[idx].body = Some(Expr::Num(c.i as f64));
            }
            def_lookup.entry(key).or_insert(idx);
        }
    }
    // Bodies.
    for d in 0..defs.len() {
        let Some(Expr::Num(off)) = defs[d].body.clone() else { continue };
        let line = defs[d].line;
        let body = raw.iter().find(|r| r.0 == line).unwrap().1;
        let mut c = Cur { b: body, i: off as usize };
        let mut p = Parser { syms: &mut syms, depth: 0, def_lookup: &def_lookup, params: Some(defs[d].params.clone()), line, stmt: 0 };
        match p.expr(&mut c) {
            Ok(e) if e.is_str() == defs[d].is_str && c.at_end() => defs[d].body = Some(e),
            _ => defs[d].body = None,
        }
    }
    let mut lines = Vec::with_capacity(raw.len());
    let mut data = Vec::new();
    let mut data_from_line = Vec::with_capacity(raw.len() + 1);
    for (li, &(num, body)) in raw.iter().enumerate() {
        data_from_line.push(data.len());
        let mut c = Cur { b: body, i: 0 };
        let mut stmts = Vec::new();
        let mut number: u8 = 0;
        let mut p = Parser { syms: &mut syms, depth: 0, def_lookup: &def_lookup, params: None, line: num, stmt: 0 };
        loop {
            number = number.wrapping_add(1);
            if number > 127 {
                return Err(CompileError { line: num, statement: number, message: "C Nonsense in BASIC".into() });
            }
            p.stmt = number;
            let ch = c.peek();
            if ch == 0x0D || c.i >= body.len() {
                break;
            }
            if ch == b':' {
                stmts.push(Statement { number, stmt: Stmt::Empty });
                c.next();
                continue;
            }
            if ch == T_DATA {
                c.next();
                for e in p.data_items(&mut c) {
                    data.push(DataItem { expr: e, line: li });
                }
                if !c.at_end() {
                    return Err(CompileError { line: num, statement: number, message: "C Nonsense in BASIC".into() });
                }
                stmts.push(Statement { number, stmt: Stmt::Data });
            } else {
                let (s, ends) = p
                    .statement(&mut c)
                    .map_err(|m| CompileError { line: num, statement: number, message: m })?;
                let is_if = matches!(s, Stmt::If(_));
                stmts.push(Statement { number, stmt: s });
                if ends {
                    break;
                }
                if is_if {
                    // THEN acts as a statement separator
                    continue;
                }
            }
            if c.peek() == b':' {
                c.next();
                if c.peek() == 0x0D {
                    // the ROM counts the empty statement before the end
                    stmts.push(Statement { number: number + 1, stmt: Stmt::Empty });
                    break;
                }
                continue;
            }
            break;
        }
        if stmts.is_empty() {
            stmts.push(Statement { number: 1, stmt: Stmt::Empty });
        }
        lines.push(Line { number: num, stmts });
    }
    data_from_line.push(data.len());
    let mut prog = Program { lines, syms, defs, data, data_from_line };
    resolve_for_next(&mut prog, &raw);
    Ok(prog)
}

/// For each FOR, the statement after the first matching NEXT that follows
/// it in the program text (the ROM's LOOK-PROG search from the FOR).
fn resolve_for_next(prog: &mut Program, raw: &[(u16, &[u8])]) {
    // All NEXT statements in text order with their variable letter.
    let mut nexts: Vec<(usize, u8, u8)> = Vec::new(); // (line idx, stmt, letter)
    for (li, &(_, body)) in raw.iter().enumerate() {
        for (stmt, off) in statements_starting_with(body, T_NEXT) {
            let mut c = Cur { b: body, i: off };
            let v = c.peek() | 0x20;
            if v.is_ascii_lowercase() {
                nexts.push((li, stmt, v - b'a'));
            }
        }
    }
    for li in 0..prog.lines.len() {
        for si in 0..prog.lines[li].stmts.len() {
            let number = prog.lines[li].stmts[si].number;
            if let Stmt::For { var, next, .. } = &mut prog.lines[li].stmts[si].stmt {
                let found = nexts
                    .iter()
                    .find(|&&(nl, ns, nv)| (nl > li || (nl == li && ns > number)) && nv == *var);
                *next = found.map(|&(nl, ns, _)| Pos { line: nl, stmt: ns + 1 });
            }
        }
    }
}

/// Parse an expression at run time (VAL, VAL$, INPUT): numbers may lack
/// their hidden forms, new variable names get slots past the compiled
/// ones (so they read as "not found").
pub fn parse_runtime_expr(bytes: &[u8], syms: &mut Symbols, defs: &[DefFn]) -> Result<Expr, (String, usize)> {
    let mut lookup: HashMap<(u8, bool), usize> = HashMap::new();
    for (i, d) in defs.iter().enumerate() {
        lookup.entry((d.name, d.is_str)).or_insert(i);
    }
    let mut p = Parser { syms, depth: 0, def_lookup: &lookup, params: None, line: 0, stmt: 0 };
    let mut c = Cur { b: bytes, i: 0 };
    let r = p.expr(&mut c);
    c.skip();
    let e = r.map_err(|m| (m, c.i))?;
    if c.peek() != 0x0D {
        return Err(("C Nonsense in BASIC".into(), c.i));
    }
    Ok(e)
}
