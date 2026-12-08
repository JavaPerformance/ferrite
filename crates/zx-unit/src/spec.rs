//! The test file format (`tests/*.toml`): see README.md for the reference.
//!
//! A file holds optional file-wide settings (`model`, `[setup]`) and any
//! number of `[[test]]` tables. Registers and memory use the same words as
//! the AI designer's `call_routine` tool. Everything is parsed here
//! without a symbol table; labels are resolved when the tests run.

use serde_json::{Map, Value};
use zx::Model;

use crate::call::{FLAG_NAMES, Reg};
use crate::input::{self, Num, Poke, kind};

/// A parsed test file.
#[derive(Clone, Debug, Default)]
pub struct TestFile {
    /// Project-relative path.
    pub path: String,
    pub model: Option<Model>,
    pub setup: Option<Setup>,
    pub tests: Vec<TestSpec>,
    /// The file could not be read or parsed: (line, message).
    pub error: Option<(usize, String)>,
}

/// `[setup]`: run before each test of the file, from the clean state.
#[derive(Clone, Debug, Default)]
pub struct Setup {
    /// A routine to call first (it must return).
    pub call: Option<Num>,
    pub registers: Vec<(Reg, Num)>,
    pub memory: Vec<Poke>,
    /// The stack for the setup call and the file's tests.
    pub sp: Option<Num>,
    pub max_tstates: Option<u64>,
    pub line: usize,
}

/// One `[[test]]`.
#[derive(Clone, Debug)]
pub struct TestSpec {
    pub name: String,
    /// 1-based line of its `[[test]]` header.
    pub line: usize,
    pub routine: Num,
    pub registers: Vec<(Reg, Num)>,
    pub memory: Vec<Poke>,
    pub sp: Option<Num>,
    pub interrupts: bool,
    pub max_tstates: Option<u64>,
    pub breakpoints: Vec<Num>,
    pub expect: Expect,
    /// The test's table is malformed (it fails with this message).
    pub error: Option<String>,
    /// `function = "name"`: a compiled (C) function called with its
    /// arguments (`args`) by the default calling convention, instead of a
    /// routine with registers.
    pub function: Option<String>,
    /// `args = [1, 2]` or `args = { x = 1, y = 2 }` (by parameter name):
    /// for a function, or a routine with a `;@` contract (placed where
    /// its contract says).
    pub args: Vec<(Option<String>, Num)>,
}

impl TestSpec {
    /// A test that calls `routine` and expects it to return.
    pub fn new(name: impl Into<String>, routine: Num) -> TestSpec {
        TestSpec {
            name: name.into(),
            line: 0,
            routine,
            registers: Vec::new(),
            memory: Vec::new(),
            sp: None,
            interrupts: false,
            max_tstates: None,
            breakpoints: Vec::new(),
            expect: Expect::default(),
            error: None,
            function: None,
            args: Vec::new(),
        }
    }
}

/// What a test checks.
#[derive(Clone, Debug, Default)]
pub struct Expect {
    pub registers: Vec<RegExpect>,
    /// (bit of F, set?, how it was written).
    pub flags: Vec<(u8, bool, String)>,
    pub memory: Vec<Poke>,
    pub text: Vec<TextExpect>,
    pub screen: Vec<ScreenExpect>,
    /// Upper bound on the routine's T-states.
    pub max_cost: Option<u64>,
    pub stop: Stop,
    /// `expect = { result = N }`: a function's return value.
    pub result: Option<Num>,
}

/// How the call must end.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Stop {
    /// It returns (the default).
    #[default]
    Returns,
    /// `returns = false`: anything but a return.
    NotReturns,
    /// `stop = "limit" | "halt" | "breakpoint" | "crash"`.
    Is(String),
}

#[derive(Clone, Debug)]
pub struct RegExpect {
    pub reg: Reg,
    pub value: Num,
    /// Compare only these bits.
    pub mask: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKind {
    Contains,
    Equals,
    NotContains,
}

#[derive(Clone, Debug)]
pub struct TextExpect {
    pub kind: TextKind,
    pub text: String,
    /// A screen row (0-23); None: anywhere (`equals` needs a row).
    pub row: Option<usize>,
    /// Extra font to read with: a 768-byte font (codes 32-127) at an
    /// address, or Game Kit glyph planes.
    pub font: Option<Font>,
}

#[derive(Clone, Debug)]
pub enum Font {
    Linear(Num),
    Planes(Num),
}

/// The same byte everywhere (a number or label), or exact bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pattern {
    All(Num),
    Bytes(Vec<u8>),
}

