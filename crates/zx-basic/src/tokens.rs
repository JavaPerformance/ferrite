//! Sinclair BASIC tokens; text listings to tokenised program bytes.

use crate::romfp;
use crate::CompileError;

pub const T_RND: u8 = 0xA5;
pub const T_INKEY: u8 = 0xA6;
pub const T_PI: u8 = 0xA7;
pub const T_FN: u8 = 0xA8;
pub const T_POINT: u8 = 0xA9;
pub const T_SCREEN: u8 = 0xAA;
pub const T_ATTR: u8 = 0xAB;
pub const T_AT: u8 = 0xAC;
pub const T_TAB: u8 = 0xAD;
pub const T_VALS: u8 = 0xAE;
pub const T_CODE: u8 = 0xAF;
pub const T_VAL: u8 = 0xB0;
pub const T_LEN: u8 = 0xB1;
pub const T_USR: u8 = 0xC0;
pub const T_STRS: u8 = 0xC1;
pub const T_CHRS: u8 = 0xC2;
pub const T_NOT: u8 = 0xC3;
pub const T_BIN: u8 = 0xC4;
pub const T_OR: u8 = 0xC5;
pub const T_AND: u8 = 0xC6;
pub const T_LE: u8 = 0xC7;
pub const T_GE: u8 = 0xC8;
pub const T_NE: u8 = 0xC9;
pub const T_LINE: u8 = 0xCA;
pub const T_THEN: u8 = 0xCB;
pub const T_TO: u8 = 0xCC;
pub const T_STEP: u8 = 0xCD;
pub const T_DEFFN: u8 = 0xCE;
pub const T_DATA: u8 = 0xE4;
pub const T_REM: u8 = 0xEA;
pub const T_NEXT: u8 = 0xF3;

/// Token names, 0xA5..=0xFF.
pub static TOKENS: [&str; 91] = [
    "RND", "INKEY$", "PI", "FN", "POINT", "SCREEN$", "ATTR", "AT", "TAB", "VAL$", "CODE", "VAL", "LEN",
    "SIN", "COS", "TAN", "ASN", "ACS", "ATN", "LN", "EXP", "INT", "SQR", "SGN", "ABS", "PEEK", "IN",
    "USR", "STR$", "CHR$", "NOT", "BIN", "OR", "AND", "<=", ">=", "<>", "LINE", "THEN", "TO", "STEP",
    "DEF FN", "CAT", "FORMAT", "MOVE", "ERASE", "OPEN #", "CLOSE #", "MERGE", "VERIFY", "BEEP",
    "CIRCLE", "INK", "PAPER", "FLASH", "BRIGHT", "INVERSE", "OVER", "OUT", "LPRINT", "LLIST", "STOP",
    "READ", "DATA", "RESTORE", "NEW", "BORDER", "CONTINUE", "DIM", "REM", "FOR", "GO TO", "GO SUB",
    "INPUT", "LOAD", "LIST", "LET", "PAUSE", "NEXT", "POKE", "PRINT", "PLOT", "RUN", "SAVE",
    "RANDOMIZE", "IF", "CLS", "DRAW", "CLEAR", "RETURN", "COPY",
];

#[allow(dead_code)]
pub fn token_name(t: u8) -> Option<&'static str> {
    if t >= 0xA5 { Some(TOKENS[(t - 0xA5) as usize]) } else { None }
}

/// Keywords for matching text, longest first.
fn keywords() -> Vec<(String, u8)> {
    let mut v: Vec<(String, u8)> =
        TOKENS.iter().enumerate().map(|(i, n)| (n.to_string(), 0xA5 + i as u8)).collect();
    for (alias, t) in [
        ("GOTO", 0xEC),
        ("GOSUB", 0xED),
        ("RANDOMISE", 0xF9),
        ("DEFFN", 0xCE),
        ("OPEN#", 0xD3),
        ("CLOSE#", 0xD4),
        ("CONT", 0xE8),
    ] {
        v.push((alias.to_string(), t));
    }
    v.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    v
}

