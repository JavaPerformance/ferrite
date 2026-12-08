//! Expressions: parsing (precedence climbing) and evaluation.

use crate::lex::{Diag, P, Tok, Token};

#[derive(Clone, Debug)]
pub(crate) enum Expr {
    Num(i64),
    /// `$`
    Here,
    /// A symbol as written (local names start with `.`), with its column.
    Sym(String, usize),
    Un(Un, Box<Expr>),
    /// Operator, operands, column of the operator.
    Bin(Bin, Box<Expr>, Box<Expr>, usize),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Un {
    Neg,
    Not,
    LNot,
    High,
    Low,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Bin {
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
    And,
    Xor,
    Or,
    LAnd,
    LOr,
}

/// Register names (case-insensitive): reserved, never symbols.
pub(crate) fn is_register(name: &str) -> bool {
    crate::parse::Reg::from_name(name).is_some()
}

fn binop(t: &Tok) -> Option<(Bin, u8)> {
    let Tok::P(p) = t else { return None };
    Some(match p {
        P::OrOr => (Bin::LOr, 1),
        P::AndAnd => (Bin::LAnd, 2),
        P::Pipe => (Bin::Or, 3),
        P::Caret => (Bin::Xor, 4),
        P::Amp => (Bin::And, 5),
        P::EqEq | P::Assign => (Bin::Eq, 6),
        P::Ne => (Bin::Ne, 6),
        P::Lt => (Bin::Lt, 7),
        P::Le => (Bin::Le, 7),
        P::Gt => (Bin::Gt, 7),
        P::Ge => (Bin::Ge, 7),
        P::Shl => (Bin::Shl, 8),
        P::Shr => (Bin::Shr, 8),
        P::Plus => (Bin::Add, 9),
        P::Minus => (Bin::Sub, 9),
        P::Star => (Bin::Mul, 10),
        P::Slash => (Bin::Div, 10),
        P::Percent => (Bin::Mod, 10),
        _ => return None,
    })
}

/// Printable form of a token for error messages.
pub(crate) fn describe(t: &Tok) -> String {
    match t {
        Tok::Ident(s) => s.clone(),
        Tok::Num(n) => n.to_string(),
        Tok::Str(_) => "string".into(),
        Tok::Dollar => "$".into(),
        Tok::P(p) => match p {
            P::LParen => "(",
            P::RParen => ")",
            P::Comma => ",",
            P::Colon => ":",
            P::Plus => "+",
            P::Minus => "-",
            P::Star => "*",
            P::Slash => "/",
            P::Percent => "%",
            P::Amp => "&",
            P::Pipe => "|",
            P::Caret => "^",
            P::Tilde => "~",
            P::Bang => "!",
            P::Shl => "<<",
            P::Shr => ">>",
            P::Lt => "<",
            P::Le => "<=",
            P::Gt => ">",
            P::Ge => ">=",
            P::Assign => "=",
            P::EqEq => "==",
            P::Ne => "!=",
            P::AndAnd => "&&",
            P::OrOr => "||",
        }
        .into(),
    }
}

struct Parser<'a> {
    t: &'a [Token],
    i: usize,
    /// Column just after the expression, for "expected ..." at the end.
    end: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i).map(|t| &t.tok)
    }

    fn col(&self) -> usize {
        self.t.get(self.i).map_or(self.end, |t| t.start)
    }

    fn expr(&mut self, min_prec: u8) -> Result<Expr, Diag> {
        let mut lhs = self.unary()?;
        while let Some((op, prec)) = self.peek().and_then(binop) {
            if prec < min_prec {
                break;
            }
            let col = self.col();
            self.i += 1;
            let rhs = self.expr(prec + 1)?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs), col);
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, Diag> {
        let op = match self.peek() {
            Some(Tok::P(P::Minus)) => Some(Un::Neg),
            Some(Tok::P(P::Plus)) => {
                self.i += 1;
                return self.unary();
            }
            Some(Tok::P(P::Tilde)) => Some(Un::Not),
            Some(Tok::P(P::Bang)) => Some(Un::LNot),
            Some(Tok::Ident(n)) if n.eq_ignore_ascii_case("HIGH") || n.eq_ignore_ascii_case("LOW") => {
                // A function only when an operand follows; otherwise a symbol.
                let operand_follows = matches!(
                    self.t.get(self.i + 1).map(|t| &t.tok),
                    Some(
                        Tok::Ident(_)
                            | Tok::Num(_)
                            | Tok::Str(_)
                            | Tok::Dollar
                            | Tok::P(P::LParen | P::Minus | P::Plus | P::Tilde | P::Bang)
                    )
                );
                operand_follows.then(|| if n.eq_ignore_ascii_case("HIGH") { Un::High } else { Un::Low })
            }
            _ => None,
        };
        if let Some(op) = op {
            self.i += 1;
            let e = self.unary()?;
            return Ok(Expr::Un(op, Box::new(e)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, Diag> {
        let col = self.col();
        let Some(tok) = self.peek().cloned() else {
            return Err(Diag::new(col, "expected an expression"));
        };
        self.i += 1;
        match tok {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Dollar => Ok(Expr::Here),
            Tok::Str(s) => match s.as_slice() {
                [b] => Ok(Expr::Num(*b as i64)),
                _ => Err(Diag::new(col, "a string in an expression must be exactly one character")),
            },
            Tok::Ident(name) => {
                if is_register(&name) {
                    Err(Diag::new(col, format!("register {name} cannot be used in an expression")))
                } else {
                    Ok(Expr::Sym(name, col))
                }
            }
            Tok::P(P::LParen) => {
                let e = self.expr(0)?;
                if self.peek() != Some(&Tok::P(P::RParen)) {
                    return Err(Diag::new(self.col(), "missing ')'"));
                }
                self.i += 1;
                Ok(e)
            }
            other => Err(Diag::new(col, format!("expected an expression, found '{}'", describe(&other)))),
        }
    }
}

/// Parse a whole token slice as one expression. `end` is the column after
/// the slice (for errors about a missing operand at the end).
pub(crate) fn parse_expr(toks: &[Token], end: usize) -> Result<Expr, Diag> {
    let mut p = Parser { t: toks, i: 0, end };
    let e = p.expr(0)?;
    if let Some(t) = toks.get(p.i) {
        return Err(Diag::new(t.start, format!("unexpected '{}' in expression", describe(&t.tok))));
    }
    Ok(e)
}

/// Symbol lookup and `$` for evaluation.
pub(crate) trait Scope {
    fn symbol(&self, name: &str, col: usize) -> Result<i64, Diag>;
    fn here(&self) -> i64;
}

/// Evaluate with 64-bit integer arithmetic (wrapping). Comparisons and
/// logical operators give 1 or 0.
pub(crate) fn eval(e: &Expr, s: &dyn Scope) -> Result<i64, Diag> {
    Ok(match e {
        Expr::Num(n) => *n,
        Expr::Here => s.here(),
        Expr::Sym(name, col) => s.symbol(name, *col)?,
        Expr::Un(op, a) => {
            let a = eval(a, s)?;
            match op {
                Un::Neg => a.wrapping_neg(),
                Un::Not => !a,
                Un::LNot => (a == 0) as i64,
                Un::High => (a >> 8) & 0xFF,
                Un::Low => a & 0xFF,
            }
        }
        Expr::Bin(op, a, b, col) => {
            let a = eval(a, s)?;
            let b = eval(b, s)?;
            match op {
                Bin::Mul => a.wrapping_mul(b),
                Bin::Div | Bin::Mod if b == 0 => return Err(Diag::new(*col, "division by zero")),
                Bin::Div => a.wrapping_div(b),
                Bin::Mod => a.wrapping_rem(b),
                Bin::Add => a.wrapping_add(b),
                Bin::Sub => a.wrapping_sub(b),
                Bin::Shl | Bin::Shr if b < 0 => return Err(Diag::new(*col, "negative shift count")),
                Bin::Shl => {
                    if b >= 64 {
                        0
                    } else {
                        a << b
                    }
                }
                Bin::Shr => a >> b.min(63),
                Bin::Lt => (a < b) as i64,
                Bin::Le => (a <= b) as i64,
                Bin::Gt => (a > b) as i64,
                Bin::Ge => (a >= b) as i64,
                Bin::Eq => (a == b) as i64,
                Bin::Ne => (a != b) as i64,
                Bin::And => a & b,
                Bin::Xor => a ^ b,
                Bin::Or => a | b,
                Bin::LAnd => (a != 0 && b != 0) as i64,
                Bin::LOr => (a != 0 || b != 0) as i64,
            }
        }
    })
}