/// A screen region check. Coordinates in pixels (converted from cells).
#[derive(Clone, Debug)]
pub struct ScreenExpect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub cells: bool,
    /// Attribute bytes of the cells covering the region, row by row.
    pub attrs: Option<Pattern>,
    /// Bitmap bytes, pixel row by pixel row (byte-aligned regions).
    pub pixels: Option<Pattern>,
    /// A PNG of the region (1x, from screen memory) to compare with.
    pub png: Option<String>,
}

impl ScreenExpect {
    /// "cells x 4-5, y 2" / "pixels x 0-15, y 8-23".
    pub fn describe(&self) -> String {
        let span = |a: usize, n: usize| if n <= 1 { a.to_string() } else { format!("{a}-{}", a + n - 1) };
        if self.cells {
            format!("cells x {}, y {}", span(self.x / 8, self.w / 8), span(self.y / 8, self.h / 8))
        } else {
            format!("pixels x {}, y {}", span(self.x, self.w), span(self.y, self.h))
        }
    }
}

/// Parse a test file's text. Never fails: errors go into `error` (the
/// whole file) or the test's `error`.
pub fn parse(path: &str, text: &str) -> TestFile {
    let mut file = TestFile { path: path.to_string(), ..Default::default() };
    let table: toml::Table = match toml::from_str(text) {
        Ok(t) => t,
        Err(e) => {
            let line = e.span().map_or(1, |s| text[..s.start.min(text.len())].lines().count().max(1));
            let msg = e.message().trim().to_string();
            file.error = Some((line, msg));
            return file;
        }
    };
    let Ok(Value::Object(root)) = serde_json::to_value(&table) else {
        file.error = Some((1, "not a table".into()));
        return file;
    };
    // Lines of the [[test]] headers, in order.
    let heads: Vec<usize> = text
        .lines()
        .enumerate()
        .filter(|(_, l)| {
            let t: String = l.split('#').next().unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect();
            t == "[[test]]"
        })
        .map(|(i, _)| i + 1)
        .collect();
    let setup_line = text.lines().position(|l| l.trim().starts_with("[setup]")).map_or(1, |i| i + 1);
    for (k, v) in &root {
        match k.as_str() {
            "model" => match v.as_str().map(|s| s.trim().to_ascii_lowercase()).and_then(|s| model_from(&s)) {
                Some(m) => file.model = Some(m),
                None => {
                    file.error = Some((1, format!("model: {v} is not a model (48k 128k plus2 plus2a plus3 16k pentagon tc2048)")));
                    return file;
                }
            },
            "setup" => match setup(v, setup_line) {
                Ok(s) => file.setup = Some(s),
                Err(e) => {
                    file.error = Some((setup_line, e));
                    return file;
                }
            },
            "test" => {
                let Some(list) = v.as_array() else {
                    file.error = Some((1, "test: write each test as a [[test]] table".into()));
                    return file;
                };
                for (i, t) in list.iter().enumerate() {
                    file.tests.push(test(t, heads.get(i).copied().unwrap_or(1), i));
                }
            }
            other => {
                file.error = Some((1, format!("unknown key '{other}' (model, [setup] and [[test]] tables)")));
                return file;
            }
        }
    }
    if file.tests.is_empty() && file.error.is_none() {
        file.error = Some((1, "no [[test]] tables in this file".into()));
    }
    file
}

fn model_from(s: &str) -> Option<Model> {
    Model::from_id(match s {
        "48" | "48k" => "48k",
        "128" | "128k" => "128k",
        "16" | "16k" => "16k",
        "+2" => "plus2",
        "+2a" => "plus2a",
        "+3" => "plus3",
        other => other,
    })
}

fn uint(v: &Value, key: &str) -> Result<u64, String> {
    match Num::from_json(v) {
        Ok(Num::Int(n)) if n >= 0 => Ok(n as u64),
        _ => Err(format!("{key}: expected a number of T-states, found {}", kind(v))),
    }
}

