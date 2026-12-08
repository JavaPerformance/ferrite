//! Constant expressions in `;@` lines and EQUs (sizes of reserved
//! blocks, field offsets, array lengths, the values bindings export):
//! numbers (`12`, `$FF`, `#FF`, `0xFF`, `%101`, `0b101`, `'A'`), names
//! resolved by the caller, `+ - * / % & | ^ << >>`, unary `-` and `~`,
//! parentheses.

use std::collections::HashMap;

/// A number literal.
pub fn number(s: &str) -> Option<i64> {
    let s = s.trim().replace('_', "");
    let l = s.to_ascii_lowercase();
    if let Some(h) = l.strip_prefix('$').or_else(|| l.strip_prefix('#')).or_else(|| l.strip_prefix("0x")) {
        return i64::from_str_radix(h, 16).ok();
    }
    if let Some(b) = l.strip_prefix('%').or_else(|| l.strip_prefix("0b")) {
        return i64::from_str_radix(b, 2).ok();
    }
    if let Some(h) = l.strip_suffix('h')
        && l.starts_with(|c: char| c.is_ascii_digit())
    {
        return i64::from_str_radix(h, 16).ok();
    }
    if l.len() == 3 && l.starts_with('\'') && l.ends_with('\'') {
        return Some(s.as_bytes()[1] as i64);
    }
    if !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit()) {
        return l.parse().ok();
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(i64),
    Name(String),
    Op(&'static str),
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    const OPS: [&str; 13] = ["<<", ">>", "+", "-", "*", "/", "%", "&", "|", "^", "~", "(", ")"];
    let b = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    'outer: while i < b.len() {
        let c = b[i] as char;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '\'' && i + 2 < b.len() && b[i + 2] == b'\'' {
            out.push(Tok::Num(b[i + 1] as i64));
            i += 3;
            continue;
        }
        // Where a value is expected, `%` starts a binary number.
        let want_value = match out.last() {
            None => true,
            Some(Tok::Op(o)) => *o != ")",
            _ => false,
        };
        for op in OPS {
            if s[i..].starts_with(op) {
                if op == "%" && want_value {
                    break;
                }
                out.push(Tok::Op(op));
                i += op.len();
                continue 'outer;
            }
        }
        let start = i;
        while i < b.len() {
            let ch = b[i] as char;
            if ch.is_ascii_alphanumeric() || "_.$#".contains(ch) || (ch == '%' && i == start) {
                i += 1;
            } else {
                break;
            }
        }
        if i == start {
            return Err(format!("unexpected '{}' in '{s}'", &s[i..]));
        }
        let w = &s[start..i];
        match number(w) {
            Some(n) => out.push(Tok::Num(n)),
            None if w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => out.push(Tok::Name(w.to_string())),
            None => return Err(format!("bad number '{w}'")),
        }
    }
    Ok(out)
}

struct P<'a> {
    toks: Vec<Tok>,
    i: usize,
    name: &'a dyn Fn(&str) -> Option<i64>,
}

