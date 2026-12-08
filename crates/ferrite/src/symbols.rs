//! Symbol tables for the debugger: loaded from files (several common
//! formats) or produced by the built-in assembler. Each source keeps its own
//! symbols, so reassembling or reloading replaces just that source.

use std::collections::{BTreeMap, HashMap};

#[derive(Default, Clone, Debug)]
pub struct Symbols {
    sources: BTreeMap<String, Vec<(String, u16)>>,
    by_addr: BTreeMap<u16, Vec<String>>,
    by_name: HashMap<String, u16>,
    /// Changes whenever the symbols do.
    generation: u64,
}

impl Symbols {
    /// Replace the symbols of `source` (e.g. a file name, "assembler").
    pub fn set_source(&mut self, source: &str, symbols: impl IntoIterator<Item = (String, u16)>) {
        self.sources.insert(source.to_string(), symbols.into_iter().collect());
        self.rebuild();
    }

    pub fn remove_source(&mut self, source: &str) {
        self.sources.remove(source);
        self.rebuild();
    }

    pub fn clear(&mut self) {
        self.sources.clear();
        self.rebuild();
    }

    pub fn sources(&self) -> impl Iterator<Item = (&str, usize)> {
        self.sources.iter().map(|(k, v)| (k.as_str(), v.len()))
    }

    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// Changes whenever the symbols do (for caches).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The symbol `name`, exactly (no case-insensitive fallback).
    pub fn exact(&self, name: &str) -> Option<u16> {
        self.by_name.get(name).copied()
    }

    fn rebuild(&mut self) {
        self.generation += 1;
        self.by_addr.clear();
        self.by_name.clear();
        for syms in self.sources.values() {
            for (name, addr) in syms {
                self.by_name.insert(name.clone(), *addr);
                self.by_addr.entry(*addr).or_default().push(name.clone());
            }
        }
        // Prefer global labels over locals (`main.loop`), then shorter names.
        for names in self.by_addr.values_mut() {
            names.sort_by_key(|n| (n.contains('.'), n.len()));
            names.dedup();
        }
    }

    /// The label at exactly `addr`.
    pub fn label(&self, addr: u16) -> Option<&str> {
        self.by_addr.get(&addr).and_then(|v| v.first()).map(String::as_str)
    }

    /// All labels at `addr`.
    pub fn labels(&self, addr: u16) -> &[String] {
        self.by_addr.get(&addr).map_or(&[], Vec::as_slice)
    }

    pub fn lookup(&self, name: &str) -> Option<u16> {
        self.by_name
            .get(name)
            .copied()
            .or_else(|| self.by_name.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, a)| *a))
    }

    /// The nearest label at or below `addr` (for "LABEL+3" and grouping).
    pub fn nearest(&self, addr: u16) -> Option<(&str, u16)> {
        self.by_addr.range(..=addr).next_back().and_then(|(a, v)| v.first().map(|n| (n.as_str(), *a)))
    }

    /// `LABEL`, `LABEL+3` (within 256 bytes), or `$1234`.
    pub fn describe(&self, addr: u16) -> String {
        match self.nearest(addr) {
            Some((n, a)) if a == addr => n.to_string(),
            Some((n, a)) if addr - a < 256 => format!("{n}+{}", addr - a),
            _ => format!("${addr:04X}"),
        }
    }

    /// Replace `$XXXX` operands in disassembly with their labels.
    pub fn annotate(&self, text: &str) -> String {
        if self.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len() + 8);
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'$' && i + 5 <= b.len() && b[i + 1..i + 5].iter().all(u8::is_ascii_hexdigit) {
                let next_is_hex = b.get(i + 5).is_some_and(u8::is_ascii_hexdigit);
                if !next_is_hex
                    && let Ok(v) = u16::from_str_radix(&text[i + 1..i + 5], 16)
                    && let Some(l) = self.label(v)
                {
                    out.push_str(l);
                    i += 5;
                    continue;
                }
            }
            out.push(b[i] as char);
            i += 1;
        }
        out
    }

    /// Address from text: a label, `$1234`, `0x1234`, `#1234`, `1234h`, or
    /// decimal digits.
    pub fn parse_address(&self, text: &str) -> Option<u16> {
        let t = text.trim();
        if t.is_empty() {
            return None;
        }
        if let Some(a) = self.lookup(t) {
            return Some(a);
        }
        parse_number(t, 10).filter(|v| *v <= 0xFFFF).map(|v| v as u16).or_else(|| {
            // Bare hex like "C000" or "ff".
            u32::from_str_radix(t, 16).ok().filter(|v| *v <= 0xFFFF).map(|v| v as u16)
        })
    }
}