fn setup(v: &Value, line: usize) -> Result<Setup, String> {
    let m = v.as_object().ok_or("[setup] must be a table")?;
    let mut s = Setup { line, ..Default::default() };
    for (k, v) in m {
        match k.as_str() {
            "call" => s.call = Some(Num::from_json(v).map_err(|e| format!("setup.call: {e}"))?),
            "registers" => s.registers = input::registers(v, "setup.registers")?,
            "memory" => s.memory = input::pokes(v, "setup.memory", false)?,
            "sp" => s.sp = Some(Num::from_json(v).map_err(|e| format!("setup.sp: {e}"))?),
            "max_tstates" => s.max_tstates = Some(uint(v, "setup.max_tstates")?),
            other => return Err(format!("setup.{other}: unknown key (call, registers, memory, sp, max_tstates)")),
        }
    }
    Ok(s)
}

const TEST_KEYS: &str = "name, routine, function, args, registers, memory, sp, interrupts, max_tstates, breakpoints, expect, \
                         expect_memory, expect_text, expect_screen, max_cost, returns, stop";

fn test(v: &Value, line: usize, index: usize) -> TestSpec {
    let mut t = TestSpec::new(format!("test {}", index + 1), Num::Int(0));
    t.line = line;
    let Some(m) = v.as_object() else {
        t.error = Some("a test is a table".into());
        return t;
    };
    if let Some(n) = m.get("name").and_then(Value::as_str) {
        t.name = n.to_string();
    } else if let Some(r) = m.get("routine").or_else(|| m.get("function")).and_then(Value::as_str) {
        t.name = r.to_string();
    }
    if let Err(e) = fill_test(&mut t, m) {
        t.error = Some(e);
    }
    t
}

fn fill_test(t: &mut TestSpec, m: &Map<String, Value>) -> Result<(), String> {
    let mut have_routine = false;
    for (k, v) in m {
        match k.as_str() {
            "name" => {
                v.as_str().ok_or("name: expected text")?;
            }
            "routine" => {
                t.routine = Num::from_json(v).map_err(|e| format!("routine: {e}"))?;
                have_routine = true;
            }
            "function" => {
                let f = v.as_str().ok_or("function: the name of a compiled function")?.trim();
                if f.is_empty() {
                    return Err("function: the name of a compiled function".into());
                }
                t.function = Some(f.to_string());
                have_routine = true;
            }
            "args" => {
                t.args = match v {
                    Value::Array(a) => a
                        .iter()
                        .map(|x| Num::from_json(x).map(|n| (None, n)))
                        .collect::<Result<_, _>>()
                        .map_err(|e| format!("args: {e}"))?,
                    Value::Object(o) => o
                        .iter()
                        .map(|(k, x)| Num::from_json(x).map(|n| (Some(k.clone()), n)))
                        .collect::<Result<_, _>>()
                        .map_err(|e| format!("args: {e}"))?,
                    _ => return Err("args: a list [1, 2] or a table { x = 1 }".into()),
                };
            }
            "registers" => t.registers = input::registers(v, "registers")?,
            "memory" => t.memory = input::pokes(v, "memory", false)?,
            "sp" => t.sp = Some(Num::from_json(v).map_err(|e| format!("sp: {e}"))?),
            "interrupts" => t.interrupts = v.as_bool().ok_or("interrupts: true or false")?,
            "max_tstates" => t.max_tstates = Some(uint(v, "max_tstates")?),
            "breakpoints" => {
                let list = v.as_array().ok_or("breakpoints: expected a list of labels or addresses")?;
                t.breakpoints = list.iter().map(|b| Num::from_json(b).map_err(|e| format!("breakpoints: {e}"))).collect::<Result<_, _>>()?;
            }
            "expect" => expect_registers(&mut t.expect, v)?,
            "expect_memory" => {
                let v = if v.is_object() { Value::Array(vec![v.clone()]) } else { v.clone() };
                t.expect.memory = input::pokes(&v, "expect_memory", true)?;
            }
            "expect_text" => {
                let items = match v {
                    Value::Array(a) => a.clone(),
                    other => vec![other.clone()],
                };
                for (i, x) in items.iter().enumerate() {
                    t.expect.text.push(text_expect(x).map_err(|e| format!("expect_text[{i}]: {e}"))?);
                }
            }
            "expect_screen" => {
                let items = match v {
                    Value::Array(a) => a.clone(),
                    other => vec![other.clone()],
                };
                for (i, x) in items.iter().enumerate() {
                    t.expect.screen.push(screen_expect(x).map_err(|e| format!("expect_screen[{i}]: {e}"))?);
                }
            }
            "max_cost" => t.expect.max_cost = Some(uint(v, "max_cost")?),
            "returns" => {
                if !v.as_bool().ok_or("returns: true or false")? && t.expect.stop == Stop::Returns {
                    t.expect.stop = Stop::NotReturns;
                }
            }
            "stop" => {
                let s = v.as_str().ok_or("stop: returns, limit, halt, breakpoint or crash")?.trim().to_ascii_lowercase();
                t.expect.stop = match s.as_str() {
                    "returns" | "return" | "returned" | "ret" => Stop::Returns,
                    "limit" | "timeout" | "halt" | "breakpoint" | "crash" => {
                        Stop::Is(if s == "timeout" { "limit".into() } else { s })
                    }
                    _ => return Err(format!("stop: '{s}' is not returns, limit, halt, breakpoint or crash")),
                };
            }
            other => return Err(format!("unknown key '{other}' ({TEST_KEYS})")),
        }
    }
    if !have_routine {
        return Err("needs a routine (a label or address) or a function".into());
    }
    if t.function.is_some() && m.contains_key("routine") {
        return Err("give either routine or function".into());
    }
    if !t.args.is_empty() && t.function.is_none() && !matches!(t.routine, Num::Sym(_)) {
        return Err("args need a function, or a routine by name (with a ;@ contract)".into());
    }
    Ok(())
}

