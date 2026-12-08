//! The lexer: preprocessed lines to tokens.
//!
//! Keywords are case-insensitive, identifiers keep their spelling (a
//! trailing `$` is part of the token but not of the name: `a$` and `a`
//! are one variable). Comments: `REM` and `'` to the end of the line,
//! `/' ... '/` blocks. A line ending in ` _` continues on the next one.
//! `ASM` ... `END ASM` is captured as one token holding the raw lines.
//! Numbers: decimal (`12`, `1.5`, `.5`, `2e3`), hexadecimal (`$FF`,
//! `0xFF`, `0FFh`), binary (`%1010`, `1010b`).

use crate::pp::Line;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kw {
    // Statements and structure.
    Print, Let, Dim, Const, If, Then, Else, ElseIf, End, EndIf, For, To, Step, Next, While, Wend, Do, Loop, Until,
    Exit, Continue, Goto, Go, Gosub, Sub, Return, Function, Declare, ByVal, ByRef, As, At, Tab, Ink, Paper, Bright,
    Flash, Inverse, Over, Bold, Italic, Cls, Border, Pause, Beep, Poke, Out, Randomize, Stop, Asm, Fastcall, Stdcall,
    Static, Extern, Contract, Rem,
    // Operators.
    And, Or, Not, Xor, Mod, Shl, Shr, BAnd, BOr, BXor, BNot,
    // Types.
    Byte, UByte, Integer, UInteger, Long, ULong, Fixed, Float, String,
    // Later milestones (recognised to report them).
    Type, Data, Read, Restore, Plot, Draw, Circle, Load, Save, Verify, On, Redim, Erase, Module, Use, From,
    AndAlso, OrElse, Constructor, Dynamic, Lprint, Copy, Merge, Llist, List, Run, Clear, New, Cont,
}

const KEYWORDS: &[(&str, Kw)] = &[
    ("PRINT", Kw::Print), ("LET", Kw::Let), ("DIM", Kw::Dim), ("CONST", Kw::Const), ("IF", Kw::If),
    ("THEN", Kw::Then), ("ELSE", Kw::Else), ("ELSEIF", Kw::ElseIf), ("END", Kw::End), ("ENDIF", Kw::EndIf),
    ("FOR", Kw::For), ("TO", Kw::To), ("STEP", Kw::Step), ("NEXT", Kw::Next), ("WHILE", Kw::While),
    ("WEND", Kw::Wend), ("DO", Kw::Do), ("LOOP", Kw::Loop), ("UNTIL", Kw::Until), ("EXIT", Kw::Exit),
    ("CONTINUE", Kw::Continue), ("GOTO", Kw::Goto), ("GO", Kw::Go), ("GOSUB", Kw::Gosub), ("SUB", Kw::Sub),
    ("RETURN", Kw::Return), ("FUNCTION", Kw::Function), ("DECLARE", Kw::Declare), ("BYVAL", Kw::ByVal),
    ("BYREF", Kw::ByRef), ("AS", Kw::As), ("AT", Kw::At), ("TAB", Kw::Tab), ("INK", Kw::Ink), ("PAPER", Kw::Paper),
    ("BRIGHT", Kw::Bright), ("FLASH", Kw::Flash), ("INVERSE", Kw::Inverse), ("OVER", Kw::Over), ("BOLD", Kw::Bold),
    ("ITALIC", Kw::Italic), ("CLS", Kw::Cls), ("BORDER", Kw::Border), ("PAUSE", Kw::Pause), ("BEEP", Kw::Beep),
    ("POKE", Kw::Poke), ("OUT", Kw::Out), ("RANDOMIZE", Kw::Randomize), ("STOP", Kw::Stop), ("ASM", Kw::Asm),
    ("FASTCALL", Kw::Fastcall), ("STDCALL", Kw::Stdcall), ("STATIC", Kw::Static), ("EXTERN", Kw::Extern),
    ("CONTRACT", Kw::Contract), ("REM", Kw::Rem), ("AND", Kw::And), ("OR", Kw::Or), ("NOT", Kw::Not), ("XOR", Kw::Xor),
    ("MOD", Kw::Mod), ("SHL", Kw::Shl), ("SHR", Kw::Shr), ("BAND", Kw::BAnd), ("BOR", Kw::BOr), ("BXOR", Kw::BXor),
    ("BNOT", Kw::BNot), ("BYTE", Kw::Byte), ("UBYTE", Kw::UByte), ("INTEGER", Kw::Integer),
    ("UINTEGER", Kw::UInteger), ("LONG", Kw::Long), ("ULONG", Kw::ULong), ("FIXED", Kw::Fixed), ("FLOAT", Kw::Float),
    ("STRING", Kw::String), ("TYPE", Kw::Type), ("DATA", Kw::Data), ("READ", Kw::Read), ("RESTORE", Kw::Restore),
    ("PLOT", Kw::Plot), ("DRAW", Kw::Draw), ("CIRCLE", Kw::Circle), ("LOAD", Kw::Load),
    ("SAVE", Kw::Save), ("VERIFY", Kw::Verify), ("ON", Kw::On), ("REDIM", Kw::Redim), ("ERASE", Kw::Erase),
    ("MODULE", Kw::Module), ("USE", Kw::Use), ("FROM", Kw::From), ("ANDALSO", Kw::AndAlso), ("ORELSE", Kw::OrElse),
    ("CONSTRUCTOR", Kw::Constructor), ("DYNAMIC", Kw::Dynamic), ("LPRINT", Kw::Lprint), ("COPY", Kw::Copy),
    ("MERGE", Kw::Merge), ("LLIST", Kw::Llist), ("LIST", Kw::List), ("RUN", Kw::Run), ("CLEAR", Kw::Clear),
    ("NEW", Kw::New), ("CONT", Kw::Cont),
];