fn is_alnum(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

/// Convert text (UTF-8) to Spectrum character codes, decoding escapes:
/// `\a`..`\u` UDGs, `\` + two of ` '.:` block graphics, `\\`, `\{n}` any
/// code, `£` and `©`.
fn spectrum_chars(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' if i + 1 < chars.len() => {
                let n = chars[i + 1];
                if n == '{' {
                    if let Some(end) = chars[i + 2..].iter().position(|&c| c == '}') {
                        let s: String = chars[i + 2..i + 2 + end].iter().collect();
                        if let Ok(v) = s.trim().parse::<u32>() {
                            out.push(v as u8);
                            i += 3 + end;
                            continue;
                        }
                    }
                    out.push(b'\\');
                    i += 1;
                } else if n == '\\' {
                    out.push(b'\\');
                    i += 2;
                } else if n.is_ascii_lowercase() && n <= 'u' {
                    out.push(0x90 + (n as u8 - b'a'));
                    i += 2;
                } else if n.is_ascii_uppercase() && n <= 'U' {
                    out.push(0x90 + (n as u8 - b'A'));
                    i += 2;
                } else if i + 2 < chars.len() && " '.:".contains(n) && " '.:".contains(chars[i + 2]) {
                    // zmakebas block graphics: left/right halves, ' top . bottom : both
                    let q = |c: char| match c {
                        ' ' => 0u8,
                        '\'' => 1,
                        '.' => 2,
                        _ => 3,
                    };
                    let l = q(n);
                    let r = q(chars[i + 2]);
                    // bit 0 top right, 1 top left, 2 bottom right, 3 bottom left
                    let code = 0x80 | (r & 1) | ((l & 1) << 1) | ((r >> 1) << 2) | ((l >> 1) << 3);
                    out.push(code);
                    i += 3;
                } else {
                    out.push(b'\\');
                    i += 1;
                }
            }
            '£' => {
                out.push(0x60);
                i += 1
            }
            '©' => {
                out.push(0x7F);
                i += 1
            }
            '↑' => {
                out.push(0x5E);
                i += 1
            }
            _ => {
                out.push(if (c as u32) < 256 { c as u8 } else { b'?' });
                i += 1
            }
        }
    }
    out
}