fn expect_registers(e: &mut Expect, v: &Value) -> Result<(), String> {
    let m = v.as_object().ok_or("expect: a table of registers and flags, e.g. { HL = 42, flags = \"Z NC\" }")?;
    for (k, v) in m {
        if k == "flags" {
            e.flags = flags(v)?;
            continue;
        }
        if k == "result" {
            e.result = Some(Num::from_json(v).map_err(|e| format!("expect.result: {e}"))?);
            continue;
        }
        if k == "alt" {
            let alt = v.as_object().ok_or("expect.alt: a table (AF BC DE HL)")?;
            for (k, v) in alt {
                let r = Reg::parse(&format!("alt.{k}")).ok_or_else(|| format!("expect.alt.{k}: not AF, BC, DE or HL"))?;
                e.registers.push(reg_expect(r, v, &format!("expect.alt.{k}"))?);
            }
            continue;
        }
        let r = Reg::parse(k).ok_or_else(|| {
            format!("expect.{k}: not a register or 'flags' (A F B C D E H L I AF BC DE HL IX IY SP PC, alt)")
        })?;
        e.registers.push(reg_expect(r, v, &format!("expect.{k}"))?);
    }
    Ok(())
}

fn reg_expect(reg: Reg, v: &Value, key: &str) -> Result<RegExpect, String> {
    if let Some(m) = v.as_object() {
        for k in m.keys() {
            if k != "value" && k != "mask" {
                return Err(format!("{key}.{k}: unknown key (value, mask)"));
            }
        }
        let value = Num::from_json(m.get("value").ok_or_else(|| format!("{key}: needs a value"))?).map_err(|e| format!("{key}.value: {e}"))?;
        let mask = match m.get("mask") {
            None => None,
            Some(x) => match Num::from_json(x) {
                Ok(Num::Int(n)) if (0..=0xFFFF).contains(&n) => Some(n as u16),
                _ => return Err(format!("{key}.mask: a number")),
            },
        };
        return Ok(RegExpect { reg, value, mask });
    }
    Ok(RegExpect { reg, value: Num::from_json(v).map_err(|e| format!("{key}: {e}"))?, mask: None })
}

