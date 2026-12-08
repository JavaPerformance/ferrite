//! The inputs of a call in the JSON-shaped vocabulary shared by test files
//! (TOML) and the AI designer's `call_routine` tool (JSON):
//!
//! * `registers`: `{"A": 7, "HL": "buffer", "alt": {"HL": 0}}` (8-bit
//!   registers take 0-255 or -128..-1; 16-bit ones numbers or labels);
//! * `memory`: `[{"address": "x", "value": 1000, "size": 2}, {"address":
//!   "$C000", "hex": "3C 42"}, {"address": "buf", "bytes": [1, 2]},
//!   {"address": "name", "text": "PIP"}]`.
//!
//! Values stay unresolved ([`Num`]) until a symbol table is known.

use serde_json::Value;

use crate::call::{Reg, parse_hex};
use crate::symbols::{Resolve, parse_number};

/// A number, or text to resolve later (a number in any notation, a label,
/// `label+offset`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Num {
    Int(i64),
    Sym(String),
}

impl Num {
    /// From a JSON integer or string.
    pub fn from_json(v: &Value) -> Result<Num, String> {
        match v {
            Value::Number(n) => n.as_i64().map(Num::Int).ok_or_else(|| format!("{n} is not an integer")),
            Value::String(s) => Ok(match parse_number(s) {
                Some(n) => Num::Int(n),
                None => Num::Sym(s.trim().to_string()),
            }),
            other => Err(format!("expected a number or a label, found {}", kind(other))),
        }
    }

    pub fn resolve(&self, r: &dyn Resolve) -> Result<i64, String> {
        match self {
            Num::Int(n) => Ok(*n),
            Num::Sym(s) => r.address(s).map(|v| v as i64),
        }
    }

    /// An address: 0-65535.
    pub fn address(&self, r: &dyn Resolve) -> Result<u16, String> {
        let n = self.resolve(r)?;
        u16::try_from(n).map_err(|_| format!("address {n} is out of range (0-65535)"))
    }

    /// The label this was written as, if any.
    pub fn label(&self) -> Option<&str> {
        match self {
            Num::Sym(s) => Some(s),
            Num::Int(_) => None,
        }
    }
}

impl std::fmt::Display for Num {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Num::Int(n) if *n >= 0 => write!(f, "{n:04X}"),
            Num::Int(n) => write!(f, "{n}"),
            Num::Sym(s) => f.write_str(s),
        }
    }
}

/// A short name for a JSON value's type (errors).
pub fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "nothing",
        Value::Bool(_) => "true/false",
        Value::Number(_) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "a table",
    }
}

/// `registers`: register names to values (`alt` holds AF' BC' DE' HL').
pub fn registers(v: &Value, key: &str) -> Result<Vec<(Reg, Num)>, String> {
    let obj = v.as_object().ok_or_else(|| format!("{key}: expected a table of registers, e.g. {{ A = 7, HL = \"buffer\" }}"))?;
    let mut out = Vec::new();
    for (k, v) in obj {
        if k == "alt" {
            let alt = v.as_object().ok_or_else(|| format!("{key}.alt: expected a table (AF BC DE HL)"))?;
            for (k, v) in alt {
                let r = Reg::parse(&format!("alt.{k}")).ok_or_else(|| format!("{key}.alt.{k}: not AF, BC, DE or HL"))?;
                out.push((r, Num::from_json(v).map_err(|e| format!("{key}.alt.{k}: {e}"))?));
            }
            continue;
        }
        let r = Reg::parse(k)
            .filter(|r| Reg::INPUTS.contains(&r.name()) || matches!(r, Reg::AltAF | Reg::AltBC | Reg::AltDE | Reg::AltHL))
            .ok_or_else(|| format!("{key}.{k}: not a register to set (A F B C D E H L AF BC DE HL IX IY, alt; the stack is 'sp')"))?;
        out.push((r, Num::from_json(v).map_err(|e| format!("{key}.{k}: {e}"))?));
    }
    Ok(out)
}