pub fn keyword(w: &str) -> Option<Kw> {
    let u = w.to_ascii_uppercase();
    KEYWORDS.iter().find(|(k, _)| *k == u).map(|(_, k)| *k)
}

pub fn keyword_name(k: Kw) -> &'static str {
    KEYWORDS.iter().find(|(_, x)| *x == k).map_or("?", |(n, _)| n)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    /// An identifier (without a `$` suffix) and whether it had one.
    Ident(String, bool),
    Kw(Kw),
    /// An integer literal (non-negative).
    Int(i64),
    /// A literal with a fraction or exponent, and its text.
    Float(f64, String),
    Str(Vec<u8>),
    /// Punctuation and operators: `+ - * / ^ = <> < > <= >= ( ) , ; : @ { } => .`
    Sym(&'static str),
    /// `#pragma` text after the word.
    Pragma(String),
    /// The lines between `ASM` and `END ASM`: (text, file, line).
    Asm(Vec<(String, u32, u32)>),
    Newline,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub file: u32,
    pub line: u32,
    pub col: u32,
    /// First token of its line (line numbers and labels).
    pub first: bool,
    /// A PRINT-item keyword (AT, TAB, INK, ...: [`soft`]) as written: it
    /// is a name where a keyword cannot stand (M10b).
    pub word: Option<String>,
}

/// The PRINT-item keywords, which are also names where a keyword cannot
/// stand (`CONST AT = 22`, `DIM ink AS UByte`, `x = over + 1`); where it
/// can (a PRINT item, a colour statement) the keyword wins (M10b).
pub fn soft(k: Kw) -> bool {
    matches!(k, Kw::At | Kw::Tab | Kw::Ink | Kw::Paper | Kw::Bright | Kw::Flash | Kw::Inverse | Kw::Over | Kw::Bold | Kw::Italic)
}

