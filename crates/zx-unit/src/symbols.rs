//! Numbers and labels: `32768`, `$8000`, `#8000`, `0x8000`, `8000h`,
//! `%1010`, a symbol of the assembly (`player_x`, `main.loop`) and an
//! offset (`table+4`, `buf-1`).

/// Turns an address or value written as text into a number.
pub trait Resolve {
    fn address(&self, text: &str) -> Result<u16, String>;
}

/// A number in decimal, `$`/`#`/`0x` hex, `h` suffix hex, `%`/`0b`
/// binary (optionally negative), or a character in single quotes (`'K'`).
pub fn parse_number(t: &str) -> Option<i64> {
    let t = t.trim();
    // A character: 'A' (or "A" inside a TOML string: "'A'").
    let b = t.as_bytes();
    if b.len() == 3 && b[0] == b'\'' && b[2] == b'\'' && b[1].is_ascii() {
        return Some(b[1] as i64);
    }
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let v = if let Some(h) =
        t.strip_prefix('$').or_else(|| t.strip_prefix('#')).or_else(|| t.strip_prefix("0x")).or_else(|| t.strip_prefix("0X"))
    {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(b) = t.strip_prefix('%').or_else(|| t.strip_prefix("0b")) {
        i64::from_str_radix(b, 2).ok()?
    } else if let Some(h) = t.strip_suffix('h').or_else(|| t.strip_suffix('H')) {
        if !h.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        i64::from_str_radix(h, 16).ok()?
    } else if t.chars().all(|c| c.is_ascii_digit()) && !t.is_empty() {
        t.parse().ok()?
    } else {
        return None;
    };
    Some(if neg { -v } else { v })
}

/// The nearest label at or before `addr` (within 256 bytes), as `name` or
/// `name+n`; global labels are preferred to local ones at the same
/// address.
pub fn near_label(symbols: &[(String, u16)], addr: u16) -> Option<String> {
    let mut best: Option<(&str, u16)> = None;
    for (n, v) in symbols {
        if *v <= addr && addr - *v < 256 {
            let better = match best {
                None => true,
                Some((bn, bv)) => *v > bv || (*v == bv && bn.contains('.') && !n.contains('.')),
            };
            if better {
                best = Some((n, *v));
            }
        }
    }
    best.map(|(n, v)| if v == addr { n.to_string() } else { format!("{n}+{}", addr - v) })
}

/// An assembly's symbol table (labels and EQUs, local labels as
/// `global.local`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Symbols {
    /// Sorted by name.
    list: Vec<(String, u16)>,
}

impl Symbols {
    pub fn new(mut list: Vec<(String, u16)>) -> Symbols {
        list.sort();
        list.dedup_by(|a, b| a.0 == b.0);
        Symbols { list }
    }

    pub fn list(&self) -> &[(String, u16)] {
        &self.list
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<u16> {
        self.list.binary_search_by(|(n, _)| n.as_str().cmp(name)).ok().map(|i| self.list[i].1)
    }

    /// The nearest label at or before `addr` (see [`near_label`]).
    pub fn near(&self, addr: u16) -> Option<String> {
        near_label(&self.list, addr)
    }

    /// The first symbol value above `addr` (where a variable ends).
    pub fn next_after(&self, addr: u16) -> Option<u16> {
        self.list.iter().map(|(_, v)| *v).filter(|v| *v > addr).min()
    }
}

impl Resolve for Symbols {
    fn address(&self, text: &str) -> Result<u16, String> {
        let t = text.trim();
        if let Some(v) = parse_number(t) {
            return u16::try_from(v).map_err(|_| format!("{t} is out of range (0-65535)"));
        }
        let (name, offset) = match t.rfind(['+', '-']) {
            Some(i) if i > 0 => {
                let off = parse_number(t[i + 1..].trim()).ok_or_else(|| format!("bad offset in '{t}'"))?;
                (t[..i].trim(), if &t[i..i + 1] == "-" { -off } else { off })
            }
            _ => (t, 0),
        };
        let Some(v) = self.get(name) else {
            let close: Vec<&str> = self
                .list
                .iter()
                .filter(|(n, _)| n.eq_ignore_ascii_case(name) || n.ends_with(&format!(".{name}")))
                .map(|(n, _)| n.as_str())
                .take(5)
                .collect();
            return Err(if close.is_empty() {
                format!("unknown label '{name}'")
            } else {
                format!("unknown label '{name}' (did you mean {}?)", close.join(", "))
            });
        };
        let v = v as i64 + offset;
        u16::try_from(v).map_err(|_| format!("{t} = {v} is out of range"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_labels() {
        for (t, v) in [("32768", 32768), ("$8000", 0x8000), ("#ff", 255), ("0x10", 16), ("8000h", 0x8000), ("%101", 5), ("-1", -1)] {
            assert_eq!(parse_number(t), Some(v), "{t}");
        }
        assert_eq!(parse_number("abh"), None);
        assert_eq!(parse_number("'K'"), Some(75));
        let s = Symbols::new(vec![("main".into(), 0x8000), ("main.loop".into(), 0x8004), ("buf".into(), 0x9000)]);
        assert_eq!(s.address("main.loop"), Ok(0x8004));
        assert_eq!(s.address("buf+4"), Ok(0x9004));
        assert_eq!(s.address("buf-1"), Ok(0x8FFF));
        assert!(s.address("loop").unwrap_err().contains("did you mean main.loop"));
        assert_eq!(s.near(0x8004).as_deref(), Some("main.loop"));
        assert_eq!(s.near(0x8006).as_deref(), Some("main.loop+2"));
        assert_eq!(s.next_after(0x8000), Some(0x8004));
    }
}