/// Resolve and range-check register values.
pub fn resolve_registers(regs: &[(Reg, Num)], r: &dyn Resolve, key: &str) -> Result<Vec<(Reg, u16)>, String> {
    let name = |reg: Reg| match reg {
        Reg::AltAF => "alt.AF".to_string(),
        Reg::AltBC => "alt.BC".to_string(),
        Reg::AltDE => "alt.DE".to_string(),
        Reg::AltHL => "alt.HL".to_string(),
        _ => reg.name().to_string(),
    };
    regs.iter()
        .map(|(reg, n)| {
            let v = n.resolve(r).map_err(|e| format!("{key}.{}: {e}", name(*reg)))?;
            Ok((*reg, reg.value(v).map_err(|e| format!("{key}.{}: {e}", name(*reg)))?))
        })
        .collect()
}

/// Bytes to write or expect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    Bytes(Vec<u8>),
    /// A number or label: one byte (0-255, -128..-1) unless `size` is 2 or
    /// it is larger (then a little-endian word).
    Value { value: Num, size: Option<u8> },
    /// ASCII text.
    Text(String),
}

impl Data {
    pub fn resolve(&self, r: &dyn Resolve) -> Result<Vec<u8>, String> {
        match self {
            Data::Bytes(b) => Ok(b.clone()),
            Data::Text(t) => Ok(t.bytes().collect()),
            Data::Value { value, size } => {
                let n = value.resolve(r).map_err(|e| format!("value: {e}"))?;
                if !(-32768..=65535).contains(&n) {
                    return Err(format!("value: {n} does not fit in 16 bits"));
                }
                let w = (n & 0xFFFF) as u16;
                let size = size.unwrap_or(if (-128..=255).contains(&n) { 1 } else { 2 });
                if size == 1 && !(-128..=255).contains(&n) {
                    return Err(format!("value: {n} does not fit in a byte (size 2 for a word)"));
                }
                Ok(if size == 1 { vec![w as u8] } else { vec![w as u8, (w >> 8) as u8] })
            }
        }
    }

    /// The value as written (reports).
    pub fn describe(&self) -> Option<String> {
        match self {
            Data::Value { value: Num::Sym(s), .. } => Some(s.clone()),
            Data::Text(t) => Some(format!("{t:?}")),
            _ => None,
        }
    }
}

/// One `memory` item: an address and its data, plus anything else the
/// item may carry (`extra` keys the caller allows, e.g. `mask`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Poke {
    pub address: Num,
    pub data: Data,
    /// For expectations: compare only these bits of each byte.
    pub mask: Option<u8>,
}

/// One `{address, bytes | hex | value [+ size] | text}` item.
pub fn poke(v: &Value, key: &str, allow_mask: bool) -> Result<Poke, String> {
    let m = v.as_object().ok_or_else(|| format!("{key}: expected a table {{ address = ..., value = ... }}"))?;
    for k in m.keys() {
        let ok = matches!(k.as_str(), "address" | "bytes" | "hex" | "value" | "size" | "text") || (allow_mask && k == "mask");
        if !ok {
            return Err(format!(
                "{key}.{k}: unknown key (address, bytes, hex, value, size, text{})",
                if allow_mask { ", mask" } else { "" }
            ));
        }
    }
    let address = Num::from_json(m.get("address").ok_or_else(|| format!("{key}: needs an address"))?)
        .map_err(|e| format!("{key}.address: {e}"))?;
    let given = ["bytes", "hex", "value", "text"].iter().filter(|k| m.get(**k).is_some_and(|v| !v.is_null())).count();
    if given != 1 {
        return Err(format!("{key}: give exactly one of bytes, hex, value or text"));
    }
    let data = if let Some(b) = m.get("bytes") {
        let list = b.as_array().ok_or_else(|| format!("{key}.bytes: expected a list of bytes"))?;
        let mut out = Vec::new();
        for x in list {
            match x.as_i64() {
                Some(n) if (-128..=255).contains(&n) => out.push(n as u8),
                _ => return Err(format!("{key}.bytes: {x} is not a byte (0-255)")),
            }
        }
        Data::Bytes(out)
    } else if let Some(h) = m.get("hex") {
        Data::Bytes(parse_hex(h.as_str().ok_or_else(|| format!("{key}.hex: expected text"))?).map_err(|e| format!("{key}: {e}"))?)
    } else if let Some(t) = m.get("text") {
        let t = t.as_str().ok_or_else(|| format!("{key}.text: expected text"))?;
        if !t.is_ascii() {
            return Err(format!("{key}.text: ASCII only"));
        }
        Data::Text(t.to_string())
    } else {
        let size = match m.get("size") {
            None | Some(Value::Null) => None,
            Some(s) => match s.as_i64() {
                Some(1) => Some(1),
                Some(2) => Some(2),
                _ => return Err(format!("{key}.size: 1 or 2")),
            },
        };
        Data::Value { value: Num::from_json(&m["value"]).map_err(|e| format!("{key}.value: {e}"))?, size }
    };
    let mask = match m.get("mask") {
        None | Some(Value::Null) => None,
        Some(v) => match Num::from_json(v) {
            Ok(Num::Int(n)) if (0..=255).contains(&n) => Some(n as u8),
            _ => return Err(format!("{key}.mask: a byte (e.g. 0xF0)")),
        },
    };
    Ok(Poke { address, data, mask })
}