/// `$1F`, `#1F`, `0x1F`, `1Fh`, `%101`, or digits in `default_radix`.
pub fn parse_number(t: &str, default_radix: u32) -> Option<u32> {
    let t = t.trim();
    let (digits, radix) = if let Some(h) = t.strip_prefix('$').or_else(|| t.strip_prefix('#')) {
        (h, 16)
    } else if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        (h, 16)
    } else if let Some(h) = t.strip_suffix(['h', 'H']) {
        (h, 16)
    } else if let Some(b) = t.strip_prefix('%') {
        (b, 2)
    } else {
        (t, default_radix)
    };
    if digits.is_empty() {
        return None;
    }
    u64::from_str_radix(digits, radix).ok().map(|v| (v & 0xFFFF_FFFF) as u32)
}

fn is_name(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_' || f == '.' || f == '@')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '@' | '?' | '!'))
}

/// Parse a symbol file. Understood line formats (comments after `;`):
///
/// * `LABEL EQU $1234`, `LABEL: EQU 0x00001234` (sjasmplus `--sym`),
///   `LABEL = 1234h`, `LABEL: equ 4660` (decimal unless marked as hex)
/// * `$1234 LABEL`, `1234 LABEL`, `0x1234 LABEL`, `1234: LABEL` (address
///   first: hex, as in Fuse/ZEsarUX/Pasmo-style lists)
///
/// Values above 64K (sjasmplus page:address) keep their low 16 bits.
pub fn parse_symbol_file(text: &str) -> Result<Vec<(String, u16)>, String> {
    let mut out = Vec::new();
    let mut bad = 0;
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('#') && !line[1..].starts_with(|c: char| c.is_ascii_hexdigit()) {
            continue;
        }
        let words: Vec<&str> = line.split(|c: char| c.is_whitespace()).filter(|w| !w.is_empty()).collect();
        let parsed = match words.as_slice() {
            [name, eq, value, ..] if matches!(eq.to_ascii_lowercase().as_str(), "equ" | "=" | "defl") => {
                let name = name.trim_end_matches(':');
                parse_number(value, 10).filter(|_| is_name(name)).map(|v| (name.to_string(), v as u16))
            }
            [name_eq_value] if name_eq_value.contains('=') => {
                let (n, v) = name_eq_value.split_once('=').unwrap();
                parse_number(v, 10)
                    .filter(|_| is_name(n.trim_end_matches(':')))
                    .map(|v| (n.trim_end_matches(':').to_string(), v as u16))
            }
            [addr, name, ..] => {
                let addr = addr.trim_end_matches(':');
                let name = name.trim_end_matches(':');
                parse_number(addr, 16).filter(|_| is_name(name)).map(|v| (name.to_string(), v as u16))
            }
            _ => None,
        };
        match parsed {
            Some(p) => out.push(p),
            None => bad += 1,
        }
    }
    if out.is_empty() {
        return Err(if bad > 0 { "no symbols recognised in this file".into() } else { "the file is empty".into() });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let text = "; comment\nSTART: EQU 0x00008000\nloop equ $8005\nDATA = 32768\n$C000 SCREEN_BUF\n5B00 printer\n0x9000: table\nVAL EQU 10h\n";
        let s = parse_symbol_file(text).unwrap();
        assert_eq!(
            s,
            vec![
                ("START".into(), 0x8000),
                ("loop".into(), 0x8005),
                ("DATA".into(), 32768),
                ("SCREEN_BUF".into(), 0xC000),
                ("printer".into(), 0x5B00),
                ("table".into(), 0x9000),
                ("VAL".into(), 0x10),
            ]
        );
    }

    #[test]
    fn lookups_and_annotation() {
        let mut s = Symbols::default();
        s.set_source("a", vec![("main".to_string(), 0x8000), ("main.loop".to_string(), 0x8003)]);
        s.set_source("b", vec![("print".to_string(), 0x8010)]);
        assert_eq!(s.label(0x8000), Some("main"));
        assert_eq!(s.describe(0x8005), "main.loop+2");
        assert_eq!(s.annotate("CALL $8010"), "CALL print");
        assert_eq!(s.annotate("LD HL,$80101"), "LD HL,$80101");
        assert_eq!(s.parse_address("print"), Some(0x8010));
        assert_eq!(s.parse_address("$4000"), Some(0x4000));
        assert_eq!(s.parse_address("C000"), Some(0xC000));
        s.remove_source("b");
        assert_eq!(s.lookup("print"), None);
    }
}
