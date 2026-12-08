//! For tools (the language service, `crates/zx-lang`): one line's tokens
//! and statements exactly as the assembler reads them. Columns are
//! 0-based character positions (a tab is one column), as in the lexer.
//! Nothing here changes what the assembler does.

use crate::lex::{self, Tok};
use crate::parse::{self, Kind};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// A name: a label, symbol, register, condition, mnemonic or directive.
    Ident,
    Number,
    /// A quoted string or character.
    Str,
    /// `$`, the current address.
    Dollar,
    Punct,
}

/// One token of a line (the comment after `;` is not tokenized).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineToken {
    pub kind: TokenKind,
    /// The text as written.
    pub text: String,
    /// First character (0-based) and one past the last.
    pub start: usize,
    pub end: usize,
    /// A number's value.
    pub value: Option<i64>,
}

/// A line's tokens, or the tokenizer's error (column, message).
pub fn tokens(line: &str) -> Result<Vec<LineToken>, (usize, String)> {
    let chars: Vec<char> = line.chars().collect();
    let toks = lex::lex(&chars).map_err(|d| (d.col, d.msg))?;
    Ok(toks
        .into_iter()
        .map(|t| {
            let (kind, value) = match &t.tok {
                Tok::Ident(_) => (TokenKind::Ident, None),
                Tok::Num(v) => (TokenKind::Number, Some(*v)),
                Tok::Str(_) => (TokenKind::Str, None),
                Tok::Dollar => (TokenKind::Dollar, None),
                Tok::P(_) => (TokenKind::Punct, None),
            };
            LineToken { kind, text: chars[t.start..t.end.min(chars.len())].iter().collect(), start: t.start, end: t.end, value }
        })
        .collect())
}

/// One statement of a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StmtSyntax {
    /// Column of the mnemonic or directive.
    pub col: usize,
    /// The mnemonic or directive in upper case (`EQU` for `=`).
    pub keyword: String,
    /// An instruction (else a directive).
    pub instr: bool,
    /// An instruction's operands: (column, text as written).
    pub operands: Vec<(usize, String)>,
}

/// The parts of one line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineSyntax {
    /// The label (or EQU name) and its column.
    pub label: Option<(String, usize)>,
    /// The first statement is EQU / DEFL / `=`.
    pub is_equ: bool,
    pub stmts: Vec<StmtSyntax>,
    /// Errors in statements (column, message).
    pub errors: Vec<(usize, String)>,
}

/// Parse one line as the assembler does (a tokenizer error: `Err`).
pub fn line(text: &str) -> Result<LineSyntax, (usize, String)> {
    let l = parse::parse_line(text).map_err(|d| (d.col, d.msg))?;
    let chars: Vec<char> = text.chars().collect();
    let word_at = |col: usize| -> String {
        let w: String = chars.iter().skip(col).take_while(|c| c.is_ascii_alphanumeric() || **c == '_' || **c == '.').collect();
        if w.is_empty() && chars.get(col) == Some(&'=') { "EQU".to_string() } else { w.to_ascii_uppercase() }
    };
    let stmts = l
        .stmts
        .iter()
        .map(|s| match &s.kind {
            Kind::Instr { mnem, ops, .. } => {
                StmtSyntax { col: s.col, keyword: mnem.clone(), instr: true, operands: ops.iter().map(|o| (o.col, o.text.clone())).collect() }
            }
            _ => StmtSyntax { col: s.col, keyword: word_at(s.col), instr: false, operands: Vec::new() },
        })
        .collect();
    Ok(LineSyntax { label: l.label, is_equ: l.is_equ, stmts, errors: l.errors.into_iter().map(|d| (d.col, d.msg)).collect() })
}

/// Every instruction mnemonic the assembler knows (upper case).
pub fn mnemonics() -> &'static [&'static str] {
    parse::MNEMONICS
}

/// Every directive the assembler knows (upper case; `BANK`/`ENDBANK`
/// are recognised by position, not listed).
pub fn directives() -> &'static [&'static str] {
    parse::DIRECTIVES
}

/// A register name (any case), as the assembler reads operands.
pub fn is_register(name: &str) -> bool {
    parse::Reg::from_name(name).is_some()
}