/// A number's value: (integer bits or `f64` bits, is_float). Used by the
/// preprocessor too.
pub fn parse_number(s: &str) -> Option<(i128, bool)> {
    let s = s.trim();
    let hex = |t: &str| i128::from_str_radix(t, 16).ok();
    let bin = |t: &str| i128::from_str_radix(t, 2).ok();
    if let Some(h) = s.strip_prefix('$').or_else(|| s.strip_prefix("0x")).or_else(|| s.strip_prefix("0X")) {
        return hex(h).map(|v| (v, false));
    }
    if let Some(b) = s.strip_prefix('%') {
        return bin(b).map(|v| (v, false));
    }
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        if let Some(h) = s.strip_suffix(['h', 'H']) {
            return hex(h).map(|v| (v, false));
        }
        if let Some(b) = s.strip_suffix(['b', 'B'])
            && b.chars().all(|c| c == '0' || c == '1')
        {
            return bin(b).map(|v| (v, false));
        }
        if s.chars().all(|c| c.is_ascii_digit()) {
            return s.parse::<i128>().ok().map(|v| (v, false));
        }
    }
    s.parse::<f64>().ok().map(|f| (f.to_bits() as i128, true))
}

pub struct Lexer<'a> {
    lines: &'a [Line],
    pub toks: Vec<Token>,
    pub errors: Vec<(u32, u32, u32, String)>,
}

