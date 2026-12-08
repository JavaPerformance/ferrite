//! Lines → labels, statements and classified operands.

use crate::expr::{Expr, describe, parse_expr};
use crate::lex::{Diag, P, Tok, Token, lex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reg {
    A,
    B,
    C,
    D,
    E,
    H,
    L,
    I,
    R,
    F,
    Ixh,
    Ixl,
    Iyh,
    Iyl,
    Bc,
    De,
    Hl,
    Sp,
    Af,
    /// AF'
    AfAlt,
    Ix,
    Iy,
}

impl Reg {
    pub fn from_name(name: &str) -> Option<Reg> {
        let mut buf = [0u8; 4];
        if name.len() > 3 {
            return None;
        }
        for (b, c) in buf.iter_mut().zip(name.bytes()) {
            *b = c.to_ascii_uppercase();
        }
        Some(match &buf[..name.len()] {
            b"A" => Reg::A,
            b"B" => Reg::B,
            b"C" => Reg::C,
            b"D" => Reg::D,
            b"E" => Reg::E,
            b"H" => Reg::H,
            b"L" => Reg::L,
            b"I" => Reg::I,
            b"R" => Reg::R,
            b"F" => Reg::F,
            b"IXH" | b"HX" | b"XH" => Reg::Ixh,
            b"IXL" | b"LX" | b"XL" => Reg::Ixl,
            b"IYH" | b"HY" | b"YH" => Reg::Iyh,
            b"IYL" | b"LY" | b"YL" => Reg::Iyl,
            b"BC" => Reg::Bc,
            b"DE" => Reg::De,
            b"HL" => Reg::Hl,
            b"SP" => Reg::Sp,
            b"AF" => Reg::Af,
            b"AF'" => Reg::AfAlt,
            b"IX" => Reg::Ix,
            b"IY" => Reg::Iy,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Opk {
    Reg(Reg),
    /// (BC) (DE) (HL) (SP) (C)
    Ind(Reg),
    /// (IX+d) / (IY+d) with the column of d; `None` for a bare (IX).
    Idx(Reg, Option<(Expr, usize)>),
    /// (nn)
    Mem(Expr),
    Imm(Expr),
}

#[derive(Clone, Debug)]
pub(crate) struct Operand {
    pub kind: Opk,
    pub col: usize,
    /// Source text, for error messages.
    pub text: String,
}

#[derive(Clone, Debug)]
pub(crate) enum Item {
    Bytes(Vec<u8>),
    Expr(Expr, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DataKind {
    Byte,
    Word,
    /// DZ: bytes, then a terminating 0.
    Zero,
    /// DC: bytes, bit 7 set on the last character of each string.
    Bit7,
}

#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Equ {
        expr: Expr,
        redefinable: bool,
    },
    Org(Expr),
    Data {
        kind: DataKind,
        items: Vec<Item>,
    },
    Space {
        count: Expr,
        fill: Option<Expr>,
    },
    Align {
        n: Expr,
        fill: Option<Expr>,
    },
    Incbin {
        file: String,
        offset: Option<Expr>,
        len: Option<Expr>,
    },
    End(Option<Expr>),
    Ent(Option<Expr>),
    /// `BANK n`: output into 128K RAM bank n at $C000-$FFFF; `ENDBANK`
    /// (`None`): back to main memory. Not a keyword: `bank` in column 1
    /// stays a label.
    Bank(Option<Expr>),
    If(Expr),
    IfDef {
        name: String,
        defined: bool,
    },
    Else,
    Endif,
    Assert(Expr),
    /// `REPT count[,var]` / `DUP`: repeat the lines up to the matching
    /// `ENDR` (`EDUP`, `ENDM`) `count` times; `var` (a redefinable symbol)
    /// counts the repetitions from 0.
    Rept {
        count: Expr,
        var: Option<(String, usize)>,
    },
    Endr,
    /// `mnem` in upper case (SL1/SLI → SLL), `spelled` as written.
    Instr {
        mnem: String,
        spelled: String,
        ops: Vec<Operand>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct Stmt {
    pub kind: Kind,
    pub col: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Line {
    pub label: Option<(String, usize)>,
    /// The line's first statement is (or tried to be) EQU / DEFL / `=`.
    pub is_equ: bool,
    pub stmts: Vec<Stmt>,
    /// Errors in statements that could not be parsed.
    pub errors: Vec<Diag>,
}

pub(crate) const MNEMONICS: &[&str] = &[
    "ADC", "ADD", "AND", "BIT", "CALL", "CCF", "CP", "CPD", "CPDR", "CPI", "CPIR", "CPL", "DAA", "DEC", "DI", "DJNZ",
    "EI", "EX", "EXX", "HALT", "IM", "IN", "INC", "IND", "INDR", "INI", "INIR", "JP", "JR", "LD", "LDD", "LDDR", "LDI",
    "LDIR", "NEG", "NOP", "OR", "OTDR", "OTIR", "OUT", "OUTD", "OUTI", "POP", "PUSH", "RES", "RET", "RETI", "RETN",
    "RL", "RLA", "RLC", "RLCA", "RLD", "RR", "RRA", "RRC", "RRCA", "RRD", "RST", "SBC", "SCF", "SET", "SLA", "SLL",
    "SL1", "SLI", "SRA", "SRL", "SUB", "XOR",
];

pub(crate) const DIRECTIVES: &[&str] = &[
    "ORG", "EQU", "DEFL", "DB", "DEFB", "BYTE", "DM", "DEFM", "DZ", "DC", "DW", "DEFW", "WORD", "DS", "DEFS", "BLOCK",
    "INCBIN", "BINARY", "ALIGN", "END", "ENT", "IF", "IFDEF", "IFNDEF", "ELSE", "ENDIF", "ASSERT", "REPT", "DUP",
    "ENDR", "EDUP", "ENDM",
];

pub(crate) fn is_keyword(upper: &str) -> bool {
    MNEMONICS.contains(&upper) || DIRECTIVES.contains(&upper)
}

fn ident(t: Option<&Token>) -> Option<&str> {
    match t.map(|t| &t.tok) {
        Some(Tok::Ident(s)) => Some(s),
        _ => None,
    }
}

/// Split at top-level occurrences of `sep` (outside parentheses).
fn split(toks: &[Token], sep: P) -> Vec<&[Token]> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut from = 0;
    for (i, t) in toks.iter().enumerate() {
        match t.tok {
            Tok::P(P::LParen) => depth += 1,
            Tok::P(P::RParen) => depth -= 1,
            Tok::P(p) if p == sep && depth <= 0 => {
                parts.push(&toks[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&toks[from..]);
    parts
}

/// Comma-separated operand slices; an empty list gives no slices.
fn operands(toks: &[Token], col: usize) -> Result<Vec<&[Token]>, Diag> {
    if toks.is_empty() {
        return Ok(Vec::new());
    }
    let parts = split(toks, P::Comma);
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() {
            let at = if i == 0 { toks[0].start } else { parts[i - 1].last().map_or(col, |t| t.end) };
            return Err(Diag::new(at, "missing operand"));
        }
    }
    Ok(parts)
}

fn end_of(toks: &[Token], dflt: usize) -> usize {
    toks.last().map_or(dflt, |t| t.end)
}

fn expr_of(toks: &[Token], col: usize) -> Result<Expr, Diag> {
    if toks.is_empty() {
        return Err(Diag::new(col, "expected an expression"));
    }
    parse_expr(toks, end_of(toks, col))
}

/// Index of the parenthesis matching the `(` at 0.
fn matching_paren(toks: &[Token]) -> Option<usize> {
    let mut depth = 0;
    for (i, t) in toks.iter().enumerate() {
        match t.tok {
            Tok::P(P::LParen) => depth += 1,
            Tok::P(P::RParen) => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn operand(toks: &[Token], chars: &[char]) -> Result<Operand, Diag> {
    let col = toks[0].start;
    let text: String = chars[col..end_of(toks, col)].iter().collect();
    let kind = classify(toks)?;
    Ok(Operand { kind, col, text })
}

fn classify(toks: &[Token]) -> Result<Opk, Diag> {
    let mut depth = 0;
    for t in toks {
        match t.tok {
            Tok::P(P::LParen) => depth += 1,
            Tok::P(P::RParen) if depth == 0 => return Err(Diag::new(t.start, "unexpected ')'")),
            Tok::P(P::RParen) => depth -= 1,
            _ => {}
        }
    }
    if depth > 0 {
        return Err(Diag::new(end_of(toks, 0), "missing ')'"));
    }
    if let [Token { tok: Tok::Ident(n), .. }] = toks
        && let Some(r) = Reg::from_name(n)
    {
        return Ok(Opk::Reg(r));
    }
    if toks[0].tok == Tok::P(P::LParen) && matching_paren(toks) == Some(toks.len() - 1) {
        let inner = &toks[1..toks.len() - 1];
        let col = toks[0].end;
        if let [Token { tok: Tok::Ident(n), start, .. }] = inner
            && let Some(r) = Reg::from_name(n)
        {
            return match r {
                Reg::Bc | Reg::De | Reg::Hl | Reg::Sp | Reg::C => Ok(Opk::Ind(r)),
                Reg::Ix | Reg::Iy => Ok(Opk::Idx(r, None)),
                _ => Err(Diag::new(*start, format!("({n}) is not a Z80 addressing mode"))),
            };
        }
        if let Some(n) = ident(inner.first())
            && let Some(r @ (Reg::Ix | Reg::Iy)) = Reg::from_name(n)
            && matches!(inner.get(1).map(|t| &t.tok), Some(Tok::P(P::Plus | P::Minus)))
        {
            let d = expr_of(&inner[1..], col)?;
            return Ok(Opk::Idx(r, Some((d, inner[1].start))));
        }
        return Ok(Opk::Mem(expr_of(inner, col)?));
    }
    Ok(Opk::Imm(expr_of(toks, toks[0].start)?))
}

fn data_items(args: &[&[Token]]) -> Result<Vec<Item>, Diag> {
    args.iter()
        .map(|a| match a {
            [Token { tok: Tok::Str(s), .. }] => Ok(Item::Bytes(s.clone())),
            _ => Ok(Item::Expr(expr_of(a, a[0].start)?, a[0].start)),
        })
        .collect()
}

fn opt_arg(args: &[&[Token]], i: usize) -> Result<Option<Expr>, Diag> {
    args.get(i).map(|a| expr_of(a, a[0].start)).transpose()
}

fn arg_count(args: &[&[Token]], min: usize, max: usize, name: &str, col: usize) -> Result<(), Diag> {
    if args.len() < min {
        return Err(Diag::new(col, format!("{name} needs {}", if min == 1 { "an operand" } else { "more operands" })));
    }
    if args.len() > max {
        let at = args[max][0].start;
        return Err(Diag::new(
            at,
            match max {
                0 => format!("{name} takes no operands"),
                1 => format!("{name} takes one operand"),
                _ => format!("{name} takes at most {max} operands"),
            },
        ));
    }
    Ok(())
}

/// One statement (a slice between top-level `:` separators).
fn statement(toks: &[Token], chars: &[char]) -> Result<Stmt, Diag> {
    let first = &toks[0];
    let col = first.start;
    let name = match &first.tok {
        Tok::Ident(n) => n.clone(),
        Tok::P(P::Assign) => "=".to_string(),
        t => return Err(Diag::new(col, format!("expected an instruction or directive, found '{}'", describe(t)))),
    };
    let mut upper = name.to_ascii_uppercase();
    // `.org`, `.db` etc. (dotted directive spellings)
    if let Some(d) = upper.strip_prefix('.')
        && DIRECTIVES.contains(&d)
    {
        upper = d.to_string();
    }
    let rest = &toks[1..];
    let after = first.end;
    let args = operands(rest, after)?;
    let one = |args: &[&[Token]]| -> Result<Expr, Diag> {
        arg_count(args, 1, 1, &upper, after)?;
        expr_of(args[0], args[0][0].start)
    };
    let kind = match upper.as_str() {
        "=" | "EQU" | "DEFL" => Kind::Equ { expr: one(&args)?, redefinable: upper != "EQU" },
        "ORG" => Kind::Org(one(&args)?),
        "DB" | "DEFB" | "BYTE" | "DM" | "DEFM" | "DZ" | "DC" | "DW" | "DEFW" | "WORD" => {
            arg_count(&args, 1, usize::MAX, &upper, after)?;
            let kind = match upper.as_str() {
                "DW" | "DEFW" | "WORD" => DataKind::Word,
                "DZ" => DataKind::Zero,
                "DC" => DataKind::Bit7,
                _ => DataKind::Byte,
            };
            Kind::Data { kind, items: data_items(&args)? }
        }
        "DS" | "DEFS" | "BLOCK" => {
            arg_count(&args, 1, 2, &upper, after)?;
            Kind::Space { count: expr_of(args[0], args[0][0].start)?, fill: opt_arg(&args, 1)? }
        }
        "ALIGN" => {
            arg_count(&args, 1, 2, &upper, after)?;
            Kind::Align { n: expr_of(args[0], args[0][0].start)?, fill: opt_arg(&args, 1)? }
        }
        "INCBIN" | "BINARY" => {
            arg_count(&args, 1, 3, &upper, after)?;
            let file = match args[0] {
                [Token { tok: Tok::Str(s), .. }] => s.iter().map(|&b| b as char).collect(),
                a => return Err(Diag::new(a[0].start, "INCBIN needs a file name in quotes")),
            };
            Kind::Incbin { file, offset: opt_arg(&args, 1)?, len: opt_arg(&args, 2)? }
        }
        "END" | "ENT" => {
            arg_count(&args, 0, 1, &upper, after)?;
            let e = opt_arg(&args, 0)?;
            if upper == "END" { Kind::End(e) } else { Kind::Ent(e) }
        }
        "BANK" => Kind::Bank(Some(one(&args)?)),
        "ENDBANK" => {
            arg_count(&args, 0, 0, &upper, after)?;
            Kind::Bank(None)
        }
        "IF" => Kind::If(one(&args)?),
        "IFDEF" | "IFNDEF" => {
            arg_count(&args, 1, 1, &upper, after)?;
            match args[0] {
                [Token { tok: Tok::Ident(n), .. }] => Kind::IfDef { name: n.clone(), defined: upper == "IFDEF" },
                a => return Err(Diag::new(a[0].start, format!("{upper} needs a symbol name"))),
            }
        }
        "ELSE" => {
            arg_count(&args, 0, 0, &upper, after)?;
            Kind::Else
        }
        "ENDIF" => {
            arg_count(&args, 0, 0, &upper, after)?;
            Kind::Endif
        }
        "ASSERT" => Kind::Assert(one(&args)?),
        "REPT" | "DUP" => {
            arg_count(&args, 1, 2, &upper, after)?;
            let var = match args.get(1) {
                None => None,
                Some([Token { tok: Tok::Ident(n), start, .. }]) if Reg::from_name(n).is_none() => Some((n.clone(), *start)),
                Some(a) => return Err(Diag::new(a[0].start, format!("{upper}: the counter must be a symbol name"))),
            };
            Kind::Rept { count: expr_of(args[0], args[0][0].start)?, var }
        }
        "ENDR" | "EDUP" | "ENDM" => {
            arg_count(&args, 0, 0, &upper, after)?;
            Kind::Endr
        }
        m if MNEMONICS.contains(&m) => {
            let ops = args.iter().map(|a| operand(a, chars)).collect::<Result<Vec<_>, _>>()?;
            let mnem = match m {
                "SL1" | "SLI" => "SLL".to_string(),
                _ => m.to_string(),
            };
            Kind::Instr { mnem, spelled: name, ops }
        }
        _ => {
            if matches!(rest.first().map(|t| &t.tok), Some(Tok::Ident(n)) if is_keyword(&n.to_ascii_uppercase())) {
                return Err(Diag::new(
                    col,
                    format!("unknown instruction '{name}' (a label must start in column 1 or end with ':')"),
                ));
            }
            return Err(Diag::new(col, format!("unknown instruction or directive '{name}'")));
        }
    };
    Ok(Stmt { kind, col })
}

/// Parse one source line. A tokenizer error is returned as `Err`; errors in
/// individual statements are collected in `Line::errors`.
pub(crate) fn parse_line(text: &str) -> Result<Line, Diag> {
    let chars: Vec<char> = text.chars().collect();
    let toks = lex(&chars)?;
    let mut line = Line::default();
    let mut i = 0;
    if let Some(Token { tok: Tok::Ident(name), start, .. }) = toks.first() {
        let next = toks.get(1).map(|t| &t.tok);
        let equ = matches!(next, Some(Tok::P(P::Assign)))
            || matches!(next, Some(Tok::Ident(n)) if n.eq_ignore_ascii_case("EQU") || n.eq_ignore_ascii_case("DEFL"));
        let colon = matches!(next, Some(Tok::P(P::Colon)));
        if colon || equ || (*start == 0 && !is_keyword(&name.to_ascii_uppercase())) {
            if Reg::from_name(name).is_some() {
                return Err(Diag::new(*start, format!("{name} is a register name and cannot be a label")));
            }
            line.label = Some((name.clone(), *start));
            i = if colon { 2 } else { 1 };
        }
    }
    let body = &toks[i..];
    line.is_equ = matches!(body.first().map(|t| &t.tok), Some(Tok::P(P::Assign)))
        || matches!(ident(body.first()), Some(n) if n.eq_ignore_ascii_case("EQU") || n.eq_ignore_ascii_case("DEFL"));
    for part in split(body, P::Colon) {
        if part.is_empty() {
            continue;
        }
        match statement(part, &chars) {
            Ok(s) => line.stmts.push(s),
            Err(d) => {
                // Keep conditional nesting intact when its expression is bad.
                if let Some(n) = ident(part.first()) {
                    let u = n.to_ascii_uppercase();
                    if u == "IF" || u == "IFDEF" || u == "IFNDEF" {
                        line.stmts.push(Stmt { kind: Kind::If(Expr::Num(0)), col: part[0].start });
                    }
                    if u == "REPT" || u == "DUP" {
                        line.stmts.push(Stmt { kind: Kind::Rept { count: Expr::Num(0), var: None }, col: part[0].start });
                    }
                }
                line.errors.push(d);
            }
        }
    }
    if line.is_equ && line.stmts.len() > 1 {
        line.errors.push(Diag::new(line.stmts[1].col, "nothing may follow EQU on the same line"));
        line.stmts.truncate(1);
    }
    Ok(line)
}
