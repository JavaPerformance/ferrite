//! Line tokenizer.
//!
//! Columns are character positions (a tab counts as one column), 0-based
//! here and reported 1-based.

/// A token kind.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    Ident(String),
    Num(i64),
    /// A quoted string or character constant, already unescaped and
    /// converted to Spectrum character codes.
    Str(Vec<u8>),
    /// `$` on its own: the current address.
    Dollar,
    P(P),
}

/// Punctuation and operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum P {
    LParen,
    RParen,
    Comma,
    Colon,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Bang,
    Shl,
    Shr,
    Lt,
    Le,
    Gt,
    Ge,
    /// `=`: assignment at the start of a statement, equality in expressions.
    Assign,
    EqEq,
    Ne,
    AndAnd,
    OrOr,
}

#[derive(Clone, Debug)]
pub(crate) struct Token {
    pub tok: Tok,
    /// First character (0-based).
    pub start: usize,
    /// One past the last character.
    pub end: usize,
}

/// An error at a column (0-based) of the current line. `undefined` names a
/// symbol whose lookup failed, so the final error message can suggest a
/// spelling.
#[derive(Clone, Debug)]
pub(crate) struct Diag {
    pub col: usize,
    pub msg: String,
    pub undefined: Option<String>,
}

impl Diag {
    pub fn new(col: usize, msg: impl Into<String>) -> Diag {
        Diag { col, msg: msg.into(), undefined: None }
    }
}

/// Parse a number written as decimal, `0x..`, `..h`, `0b..`, `..b`, `..q`,
/// `..o` or `..d`.
fn parse_number(text: &str) -> Option<i64> {
    let l = text.to_ascii_lowercase();
    let bin = |s: &str| !s.is_empty() && s.bytes().all(|c| c == b'0' || c == b'1');
    let (digits, radix) = if let Some(r) = l.strip_prefix("0x") {
        (r, 16)
    } else if let Some(r) = l.strip_suffix('h') {
        (r, 16)
    } else if let Some(r) = l.strip_prefix("0b").filter(|r| bin(r)) {
        (r, 2)
    } else if let Some(r) = l.strip_suffix('b').filter(|r| bin(r)) {
        (r, 2)
    } else if let Some(r) = l.strip_suffix('q').or_else(|| l.strip_suffix('o')) {
        (r, 8)
    } else if let Some(r) = l.strip_suffix('d') {
        (r, 10)
    } else {
        (l.as_str(), 10)
    };
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    i64::from_str_radix(digits, radix).ok()
}

/// Spectrum character code of a source character.
pub(crate) fn spectrum_char(c: char) -> Option<u8> {
    match c {
        '\0'..='\x7F' => Some(c as u8),
        '£' => Some(0x60),
        '©' => Some(0x7F),
        _ => None,
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '.' || c == '@'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '@' || c == '?'
}

/// Tokenize one line, stopping at a `;` comment.
pub(crate) fn lex(chars: &[char]) -> Result<Vec<Token>, Diag> {
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start = i;
        if c == ' ' || c == '\t' || c == '\r' || c == '\u{feff}' {
            i += 1;
            continue;
        }
        if c == ';' {
            break;
        }
        // Can the previous token end an operand? Decides whether `%` is
        // modulo or starts a binary number.
        // An instruction or directive name ("DB", "AND", "CP"...) is not an
        // operand: `DB %0101` / `AND %1111` start a binary number.
        let after_operand = match out.last().map(|t| &t.tok) {
            Some(Tok::Ident(name)) => {
                let upper = name.trim_start_matches('.').to_ascii_uppercase();
                !crate::parse::is_keyword(&upper)
            }
            Some(Tok::Num(_) | Tok::Str(_) | Tok::Dollar | Tok::P(P::RParen)) => true,
            _ => false,
        };
        let word_end = |from: usize| {
            let mut j = from;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            j
        };
        let tok = if c.is_ascii_digit() {
            i = word_end(i);
            let text: String = chars[start..i].iter().collect();
            Tok::Num(parse_number(&text).ok_or_else(|| Diag::new(start, format!("invalid number '{text}'")))?)
        } else if (c == '$' || c == '#') && chars.get(i + 1).is_some_and(|d| d.is_ascii_hexdigit()) {
            i = word_end(i + 1);
            let text: String = chars[start + 1..i].iter().collect();
            let v = i64::from_str_radix(&text, 16)
                .map_err(|_| Diag::new(start, format!("invalid hexadecimal number '{c}{text}'")))?;
            Tok::Num(v)
        } else if c == '$' {
            i += 1;
            Tok::Dollar
        } else if c == '%' && !after_operand && matches!(chars.get(i + 1), Some('0' | '1')) {
            i = word_end(i + 1);
            let text: String = chars[start + 1..i].iter().collect();
            let v = i64::from_str_radix(&text, 2)
                .map_err(|_| Diag::new(start, format!("invalid binary number '%{text}'")))?;
            Tok::Num(v)
        } else if is_ident_start(c) {
            while i < chars.len() && is_ident_char(chars[i]) {
                i += 1;
            }
            let mut name: String = chars[start..i].iter().collect();
            // The shadow register pair: EX AF,AF'
            if name.eq_ignore_ascii_case("AF") && chars.get(i) == Some(&'\'') {
                i += 1;
                name.push('\'');
            }
            Tok::Ident(name)
        } else if c == '"' || c == '\'' {
            let (bytes, next) = lex_string(chars, i)?;
            i = next;
            Tok::Str(bytes)
        } else {
            let two = chars.get(i + 1).copied();
            let (p, len) = match (c, two) {
                ('<', Some('<')) => (P::Shl, 2),
                ('>', Some('>')) => (P::Shr, 2),
                ('<', Some('=')) => (P::Le, 2),
                ('>', Some('=')) => (P::Ge, 2),
                ('<', Some('>')) => (P::Ne, 2),
                ('=', Some('=')) => (P::EqEq, 2),
                ('!', Some('=')) => (P::Ne, 2),
                ('&', Some('&')) => (P::AndAnd, 2),
                ('|', Some('|')) => (P::OrOr, 2),
                ('(', _) => (P::LParen, 1),
                (')', _) => (P::RParen, 1),
                (',', _) => (P::Comma, 1),
                (':', _) => (P::Colon, 1),
                ('+', _) => (P::Plus, 1),
                ('-', _) => (P::Minus, 1),
                ('*', _) => (P::Star, 1),
                ('/', _) => (P::Slash, 1),
                ('%', _) => (P::Percent, 1),
                ('&', _) => (P::Amp, 1),
                ('|', _) => (P::Pipe, 1),
                ('^', _) => (P::Caret, 1),
                ('~', _) => (P::Tilde, 1),
                ('!', _) => (P::Bang, 1),
                ('<', _) => (P::Lt, 1),
                ('>', _) => (P::Gt, 1),
                ('=', _) => (P::Assign, 1),
                _ => return Err(Diag::new(start, format!("unexpected character '{c}'"))),
            };
            i += len;
            Tok::P(p)
        };
        out.push(Token { tok, start, end: i });
    }
    Ok(out)
}