/// `"Z NC"` (condition names: Z NZ C NC M P PE PO) or a table
/// `{ Z = true, H = false }` (S Z H PV N C).
pub fn flags(v: &Value) -> Result<Vec<(u8, bool, String)>, String> {
    let bit = |n: &str| FLAG_NAMES.iter().find(|(_, f)| f.eq_ignore_ascii_case(n)).map(|(b, _)| *b);
    match v {
        Value::String(s) => s
            .split([' ', ',', '\t'])
            .filter(|w| !w.is_empty())
            .map(|w| {
                let (b, set) = match w.to_ascii_uppercase().as_str() {
                    "Z" => (6, true),
                    "NZ" => (6, false),
                    "C" => (0, true),
                    "NC" => (0, false),
                    "M" => (7, true),
                    "P" => (7, false),
                    "PE" => (2, true),
                    "PO" => (2, false),
                    _ => {
                        return Err(format!(
                            "flags: '{w}' is not a condition (Z NZ C NC M P PE PO; for H and N use a table: {{ H = true }})"
                        ));
                    }
                };
                Ok((b, set, w.to_ascii_uppercase()))
            })
            .collect(),
        Value::Object(m) => m
            .iter()
            .map(|(k, v)| {
                let b = bit(k).ok_or_else(|| format!("flags.{k}: not a flag (S Z H PV N C)"))?;
                let set = v.as_bool().ok_or_else(|| format!("flags.{k}: true or false"))?;
                Ok((b, set, format!("{}={}", k.to_ascii_uppercase(), set as u8)))
            })
            .collect(),
        other => Err(format!("flags: expected text like \"Z NC\" or a table, found {}", kind(other))),
    }
}

fn text_expect(v: &Value) -> Result<TextExpect, String> {
    if let Some(s) = v.as_str() {
        return Ok(TextExpect { kind: TextKind::Contains, text: s.to_string(), row: None, font: None });
    }
    let m = v.as_object().ok_or("expected text, or a table { contains | equals | not_contains, row, font, glyphs }")?;
    let mut out: Option<TextExpect> = None;
    let mut row = None;
    let mut font = None;
    for (k, v) in m {
        match k.as_str() {
            "contains" | "equals" | "not_contains" => {
                if out.is_some() {
                    return Err("give one of contains, equals, not_contains".into());
                }
                let kind = match k.as_str() {
                    "contains" => TextKind::Contains,
                    "equals" => TextKind::Equals,
                    _ => TextKind::NotContains,
                };
                let text = v.as_str().ok_or_else(|| format!("{k}: expected text"))?.to_string();
                out = Some(TextExpect { kind, text, row: None, font: None });
            }
            "row" => match v.as_u64() {
                Some(r) if r < 24 => row = Some(r as usize),
                _ => return Err("row: 0-23".into()),
            },
            "font" => font = Some(Font::Linear(Num::from_json(v).map_err(|e| format!("font: {e}"))?)),
            "glyphs" => font = Some(Font::Planes(Num::from_json(v).map_err(|e| format!("glyphs: {e}"))?)),
            other => return Err(format!("unknown key '{other}' (contains, equals, not_contains, row, font, glyphs)")),
        }
    }
    let mut t = out.ok_or("give one of contains, equals, not_contains")?;
    if t.kind == TextKind::Equals && row.is_none() {
        return Err("equals needs a row".into());
    }
    t.row = row;
    t.font = font;
    Ok(t)
}

fn pattern(v: &Value, key: &str) -> Result<Pattern, String> {
    match v {
        // Hex bytes ("47 07"; one byte means every byte), else a label.
        Value::String(s) => match crate::call::parse_hex(s) {
            Ok(b) if b.len() > 1 => Ok(Pattern::Bytes(b)),
            Ok(b) if b.len() == 1 => Ok(Pattern::All(Num::Int(b[0] as i64))),
            _ if crate::symbols::parse_number(s).is_some() || s.trim().starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => {
                Ok(Pattern::All(Num::from_json(v)?))
            }
            Err(e) => Err(format!("{key}: {e}")),
            Ok(_) => Err(format!("{key}: no bytes")),
        },
        Value::Number(_) => Ok(Pattern::All(Num::from_json(v)?)),
        _ => Err(format!("{key}: a byte (all the same: a number or label) or hex text (each byte)")),
    }
}