/// Tokenise one line body (after the line number).
pub fn tokenize_body(body: &str, line: u16) -> Result<Vec<u8>, CompileError> {
    let kw = keywords();
    let b = spectrum_chars(body);
    let mut out: Vec<u8> = Vec::with_capacity(b.len() + 16);
    let mut i = 0;
    let err = |msg: &str| CompileError { line, statement: 0, message: msg.to_string() };
    while i < b.len() {
        let ch = b[i];
        if ch == b'"' {
            let end = b[i + 1..].iter().position(|&c| c == b'"').map(|p| i + 2 + p).unwrap_or(b.len());
            out.extend_from_slice(&b[i..end]);
            i = end;
            continue;
        }
        let prev_ok = |out: &Vec<u8>| -> bool {
            match out.last() {
                None => true,
                Some(&p) => !(is_alnum(p) || p == b'$'),
            }
        };
        if (ch.is_ascii_digit() || (ch == b'.' && b.get(i + 1).is_some_and(|c| c.is_ascii_digit())))
            && prev_ok(&out)
        {
            let (n, len) = romfp::dec_to_fp(&b[i..], false).map_err(|_| err("number out of range"))?;
            out.extend_from_slice(&b[i..i + len]);
            out.push(0x0E);
            out.extend_from_slice(&n);
            i += len;
            continue;
        }
        let mut matched = None;
        for (name, code) in &kw {
            let nb = name.as_bytes();
            if b.len() - i >= nb.len() && b[i..i + nb.len()].eq_ignore_ascii_case(nb) {
                let end = i + nb.len();
                let alpha = nb[0].is_ascii_alphabetic();
                let before_ok = !alpha || prev_ok(&out);
                let last = nb[nb.len() - 1];
                let after_ok = !last.is_ascii_alphabetic() || end >= b.len() || !is_alnum(b[end]);
                if before_ok && after_ok {
                    matched = Some((*code, end, alpha));
                    break;
                }
            }
        }
        if let Some((code, end, alpha)) = matched {
            out.push(code);
            i = end;
            if alpha {
                while i < b.len() && b[i] == b' ' {
                    i += 1;
                }
            }
            if code == T_REM {
                out.extend_from_slice(&b[i..]);
                i = b.len();
            } else if code == T_DEFFN {
                // DEF FN name[$]( p[$], ... ): the ROM reserves 0x0E + 5
                // bytes after each parameter for its value.
                let mut j = i;
                let skip_sp = |j: &mut usize| {
                    while *j < b.len() && b[*j] == b' ' {
                        *j += 1;
                    }
                };
                if j < b.len() && b[j].is_ascii_alphabetic() {
                    out.push(b[j]);
                    j += 1;
                    skip_sp(&mut j);
                    if b.get(j) == Some(&b'$') {
                        out.push(b'$');
                        j += 1;
                        skip_sp(&mut j);
                    }
                    if b.get(j) == Some(&b'(') {
                        out.push(b'(');
                        j += 1;
                        loop {
                            skip_sp(&mut j);
                            match b.get(j) {
                                Some(&c) if c.is_ascii_alphabetic() => {
                                    out.push(c);
                                    j += 1;
                                    skip_sp(&mut j);
                                    if b.get(j) == Some(&b'$') {
                                        out.push(b'$');
                                        j += 1;
                                    }
                                    out.push(0x0E);
                                    out.extend_from_slice(&[0; 5]);
                                    skip_sp(&mut j);
                                    if b.get(j) == Some(&b',') {
                                        out.push(b',');
                                        j += 1;
                                        continue;
                                    }
                                    break;
                                }
                                _ => break,
                            }
                        }
                    }
                }
                i = j;
            } else if code == T_BIN {
                // BIN digits get a hidden number too
                let start = i;
                let (n, len) = romfp::dec_to_fp(&b[i..], true).map_err(|_| err("BIN number too big"))?;
                out.extend_from_slice(&b[start..start + len]);
                out.push(0x0E);
                out.extend_from_slice(&n);
                i = start + len;
            }
            continue;
        }
        if ch == b' ' && out.last().is_some_and(|&p| p >= 0xA5) {
            i += 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    Ok(out)
}

/// A text listing to the program bytes the ROM would hold (lines in the
/// order given; later duplicates replace earlier lines, like typing them).
pub fn tokenize_listing(text: &str) -> Result<Vec<u8>, CompileError> {
    let mut lines: std::collections::BTreeMap<u16, Vec<u8>> = std::collections::BTreeMap::new();
    for raw in text.lines() {
        let s = raw.trim_end_matches(['\r', '\n']);
        if s.trim().is_empty() {
            continue;
        }
        let t = s.trim_start();
        let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return Err(CompileError { line: 0, statement: 0, message: format!("line without a number: {s:?}") });
        }
        let num: u32 = digits.parse().unwrap_or(u32::MAX);
        if num > 9999 {
            return Err(CompileError { line: 0, statement: 0, message: format!("line number out of range: {num}") });
        }
        let mut body = &t[digits.len()..];
        if let Some(stripped) = body.strip_prefix(' ') {
            body = stripped;
        }
        let num = num as u16;
        let mut tok = tokenize_body(body, num)?;
        if tok.is_empty() {
            lines.remove(&num);
            continue;
        }
        tok.push(0x0D);
        lines.insert(num, tok);
    }
    let mut prog = Vec::new();
    for (num, tok) in lines {
        prog.extend_from_slice(&num.to_be_bytes());
        prog.extend_from_slice(&(tok.len() as u16).to_le_bytes());
        prog.extend_from_slice(&tok);
    }
    Ok(prog)
}

/// A readable rendering of a tokenised line (for messages and debugging).
#[allow(dead_code)]
pub fn detokenize(body: &[u8]) -> String {
    let mut s = String::new();
    let mut i = 0;
    while i < body.len() {
        let c = body[i];
        match c {
            0x0E => i += 5,
            0x0D => {}
            0x10..=0x15 => i += 1,
            0x16 | 0x17 => i += 2,
            0x60 => s.push('£'),
            0x20..=0x7E => s.push(c as char),
            0x7F => s.push('©'),
            0x80..=0x8F => s.push('▒'),
            0x90..=0xA4 => {
                s.push('\\');
                s.push((b'a' + c - 0x90) as char)
            }
            0xA5..=0xFF => {
                let n = token_name(c).unwrap();
                if !s.ends_with(' ') && n.as_bytes()[0].is_ascii_alphabetic() && !s.is_empty() {
                    s.push(' ');
                }
                s.push_str(n);
                if n.as_bytes()[n.len() - 1].is_ascii_alphabetic() || n.ends_with('$') || n.ends_with('#') {
                    s.push(' ');
                }
            }
            _ => {}
        }
        i += 1;
    }
    s
}