/// A string starting at `chars[i]` (a quote). Double-quoted strings take
/// backslash escapes; single-quoted strings are literal, with `''` for an
/// apostrophe. Returns the bytes and the index after the closing quote.
fn lex_string(chars: &[char], i: usize) -> Result<(Vec<u8>, usize), Diag> {
    let quote = chars[i];
    let mut bytes = Vec::new();
    let mut j = i + 1;
    loop {
        let Some(&c) = chars.get(j) else {
            return Err(Diag::new(i, "unterminated string"));
        };
        j += 1;
        if c == quote {
            if quote == '\'' && chars.get(j) == Some(&'\'') {
                bytes.push(b'\'');
                j += 1;
                continue;
            }
            return Ok((bytes, j));
        }
        if c == '\\' && quote == '"' {
            let Some(&e) = chars.get(j) else {
                return Err(Diag::new(i, "unterminated string"));
            };
            j += 1;
            let b = match e {
                'n' => b'\n',
                'r' => b'\r',
                't' => b'\t',
                '0' => 0,
                'a' => 7,
                'b' => 8,
                'e' => 27,
                'f' => 12,
                'v' => 11,
                '\\' => b'\\',
                '"' => b'"',
                '\'' => b'\'',
                '?' => b'?',
                'x' | 'X' => {
                    let mut v = 0u32;
                    let mut n = 0;
                    while n < 2 && chars.get(j).is_some_and(|d| d.is_ascii_hexdigit()) {
                        v = v * 16 + chars[j].to_digit(16).unwrap();
                        j += 1;
                        n += 1;
                    }
                    if n == 0 {
                        return Err(Diag::new(j - 2, "\\x needs hexadecimal digits"));
                    }
                    v as u8
                }
                _ => return Err(Diag::new(j - 2, format!("unknown escape '\\{e}'"))),
            };
            bytes.push(b);
            continue;
        }
        match spectrum_char(c) {
            Some(b) => bytes.push(b),
            None => return Err(Diag::new(j - 1, format!("character '{c}' has no Spectrum character code"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        let chars: Vec<char> = s.chars().collect();
        lex(&chars).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn numbers() {
        for (s, v) in [
            ("123", 123),
            ("$FF", 255),
            ("#ff", 255),
            ("0xFF", 255),
            ("0FFh", 255),
            ("%1010", 10),
            ("0b1010", 10),
            ("1010b", 10),
            ("0bh", 11),
            ("17q", 15),
            ("99d", 99),
        ] {
            assert_eq!(toks(s), vec![Tok::Num(v)], "{s}");
        }
        assert_eq!(toks("5%3"), vec![Tok::Num(5), Tok::P(P::Percent), Tok::Num(3)]);
        assert_eq!(toks("$+1"), vec![Tok::Dollar, Tok::P(P::Plus), Tok::Num(1)]);
    }

    #[test]
    fn strings_and_af() {
        assert_eq!(toks(r#""a\n\"b""#), vec![Tok::Str(vec![b'a', 10, b'"', b'b'])]);
        assert_eq!(toks("'it''s'"), vec![Tok::Str(b"it's".to_vec())]);
        assert_eq!(toks("'\\'"), vec![Tok::Str(b"\\".to_vec())]);
        assert_eq!(
            toks("ex af,af' ; x"),
            vec![Tok::Ident("ex".into()), Tok::Ident("af".into()), Tok::P(P::Comma), Tok::Ident("af'".into())]
        );
        assert_eq!(toks("\"©£\""), vec![Tok::Str(vec![0x7F, 0x60])]);
    }
}