fn screen_expect(v: &Value) -> Result<ScreenExpect, String> {
    let m = v.as_object().ok_or("expected a table { x, y, w, h, attrs | pixels | png }")?;
    let get = |k: &str| -> Result<usize, String> {
        m.get(k).and_then(Value::as_u64).map(|n| n as usize).ok_or_else(|| format!("needs {k} (a number)"))
    };
    let (x, y, w, h) = (get("x")?, get("y")?, get("w")?, get("h")?);
    let cells = match m.get("unit").map(|u| u.as_str()) {
        None | Some(Some("cells")) => true,
        Some(Some("pixels")) => false,
        _ => return Err("unit: cells or pixels".into()),
    };
    let k = if cells { 8 } else { 1 };
    let (x, y, w, h) = (x * k, y * k, w * k, h * k);
    if w == 0 || h == 0 || x + w > 256 || y + h > 192 {
        return Err(format!("the region x {x}, y {y}, {w}x{h} pixels is not inside the 256x192 screen"));
    }
    let mut s = ScreenExpect { x, y, w, h, cells, attrs: None, pixels: None, png: None };
    for (key, v) in m {
        match key.as_str() {
            "x" | "y" | "w" | "h" | "unit" => {}
            "attrs" => s.attrs = Some(pattern(v, "attrs")?),
            "pixels" => {
                if x % 8 != 0 || w % 8 != 0 {
                    return Err("pixels: the region must be byte-aligned (x and w multiples of 8 pixels)".into());
                }
                s.pixels = Some(pattern(v, "pixels")?);
            }
            "png" => s.png = Some(v.as_str().ok_or("png: a project file path")?.to_string()),
            other => return Err(format!("unknown key '{other}' (x, y, w, h, unit, attrs, pixels, png)")),
        }
    }
    if s.attrs.is_none() && s.pixels.is_none() && s.png.is_none() {
        return Err("give attrs, pixels or png".into());
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_file() {
        let text = r#"
model = "48k"
[setup]
call = "kit_init"
memory = [{ address = "seed", value = 1, size = 2 }]

[[test]]
name = "mul8 7x6"
routine = "mul8"
registers = { A = 7, E = 6 }
expect = { HL = 42, flags = "NC Z", F = { value = 0, mask = 0x80 } }
expect_memory = [{ address = "result", value = 42, size = 2, mask = 0xFF }]
max_cost = 600

[[test]]   # a comment
routine = "$8000"
expect_text = ["SCORE", { row = 0, equals = "HI" }]
expect_screen = { x = 0, y = 0, w = 2, h = 1, attrs = 0x47, pixels = "00 FF" }
stop = "limit"

[[test]]
routine = "x"
bogus = 1
"#;
        let f = parse("tests/t.toml", text);
        assert!(f.error.is_none(), "{:?}", f.error);
        assert_eq!(f.model, Some(Model::Spectrum48k));
        assert_eq!(f.setup.as_ref().unwrap().call, Some(Num::Sym("kit_init".into())));
        assert_eq!(f.tests.len(), 3);
        let t = &f.tests[0];
        assert_eq!((t.name.as_str(), t.line), ("mul8 7x6", 7));
        assert_eq!(t.expect.flags.len(), 2);
        assert_eq!(t.expect.registers.len(), 2);
        assert_eq!(t.expect.memory[0].mask, Some(0xFF));
        assert_eq!(t.expect.max_cost, Some(600));
        let t = &f.tests[1];
        assert_eq!((t.name.as_str(), t.line), ("$8000", 15));
        assert_eq!(t.routine, Num::Int(0x8000));
        assert_eq!(t.expect.text.len(), 2);
        assert_eq!(t.expect.screen[0].attrs, Some(Pattern::All(Num::Int(0x47))));
        assert_eq!(t.expect.screen[0].pixels, Some(Pattern::Bytes(vec![0, 0xFF])));
        assert_eq!(t.expect.stop, Stop::Is("limit".into()));
        assert!(f.tests[2].error.as_ref().unwrap().contains("unknown key 'bogus'"));
        // Syntax errors name their line.
        let f = parse("t.toml", "[[test]]\nroutine = \"x\"\nexpect = { A = }\n");
        assert_eq!(f.error.as_ref().unwrap().0, 3, "{:?}", f.error);
        assert!(parse("t.toml", "[[test]]\nname = \"x\"\n").tests[0].error.as_ref().unwrap().contains("needs a routine"));
        assert!(flags(&Value::String("H".into())).unwrap_err().contains("table"));
    }
}