impl<'a> Lexer<'a> {
    pub fn new(lines: &'a [Line]) -> Lexer<'a> {
        Lexer { lines, toks: Vec::new(), errors: Vec::new() }
    }

    fn push(&mut self, tok: Tok, file: u32, line: u32, col: u32, first: bool) {
        self.toks.push(Token { tok, file, line, col, first, word: None });
    }

    pub fn run(mut self) -> Lexer<'a> {
        let mut li = 0;
        let mut in_block = false;
        while li < self.lines.len() {
            let Line { text, file, line } = self.lines[li].clone();
            li += 1;
            if let Some(p) = text.trim_start().strip_prefix("#pragma ") {
                self.push(Tok::Pragma(p.trim().to_string()), file, line, 1, true);
                self.push(Tok::Newline, file, line, 1, false);
                continue;
            }
            let b: Vec<char> = text.chars().collect();
            let mut i = 0;
            let mut first = true;
            let mut continued = false;
            while i < b.len() {
                let col = i as u32 + 1;
                let c = b[i];
                if in_block {
                    if c == '\'' && i + 1 < b.len() && b[i + 1] == '/' {
                        in_block = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if c == ' ' || c == '\t' {
                    i += 1;
                    continue;
                }
                if c == '/' && i + 1 < b.len() && b[i + 1] == '\'' {
                    in_block = true;
                    i += 2;
                    continue;
                }
                if c == '\'' {
                    break;
                }
                // Line continuation: `_` as the last thing on the line.
                if c == '_' && b[i + 1..].iter().all(|x| x.is_whitespace()) && (i == 0 || !b[i - 1].is_alphanumeric()) {
                    continued = true;
                    break;
                }
                if c == '"' {
                    let (s, n) = self.string(&b[i..], file, line, col);
                    self.push(Tok::Str(s), file, line, col, first);
                    first = false;
                    i += n;
                    continue;
                }
                let num_start = c.is_ascii_digit()
                    || (c == '.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
                    || (c == '$' && b.get(i + 1).is_some_and(|d| d.is_ascii_hexdigit()))
                    || (c == '%' && b.get(i + 1).is_some_and(|d| *d == '0' || *d == '1'));
                if num_start {
                    let st = i;
                    i += 1;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '.') {
                        // An exponent sign.
                        if (b[i] == 'e' || b[i] == 'E')
                            && b[st] != '$'
                            && b[st] != '%'
                            && b.get(i + 1).is_some_and(|x| *x == '+' || *x == '-')
                            && b.get(i + 2).is_some_and(|x| x.is_ascii_digit())
                            && b[st..i].iter().all(|x| x.is_ascii_digit() || *x == '.')
                        {
                            i += 2;
                            continue;
                        }
                        i += 1;
                    }
                    let mut t: String = b[st..i].iter().collect();
                    // `1TO` style: keep only the longest valid number.
                    while parse_number(&t).is_none() && t.len() > 1 {
                        t.pop();
                        i -= 1;
                    }
                    match parse_number(&t) {
                        Some((v, false)) if v <= u32::MAX as i128 * 4 => self.push(Tok::Int(v as i64), file, line, col, first),
                        Some((v, false)) => self.push(Tok::Float(v as f64, t.clone()), file, line, col, first),
                        Some((v, true)) => self.push(Tok::Float(f64::from_bits(v as u64), t.clone()), file, line, col, first),
                        None => {
                            self.errors.push((file, line, col, format!("bad number {t}")));
                        }
                    }
                    first = false;
                    continue;
                }
                if c.is_ascii_alphabetic() || c == '_' {
                    let st = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_') {
                        i += 1;
                    }
                    let w: String = b[st..i].iter().collect();
                    let dollar = i < b.len() && b[i] == '$';
                    if dollar {
                        i += 1;
                    }
                    let kw = if dollar { None } else { keyword(&w) };
                    match kw {
                        Some(Kw::Rem) => break,
                        Some(Kw::Asm) => {
                            // GO TO / GO SUB keep working; ASM takes the lines up to END ASM.
                            self.push(Tok::Kw(Kw::Asm), file, line, col, first);
                            let mut body = Vec::new();
                            // Text after ASM on the same line (rare).
                            let rest: String = b[i..].iter().collect();
                            if !rest.trim().is_empty() && !rest.trim().starts_with(';') {
                                body.push((rest.clone(), file, line));
                            }
                            let mut closed = false;
                            while li < self.lines.len() {
                                let l = self.lines[li].clone();
                                li += 1;
                                let up = l.text.trim().to_ascii_uppercase();
                                if up.starts_with("END") && up[3..].trim_start().starts_with("ASM") {
                                    closed = true;
                                    self.push(Tok::Asm(std::mem::take(&mut body)), l.file, l.line, 1, false);
                                    break;
                                }
                                body.push((l.text.clone(), l.file, l.line));
                            }
                            if !closed {
                                self.errors.push((file, line, col, "ASM without END ASM".into()));
                                self.push(Tok::Asm(body), file, line, col, false);
                            }
                            i = b.len();
                        }
                        Some(k) => {
                            self.push(Tok::Kw(k), file, line, col, first);
                            if soft(k) {
                                self.toks.last_mut().unwrap().word = Some(w);
                            }
                        }
                        None => self.push(Tok::Ident(w, dollar), file, line, col, first),
                    }
                    first = false;
                    continue;
                }
                let two: String = b[i..(i + 2).min(b.len())].iter().collect();
                // `<<` and `>>` are Boriel's spellings of SHL and SHR
                // (zxbc compiles them identically; M7).
                let shift = match two.as_str() {
                    "<<" => Some(Kw::Shl),
                    ">>" => Some(Kw::Shr),
                    _ => None,
                };
                if let Some(k) = shift {
                    self.push(Tok::Kw(k), file, line, col, first);
                    i += 2;
                    first = false;
                    continue;
                }
                let sym: Option<&'static str> = match two.as_str() {
                    "<>" => Some("<>"),
                    "<=" => Some("<="),
                    ">=" => Some(">="),
                    "=>" => Some("=>"),
                    "=<" => Some("<="),
                    "><" => Some("<>"),
                    _ => None,
                };
                if let Some(s) = sym {
                    self.push(Tok::Sym(s), file, line, col, first);
                    i += 2;
                    first = false;
                    continue;
                }
                let one: Option<&'static str> = match c {
                    '+' => Some("+"),
                    '-' => Some("-"),
                    '*' => Some("*"),
                    '/' => Some("/"),
                    '^' => Some("^"),
                    '=' => Some("="),
                    '<' => Some("<"),
                    '>' => Some(">"),
                    '(' => Some("("),
                    ')' => Some(")"),
                    ',' => Some(","),
                    ';' => Some(";"),
                    ':' => Some(":"),
                    '@' => Some("@"),
                    '{' => Some("{"),
                    '}' => Some("}"),
                    '.' => Some("."),
                    _ => None,
                };
                match one {
                    Some(s) => self.push(Tok::Sym(s), file, line, col, first),
                    None => self.errors.push((file, line, col, format!("unexpected character '{c}'"))),
                }
                first = false;
                i += 1;
            }
            if !continued && !in_block {
                self.push(Tok::Newline, file, line, b.len() as u32 + 1, false);
            }
        }
        let (f, l) = self.lines.last().map_or((0, 1), |x| (x.file, x.line));
        self.push(Tok::Newline, f, l, 1, false);
        self.push(Tok::Eof, f, l, 1, false);
        self
    }

    /// A string literal starting at `b[0] == '"'`: its bytes (Spectrum
    /// codes, escapes decoded) and the characters used.
    fn string(&mut self, b: &[char], file: u32, line: u32, col: u32) -> (Vec<u8>, usize) {
        let mut out = Vec::new();
        let mut i = 1;
        while i < b.len() {
            let c = b[i];
            if c == '"' {
                if i + 1 < b.len() && b[i + 1] == '"' {
                    out.push(b'"');
                    i += 2;
                    continue;
                }
                return (out, i + 1);
            }
            if c == '\\' && i + 1 < b.len() {
                let n = b[i + 1];
                match n {
                    '\\' => {
                        out.push(b'\\');
                        i += 2;
                    }
                    '`' => {
                        out.push(0x60);
                        i += 2;
                    }
                    '*' => {
                        out.push(0x7F);
                        i += 2;
                    }
                    '#' => {
                        let d: String = b[i + 2..(i + 5).min(b.len())].iter().collect();
                        match d.parse::<u16>() {
                            Ok(v) if d.len() == 3 && v < 256 => {
                                out.push(v as u8);
                                i += 5;
                            }
                            _ => {
                                self.errors.push((file, line, col + i as u32, "\\# needs three digits (000-255)".into()));
                                i += 2;
                            }
                        }
                    }
                    '{' => {
                        // \{iN} \{pN} \{bN} \{fN}: colour codes.
                        let end = b[i..].iter().position(|x| *x == '}').map(|k| i + k);
                        let code: String = b[i + 2..end.unwrap_or(i + 2)].iter().collect();
                        let ctl = match code.chars().next().map(|x| x.to_ascii_lowercase()) {
                            Some('i') => Some(16u8),
                            Some('p') => Some(17),
                            Some('f') => Some(18),
                            Some('b') => Some(19),
                            _ => None,
                        };
                        match (ctl, code.get(1..).and_then(|v| v.parse::<u8>().ok()), end) {
                            (Some(k), Some(v), Some(e)) => {
                                out.push(k);
                                out.push(v);
                                i = e + 1;
                            }
                            _ => {
                                self.errors.push((file, line, col + i as u32, format!("bad colour escape \\{{{code}}}")));
                                i += 2;
                            }
                        }
                    }
                    'A'..='U' | 'a'..='u' => {
                        out.push(144 + (n.to_ascii_uppercase() as u8 - b'A'));
                        i += 2;
                    }
                    ' ' | '\'' | '.' | ':' if i + 2 < b.len() && matches!(b[i + 2], ' ' | '\'' | '.' | ':') => {
                        // Block graphics: two characters for the left and
                        // right halves (' top, . bottom, : both).
                        let bits = |x: char| match x {
                            '\'' => 1,
                            '.' => 2,
                            ':' => 3,
                            _ => 0,
                        };
                        let (l, r) = (bits(n), bits(b[i + 2]));
                        // Spectrum: bit 0 top right, 1 top left, 2 bottom right, 3 bottom left.
                        let v = (r & 1) | ((l & 1) << 1) | ((r >> 1) << 2) | ((l >> 1) << 3);
                        out.push(128 + v);
                        i += 3;
                    }
                    _ => {
                        out.push(b'\\');
                        i += 1;
                    }
                }
                continue;
            }
            match c {
                '£' => out.push(0x60),
                '©' => out.push(0x7F),
                c if (c as u32) < 256 => out.push(c as u32 as u8),
                _ => {
                    self.errors.push((file, line, col + i as u32, format!("character '{c}' has no Spectrum code")));
                }
            }
            i += 1;
        }
        self.errors.push((file, line, col, "string without its closing \"".into()));
        (out, b.len())
    }
}