impl P<'_> {
    fn peek_op(&self) -> Option<&'static str> {
        match self.toks.get(self.i) {
            Some(Tok::Op(o)) => Some(o),
            _ => None,
        }
    }

    fn binary(&mut self, level: usize) -> Result<i64, String> {
        const LEVELS: [&[&str]; 5] = [&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"]];
        if level == LEVELS.len() {
            return self.product();
        }
        let mut v = self.binary(level + 1)?;
        while let Some(op) = self.peek_op().filter(|o| LEVELS[level].contains(o)) {
            self.i += 1;
            let r = self.binary(level + 1)?;
            v = match op {
                "|" => v | r,
                "^" => v ^ r,
                "&" => v & r,
                "<<" => v.checked_shl(r as u32).unwrap_or(0),
                ">>" => v.checked_shr(r as u32).unwrap_or(0),
                "+" => v.wrapping_add(r),
                _ => v.wrapping_sub(r),
            };
        }
        Ok(v)
    }

    fn product(&mut self) -> Result<i64, String> {
        let mut v = self.unary()?;
        while let Some(op) = self.peek_op().filter(|o| ["*", "/", "%"].contains(o)) {
            self.i += 1;
            let r = self.unary()?;
            v = match op {
                "*" => v.wrapping_mul(r),
                _ if r == 0 => return Err("division by zero".into()),
                "/" => v / r,
                _ => v % r,
            };
        }
        Ok(v)
    }

    fn unary(&mut self) -> Result<i64, String> {
        match self.toks.get(self.i).cloned() {
            Some(Tok::Op("-")) => {
                self.i += 1;
                Ok(-self.unary()?)
            }
            Some(Tok::Op("+")) => {
                self.i += 1;
                self.unary()
            }
            Some(Tok::Op("~")) => {
                self.i += 1;
                Ok(!self.unary()?)
            }
            Some(Tok::Op("(")) => {
                self.i += 1;
                let v = self.binary(0)?;
                if self.peek_op() != Some(")") {
                    return Err("missing ')'".into());
                }
                self.i += 1;
                Ok(v)
            }
            Some(Tok::Num(n)) => {
                self.i += 1;
                Ok(n)
            }
            Some(Tok::Name(n)) => {
                self.i += 1;
                (self.name)(&n).ok_or_else(|| format!("unknown name '{n}'"))
            }
            Some(Tok::Op(o)) => Err(format!("unexpected '{o}'")),
            None => Err("missing value".into()),
        }
    }
}

/// Evaluate `s`; `name` gives the value of a name (None: unknown).
pub fn eval(s: &str, name: &dyn Fn(&str) -> Option<i64>) -> Result<i64, String> {
    let toks = lex(s)?;
    if toks.is_empty() {
        return Err("empty expression".into());
    }
    let mut p = P { toks, i: 0, name };
    let v = p.binary(0)?;
    if p.i != p.toks.len() {
        return Err(format!("unexpected text in '{s}'"));
    }
    Ok(v)
}

/// The values of a source's `NAME equ EXPR` lines (with or without a
/// colon) that can be computed from literals, earlier EQUs of the same
/// text and `known`; the rest (addresses, forward references) are left
/// out.
pub fn equ_values(text: &str, known: &HashMap<String, i64>) -> HashMap<String, i64> {
    let mut out: HashMap<String, i64> = HashMap::new();
    for line in text.lines() {
        let code = line.split(';').next().unwrap_or("");
        let Some(first) = code.chars().next() else { continue };
        if !(first.is_ascii_alphabetic() || first == '_') {
            continue;
        }
        let n = code.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(code.len());
        let name = &code[..n];
        let rest = code[n..].trim_start().trim_start_matches(':').trim_start();
        let Some((kw, expr)) = rest.split_once(char::is_whitespace) else { continue };
        if !kw.eq_ignore_ascii_case("equ") {
            continue;
        }
        let v = eval(expr.trim(), &|k| out.get(k).or_else(|| known.get(k)).copied());
        if let Ok(v) = v {
            out.insert(name.to_string(), v);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions() {
        let names = |n: &str| match n {
            "SPR_SLOTS" => Some(8),
            "S_X" => Some(1),
            _ => None,
        };
        assert_eq!(eval("32*SPR_SLOTS", &names), Ok(256));
        assert_eq!(eval("$100 + %101 - 0x10 + 'A'", &names), Ok(256 + 5 - 16 + 65));
        assert_eq!(eval("(1 << 4) | 3 & 1", &names), Ok(17));
        assert_eq!(eval("-S_X * 2", &names), Ok(-2));
        assert_eq!(eval("10 % 4", &names), Ok(2));
        assert!(eval("NOPE + 1", &names).is_err());
        assert!(eval("1 +", &names).is_err());
        assert_eq!(number("0FFh"), Some(255));
        let v = equ_values("A equ 5\nB: EQU A*2  ; comment\nC equ KIT_VARS+1\n  ld a,1\n", &HashMap::new());
        assert_eq!((v.get("A"), v.get("B"), v.get("C")), (Some(&5), Some(&10), None));
    }
}