/// A `memory` list.
pub fn pokes(v: &Value, key: &str, allow_mask: bool) -> Result<Vec<Poke>, String> {
    let list = v.as_array().ok_or_else(|| format!("{key}: expected a list of {{ address = ..., value = ... }}"))?;
    list.iter().enumerate().map(|(i, p)| poke(p, &format!("{key}[{i}]"), allow_mask)).collect()
}

/// Resolve pokes to (address, bytes).
pub fn resolve_pokes(pokes: &[Poke], r: &dyn Resolve, key: &str) -> Result<Vec<(u16, Vec<u8>)>, String> {
    pokes
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let at = p.address.address(r).map_err(|e| format!("{key}[{i}].address: {e}"))?;
            let bytes = p.data.resolve(r).map_err(|e| format!("{key}[{i}].{e}"))?;
            Ok((at, bytes))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::symbols::Symbols;

    #[test]
    fn registers_and_pokes() {
        let s = Symbols::new(vec![("buf".into(), 0x9000), ("x".into(), 0x9100)]);
        let r = registers(&json!({"A": 7, "HL": "buf", "alt": {"HL": "$10"}}), "registers").unwrap();
        let v = resolve_registers(&r, &s, "registers").unwrap();
        assert!(v.contains(&(Reg::A, 7)) && v.contains(&(Reg::HL, 0x9000)) && v.contains(&(Reg::AltHL, 0x10)));
        let e = resolve_registers(&registers(&json!({"B": 300}), "registers").unwrap(), &s, "registers").unwrap_err();
        assert_eq!(e, "registers.B: 300 does not fit in 8 bits");
        assert!(registers(&json!({"SP": 1}), "registers").is_err());
        let p = pokes(
            &json!([{"address": "x", "value": 1000}, {"address": "buf+1", "hex": "3C 42"}, {"address": 0x9200, "text": "AB"}, {"address": "x", "value": "buf"}]),
            "memory",
            false,
        )
        .unwrap();
        let v = resolve_pokes(&p, &s, "memory").unwrap();
        assert_eq!(v, [(0x9100, vec![0xE8, 0x03]), (0x9001, vec![0x3C, 0x42]), (0x9200, vec![b'A', b'B']), (0x9100, vec![0x00, 0x90])]);
        assert!(pokes(&json!([{"address": 1, "value": 1, "hex": "00"}]), "memory", false).unwrap_err().contains("exactly one"));
        assert!(pokes(&json!([{"address": 1, "value": 1, "mask": 1}]), "memory", false).unwrap_err().contains("unknown key"));
        let e = resolve_pokes(&pokes(&json!([{"address": 1, "value": 300, "size": 1}]), "memory", false).unwrap(), &s, "memory");
        assert!(e.unwrap_err().contains("does not fit in a byte"));
    }
}
