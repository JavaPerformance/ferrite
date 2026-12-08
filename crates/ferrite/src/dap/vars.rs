//! Scopes and variables (registers and flags, parameters, locals,
//! globals, the Kit's state; records, arrays and pointers expand through
//! `zxc_debug::expr`), `setVariable` for registers and simple variables,
//! and `evaluate` (source expressions, registers, symbols, `(addr)`).

use serde_json::{Value, json};
use zx::Condition;
use zxc_debug::expr::{Place, Scope, Shown, Syntax, Ty};
use zxdb::regs;

use super::adapter::Adapter;
use super::util::{mem_ref, parse_number};

/// What a `variablesReference` opens.
#[derive(Clone, Debug)]
pub enum Handle {
    Registers,
    Flags,
    Params {
        frame: usize,
    },
    Locals {
        frame: usize,
    },
    Globals,
    Kit,
    /// The parts of a record, array or pointer; `path` is the expression
    /// that names it (for evaluateName and setVariable).
    Children {
        ty: Ty,
        place: Place,
        path: Option<String>,
        indexed: bool,
        frame: usize,
    },
}

const REGS16: [&str; 14] = ["BC", "DE", "HL", "IX", "IY", "SP", "PC", "AF", "AF'", "BC'", "DE'", "HL'", "WZ", "IR"];
const FLAGS: [(&str, u8); 8] = [("S", 7), ("Z", 6), ("Y", 5), ("H", 4), ("X", 3), ("P/V", 2), ("N", 1), ("C", 0)];

fn hex8(v: u8) -> String {
    format!("${v:02X} ({v})")
}

fn hex16(v: u16) -> String {
    format!("${v:04X} ({v})")
}

/// A register's value by name (`HL`, `a`, `af'`, `IFF1`).
pub fn reg_get(c: &zx::z80::Z80, name: &str) -> Option<i64> {
    let n = name.trim().to_ascii_uppercase();
    let w = |v: u16| Some(v as i64);
    match n.as_str() {
        "AF" => w(c.af),
        "BC" => w(c.bc),
        "DE" => w(c.de),
        "HL" => w(c.hl),
        "IX" => w(c.ix),
        "IY" => w(c.iy),
        "SP" => w(c.sp),
        "PC" => w(c.pc),
        "AF'" => w(c.af_alt),
        "BC'" => w(c.bc_alt),
        "DE'" => w(c.de_alt),
        "HL'" => w(c.hl_alt),
        "WZ" => w(c.wz),
        "IR" => w((c.i as u16) << 8 | c.r as u16),
        "A" => w(c.af >> 8),
        "F" => w(c.af & 0xFF),
        "B" => w(c.bc >> 8),
        "C" => w(c.bc & 0xFF),
        "D" => w(c.de >> 8),
        "E" => w(c.de & 0xFF),
        "H" => w(c.hl >> 8),
        "L" => w(c.hl & 0xFF),
        "IXH" => w(c.ix >> 8),
        "IXL" => w(c.ix & 0xFF),
        "IYH" => w(c.iy >> 8),
        "IYL" => w(c.iy & 0xFF),
        "I" => w(c.i as u16),
        "R" => w(c.r as u16),
        "IM" => w(c.im as u16),
        "IFF1" => w(c.iff1 as u16),
        "IFF2" => w(c.iff2 as u16),
        _ => None,
    }
}

/// Set a register by name. False: no such register.
pub fn reg_set(c: &mut zx::z80::Z80, name: &str, v: i64) -> bool {
    let n = name.trim().to_ascii_uppercase();
    let w = v as u16;
    let b = v as u8 as u16;
    let hi = |x: u16| (x & 0x00FF) | b << 8;
    let lo = |x: u16| (x & 0xFF00) | b;
    match n.as_str() {
        "AF" => c.af = w,
        "BC" => c.bc = w,
        "DE" => c.de = w,
        "HL" => c.hl = w,
        "IX" => c.ix = w,
        "IY" => c.iy = w,
        "SP" => c.sp = w,
        "PC" => c.pc = w,
        "AF'" => c.af_alt = w,
        "BC'" => c.bc_alt = w,
        "DE'" => c.de_alt = w,
        "HL'" => c.hl_alt = w,
        "WZ" => c.wz = w,
        "IR" => {
            c.i = (w >> 8) as u8;
            c.r = w as u8;
        }
        "A" => c.af = hi(c.af),
        "F" => c.af = lo(c.af),
        "B" => c.bc = hi(c.bc),
        "C" => c.bc = lo(c.bc),
        "D" => c.de = hi(c.de),
        "E" => c.de = lo(c.de),
        "H" => c.hl = hi(c.hl),
        "L" => c.hl = lo(c.hl),
        "IXH" => c.ix = hi(c.ix),
        "IXL" => c.ix = lo(c.ix),
        "IYH" => c.iy = hi(c.iy),
        "IYL" => c.iy = lo(c.iy),
        "I" => c.i = v as u8,
        "R" => c.r = v as u8,
        "IM" => c.im = (v as u8).min(2),
        "IFF1" => c.iff1 = v != 0,
        "IFF2" => c.iff2 = v != 0,
        _ => return false,
    }
    true
}

fn is_16(name: &str) -> bool {
    REGS16.iter().any(|r| r.eq_ignore_ascii_case(name.trim()))
}

impl Adapter {
    pub(super) fn handle_ref(&mut self, h: Handle) -> i64 {
        self.handles.push(h);
        self.handles.len() as i64
    }

    pub(super) fn scopes(&mut self, a: &Value) -> Result<Value, String> {
        let frame = a.get("frameId").and_then(Value::as_i64).map_or(0, |f| (f - 1).max(0) as usize);
        let mut out = Vec::new();
        if self.info().is_some() {
            let p = self.handle_ref(Handle::Params { frame });
            out.push(json!({"name": "Parameters", "presentationHint": "arguments", "variablesReference": p, "expensive": false}));
            let l = self.handle_ref(Handle::Locals { frame });
            out.push(
                json!({"name": "Locals", "presentationHint": "locals", "variablesReference": l, "expensive": false}),
            );
        }
        let r = self.handle_ref(Handle::Registers);
        out.push(
            json!({"name": "Registers", "presentationHint": "registers", "variablesReference": r, "expensive": false}),
        );
        if self.info().is_some() {
            let g = self.handle_ref(Handle::Globals);
            out.push(json!({"name": "Globals", "variablesReference": g, "expensive": false}));
            if !self.kit_globals(true).is_empty() {
                let k = self.handle_ref(Handle::Kit);
                out.push(json!({"name": "Kit", "variablesReference": k, "expensive": false}));
            }
        }
        Ok(json!({"scopes": out}))
    }

    /// Is a global the Kit's (declared in a Kit module, outside the
    /// project's own files)? `kit`: the Kit's, else the program's.
    fn kit_globals(&self, kit: bool) -> Vec<String> {
        let Some(d) = self.info() else { return Vec::new() };
        let Some(m) = self.machine() else { return Vec::new() };
        let pc = m.cpu().pc;
        let mut out = Vec::new();
        for (v, _) in d.visible_variables(zxc_debug::Addr::flat(pc)) {
            let var = &d.variables[v as usize];
            let Some(s) = d.scopes.get(var.scope as usize) else { continue };
            if !matches!(s.kind, zxc_debug::ScopeKind::Program | zxc_debug::ScopeKind::File) {
                continue;
            }
            let file = s.file.and_then(|f| d.files.get(f as usize)).map(|f| f.path.as_str());
            let is_kit = file.is_some_and(is_kit_file) || (file.is_none() && is_kit_name(&var.name));
            if is_kit == kit {
                out.push(var.name.clone());
            }
        }
        out
    }

    fn frame_args(&self, frame: usize) -> Vec<Shown> {
        let Some(m) = self.machine() else { return Vec::new() };
        let r = regs(m);
        let mem = |a: u16| m.peek(a);
        self.engine.stack(&r, &mem).into_iter().nth(frame).map(|f| f.args).unwrap_or_default()
    }

    pub(super) fn variables(&mut self, a: &Value) -> Result<Value, String> {
        let r = a.get("variablesReference").and_then(Value::as_i64).unwrap_or(0);
        let h = self
            .handles
            .get((r - 1).max(0) as usize)
            .cloned()
            .filter(|_| r > 0)
            .ok_or("this variable is gone (the program ran on)")?;
        let m = self.machine().ok_or("no program")?;
        let c = m.cpu().clone();
        let regs_now = regs(m);
        let mut out: Vec<Value> = Vec::new();
        match h {
            Handle::Registers => {
                let flags = self.handle_ref(Handle::Flags);
                let m = self.machine().ok_or("no program")?;
                for n in [
                    "A", "F", "BC", "DE", "HL", "IX", "IY", "SP", "PC", "B", "C", "D", "E", "H", "L", "AF'", "BC'",
                    "DE'", "HL'", "I", "R", "IM", "IFF1", "IFF2",
                ] {
                    let v = reg_get(&c, n).unwrap_or(0);
                    let value = if n.starts_with("IFF") || n == "IM" {
                        v.to_string()
                    } else if is_16(n) {
                        hex16(v as u16)
                    } else {
                        hex8(v as u8)
                    };
                    let mut x = json!({"name": n, "value": value, "type": if is_16(n) { "word" } else { "byte" }, "evaluateName": n, "variablesReference": 0});
                    if n == "F" {
                        let f = c.af as u8;
                        let set: String = FLAGS
                            .iter()
                            .map(|(name, bit)| if f >> bit & 1 != 0 { name.chars().next().unwrap_or('?') } else { '-' })
                            .collect();
                        x["value"] = json!(format!("{} {set}", hex8(f)));
                        x["variablesReference"] = json!(flags);
                    }
                    if is_16(n) {
                        x["memoryReference"] = json!(mem_ref(v as u16));
                    }
                    out.push(x);
                }
                out.push(json!({"name": "T-state", "value": m.frame_tstate().to_string(), "variablesReference": 0, "presentationHint": {"attributes": ["readOnly"]}}));
                out.push(json!({"name": "Frame", "value": m.frame_count().to_string(), "variablesReference": 0, "presentationHint": {"attributes": ["readOnly"]}}));
                if !m.model().is_48k_class() {
                    out.push(json!({"name": "Paging", "value": m.paging_description(), "variablesReference": 0, "presentationHint": {"attributes": ["readOnly"]}}));
                }
            }
            Handle::Flags => {
                let f = c.af as u8;
                for (name, bit) in FLAGS {
                    out.push(json!({"name": name, "value": (f >> bit & 1).to_string(), "type": "flag", "variablesReference": 0}));
                }
            }
            Handle::Params { frame } => {
                for s in self.frame_args(frame) {
                    let n = s.name.clone();
                    out.push(self.shown_json(s, Some(n), frame));
                }
            }
            Handle::Locals { frame } => {
                let params: Vec<String> = self.frame_args(frame).into_iter().map(|s| s.name).collect();
                let m = self.machine().ok_or("no program")?;
                let mem = |a: u16| m.peek(a);
                let list = self.engine.locals(&regs_now, &mem, frame);
                for s in list.into_iter().filter(|s| !params.contains(&s.name)) {
                    let n = s.name.clone();
                    out.push(self.shown_json(s, Some(n), frame));
                }
            }
            Handle::Globals | Handle::Kit => {
                let kit = self.kit_globals(true);
                let m = self.machine().ok_or("no program")?;
                let mem = |a: u16| m.peek(a);
                let want_kit = matches!(h, Handle::Kit);
                let list = self.engine.globals(&regs_now, &mem);
                for s in list.into_iter().filter(|s| kit.contains(&s.name) == want_kit) {
                    let n = s.name.clone();
                    out.push(self.shown_json(s, Some(n), 0));
                }
            }
            Handle::Children { ty, place, path, indexed, frame } => {
                let m = self.machine().ok_or("no program")?;
                let mem = |a: u16| m.peek(a);
                let list = self.engine.expand(&ty, &place, &mem);
                let basic = self.syntax() == Syntax::Basic;
                for s in list {
                    let p = path.as_ref().and_then(|p| child_path(p, &s.name, basic, indexed));
                    out.push(self.shown_json(s, p, frame));
                }
            }
        }
        Ok(json!({"variables": out}))
    }

    pub(super) fn syntax(&self) -> Syntax {
        match (self.info(), self.machine()) {
            (Some(d), Some(m)) => zxdb::syntax_at(d, m.cpu().pc),
            _ => Syntax::C,
        }
    }

    /// A value for the client: its text (or why there is none), its type,
    /// and a reference to its parts.
    fn shown_json(&mut self, s: Shown, path: Option<String>, frame: usize) -> Value {
        let value = match &s.value {
            Ok(v) => v.clone(),
            Err(e) => format!("<{e}>"),
        };
        let mut v = json!({"name": s.name, "value": value, "type": s.type_name, "variablesReference": 0});
        if let Some(p) = &path {
            v["evaluateName"] = json!(p);
        }
        if let Some((ty, place)) = s.children {
            if let Place::Mem(a) = place {
                v["memoryReference"] = json!(mem_ref(a));
            }
            let indexed = s.name.starts_with('[');
            let r = self.handle_ref(Handle::Children { ty, place, path, indexed, frame });
            v["variablesReference"] = json!(r);
        } else if let Some(p) = &path
            && let Ok((a, _, _)) = self.address_of(p, frame)
        {
            v["memoryReference"] = json!(mem_ref(a));
        }
        v
    }

    /// The expression naming `name` inside the container `r`.
    pub(super) fn evaluate_name(&self, r: i64, name: &str) -> Option<String> {
        match self.handles.get((r - 1) as usize)? {
            Handle::Registers | Handle::Flags => None,
            Handle::Params { .. } | Handle::Locals { .. } | Handle::Globals | Handle::Kit => Some(name.to_string()),
            Handle::Children { path, indexed, .. } => {
                child_path(path.as_ref()?, name, self.syntax() == Syntax::Basic, *indexed)
            }
        }
    }

    fn frame_of(&self, r: i64) -> usize {
        match self.handles.get((r - 1).max(0) as usize) {
            Some(Handle::Params { frame } | Handle::Locals { frame } | Handle::Children { frame, .. }) => *frame,
            _ => 0,
        }
    }

    /// The address, size and type name of an lvalue in a frame.
    pub(super) fn address_of(&self, text: &str, frame: usize) -> Result<(u16, u16, String), String> {
        let d = self.info().ok_or("no debug info")?;
        let m = self.machine().ok_or("no program")?;
        let r = regs(m);
        let mem = |a: u16| m.peek(a);
        let stack = if frame > 0 { self.engine.stack(&r, &mem) } else { Vec::new() };
        let scope = match stack.get(frame) {
            Some(f) if frame > 0 => Scope {
                regs: zxc_debug::Regs { pc: f.pc.wrapping_sub(1), sp: f.sp, ix: f.ix, ..Default::default() },
                mem: &mem,
                outer: true,
            },
            _ => Scope { regs: r, mem: &mem, outer: false },
        };
        let (a, len, ty) = zxc_debug::expr::address_of(d, text, zxdb::syntax_at(d, scope.regs.pc), &scope)?;
        Ok((a, len, zxc_debug::expr::type_name(d, &ty)))
    }

    /// A value typed by the user: a number, or an expression in the
    /// frame's language with a whole-number value.
    fn value_of(&self, text: &str, frame: usize) -> Result<i64, String> {
        if let Some(v) = parse_number(text) {
            return Ok(v);
        }
        if let Some(c) = self.machine().map(|m| m.cpu().clone())
            && let Some(v) = reg_get(&c, text)
        {
            return Ok(v);
        }
        let m = self.machine().ok_or("no program")?;
        let r = regs(m);
        let mem = |a: u16| m.peek(a);
        let s = self.engine.evaluate(text, &r, &mem, frame);
        let v = s.value?;
        v.split_whitespace().next().and_then(parse_number).ok_or_else(|| format!("{text} = {v}: not a whole number"))
    }

    pub(super) fn set_variable(&mut self, a: &Value) -> Result<Value, String> {
        let r = a.get("variablesReference").and_then(Value::as_i64).unwrap_or(0);
        let name = a.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let text = a.get("value").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let h = self
            .handles
            .get((r - 1).max(0) as usize)
            .cloned()
            .filter(|_| r > 0)
            .ok_or("this variable is gone (the program ran on)")?;
        let frame = self.frame_of(r);
        match h {
            Handle::Registers => {
                let v = self.value_of(&text, frame)?;
                let m = &mut self.prog.as_mut().ok_or("no program")?.machine;
                if !reg_set(m.cpu_mut(), &name, v) {
                    return Err(format!("{name} cannot be set"));
                }
                let now = reg_get(m.cpu(), &name).unwrap_or(0);
                let value = if name.starts_with("IFF") || name == "IM" {
                    now.to_string()
                } else if is_16(&name) {
                    hex16(now as u16)
                } else {
                    hex8(now as u8)
                };
                self.event("invalidated", json!({"areas": ["variables"]}));
                Ok(json!({"value": value, "variablesReference": 0}))
            }
            Handle::Flags => {
                let v = self.value_of(&text, frame)? != 0;
                let (_, bit) = FLAGS.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)).ok_or("no such flag")?;
                let m = &mut self.prog.as_mut().ok_or("no program")?.machine;
                let c = m.cpu_mut();
                c.af = if v { c.af | 1 << bit } else { c.af & !(1 << bit) };
                self.event("invalidated", json!({"areas": ["variables"]}));
                Ok(json!({"value": (v as u8).to_string(), "variablesReference": 0}))
            }
            _ => {
                let path = self.evaluate_name(r, &name).ok_or_else(|| format!("{name} cannot be set"))?;
                let (addr, len, ty) = self.address_of(&path, frame)?;
                let lt = ty.to_ascii_lowercase();
                if lt.contains("float")
                    || lt.contains("fixed")
                    || lt.contains("string")
                    || lt.contains('[')
                    || lt.contains("struct")
                    || len > 4
                {
                    return Err(format!(
                        "{path} ({ty}): only whole-number variables can be set here (use writeMemory for others)"
                    ));
                }
                let v = self.value_of(&text, frame)?;
                let m = &mut self.prog.as_mut().ok_or("no program")?.machine;
                for i in 0..len {
                    m.poke(addr.wrapping_add(i), (v >> (8 * i)) as u8);
                }
                let m = self.machine().ok_or("no program")?;
                let rr = regs(m);
                let mem = |x: u16| m.peek(x);
                let s = self.engine.evaluate(&path, &rr, &mem, frame);
                let value = s.value.unwrap_or_else(|e| format!("<{e}>"));
                self.event("invalidated", json!({"areas": ["variables"]}));
                Ok(json!({"value": value, "type": s.type_name, "variablesReference": 0}))
            }
        }
    }

    /// `evaluate`: a source expression in the frame (C or BASIC), else a
    /// register, a symbol, `(addr)` and arithmetic in the emulator's
    /// condition language with symbols replaced by their addresses.
    pub(super) fn evaluate(&mut self, a: &Value) -> Result<Value, String> {
        let text = a.get("expression").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let frame = a.get("frameId").and_then(Value::as_i64).map_or(0, |f| (f - 1).max(0) as usize);
        let context = a.get("context").and_then(Value::as_str).unwrap_or("repl");
        if text.is_empty() {
            return Err("nothing to evaluate".into());
        }
        let m = self.machine().ok_or("no program")?;
        let c = m.cpu().clone();
        // `(addr)`, `(label)`, `(HL)`: the byte and word there.
        if let Some(inner) = text.strip_prefix('(').and_then(|t| t.strip_suffix(')'))
            && !inner.contains(['(', ')'])
        {
            let inner = inner.trim();
            let a = parse_number(inner)
                .or_else(|| reg_get(&c, inner).filter(|_| is_16(inner)))
                .or_else(|| self.prog.as_ref()?.symbols.iter().find(|(n, _)| n == inner).map(|(_, v)| *v as i64));
            if let Some(a) = a.filter(|a| (0..=0xFFFF).contains(a)) {
                let a = a as u16;
                let (b, w) = (m.peek(a), u16::from_le_bytes([m.peek(a), m.peek(a.wrapping_add(1))]));
                return Ok(json!({"result": format!("byte ${b:02X} ({b}), word ${w:04X} ({w})"), "type": "memory",
                    "variablesReference": 0, "memoryReference": mem_ref(a)}));
            }
        }
        // Source variables first (in C a `c` is the variable, not the register).
        let mut why = None;
        if self.info().is_some() {
            let r = regs(m);
            let mem = |x: u16| m.peek(x);
            let s = self.engine.evaluate(&text, &r, &mem, frame);
            match &s.value {
                Ok(_) => {
                    let v = self.shown_json(s, Some(text.clone()), frame);
                    return Ok(
                        json!({"result": v["value"], "type": v["type"], "variablesReference": v["variablesReference"],
                        "memoryReference": v.get("memoryReference").cloned().unwrap_or(Value::Null)}),
                    );
                }
                Err(e) => why = Some(e.clone()),
            }
        }
        if let Some(v) = reg_get(&c, &text) {
            let s = if is_16(&text) {
                hex16(v as u16)
            } else if text.to_ascii_uppercase().starts_with("IFF") || text.eq_ignore_ascii_case("IM") {
                v.to_string()
            } else {
                hex8(v as u8)
            };
            let mut out = json!({"result": s, "type": "register", "variablesReference": 0});
            if is_16(&text) {
                out["memoryReference"] = json!(mem_ref(v as u16));
            }
            return Ok(out);
        }
        // A symbol alone: its address and what is there.
        let m = self.machine().ok_or("no program")?;
        if let Some(addr) = self.prog.as_ref().and_then(|p| p.symbols.iter().find(|(n, _)| *n == text).map(|(_, v)| *v))
        {
            let b = m.peek(addr);
            let w = u16::from_le_bytes([b, m.peek(addr.wrapping_add(1))]);
            return Ok(
                json!({"result": format!("${addr:04X} ({addr}): byte ${b:02X} ({b}), word ${w:04X} ({w})"), "type": "label",
                "variablesReference": 0, "memoryReference": mem_ref(addr)}),
            );
        }
        // The emulator's expressions, with symbols as numbers.
        let replaced = self.replace_symbols(&text);
        match Condition::parse(&replaced) {
            Ok(cond) => {
                let mem = |x: u16| m.peek(x);
                let v = cond.value(m.cpu(), &mem, m.frame_tstate(), m.frame_count());
                let s = if (0..=0xFFFF).contains(&v) { format!("${:04X} ({v})", v as u16) } else { v.to_string() };
                let mut out = json!({"result": s, "variablesReference": 0});
                if (0..=0xFFFF).contains(&v) {
                    out["memoryReference"] = json!(mem_ref(v as u16));
                }
                Ok(out)
            }
            Err(e) => {
                if context == "hover" {
                    Err("not available".into())
                } else {
                    Err(why.unwrap_or(e))
                }
            }
        }
    }

    /// Replace the symbols (labels) in `text` by `$XXXX`.
    fn replace_symbols(&self, text: &str) -> String {
        let Some(p) = self.prog.as_ref() else { return text.to_string() };
        let mut out = String::new();
        let b: Vec<char> = text.chars().collect();
        let mut i = 0;
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
        while i < b.len() {
            if (b[i].is_alphabetic() || b[i] == '_')
                && (i == 0 || !word(b[i - 1]) && b[i - 1] != '$' && b[i - 1] != '#')
            {
                let mut e = i;
                while e < b.len() && word(b[e]) {
                    e += 1;
                }
                let w: String = b[i..e].iter().collect();
                // A register name stays a register.
                let is_reg = w.len() <= 4 && Condition::parse(&w).is_ok();
                match p.symbols.iter().find(|(n, _)| *n == w) {
                    Some((_, v)) if !is_reg => out += &format!("${v:04X}"),
                    _ => out += &w,
                }
                i = e;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        out
    }
}

/// The expression of a part: `p.x`, `a[3]` (BASIC `a(3)`, `grid(3, 4)`),
/// `*p`.
fn child_path(parent: &str, child: &str, basic: bool, parent_indexed: bool) -> Option<String> {
    if let Some(i) = child.strip_prefix('[').and_then(|c| c.strip_suffix(']')) {
        return Some(if basic {
            match (parent_indexed, parent.strip_suffix(')')) {
                (true, Some(p)) => format!("{p}, {i})"),
                _ => format!("{parent}({i})"),
            }
        } else {
            format!("{parent}[{i}]")
        });
    }
    if child.starts_with("*(") {
        return (!basic).then(|| format!("*{parent}"));
    }
    Some(format!("{parent}.{child}"))
}

/// A Kit module's path (`../core.asm`, `kit/sprites.asm`).
fn is_kit_file(p: &str) -> bool {
    let p = p.replace('\\', "/");
    p.starts_with("../") || p.starts_with("kit/") || p.contains("/kit/") || p.starts_with("games/kit/")
}

/// A Kit symbol by its prefix (data with no file).
fn is_kit_name(n: &str) -> bool {
    n.starts_with("kit_") || n.starts_with("fr_") || n.starts_with("FR_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_paths() {
        assert_eq!(child_path("hero", "score", false, false).as_deref(), Some("hero.score"));
        assert_eq!(child_path("pts", "[3]", false, false).as_deref(), Some("pts[3]"));
        assert_eq!(child_path("grid", "[3]", true, false).as_deref(), Some("grid(3)"));
        assert_eq!(child_path("grid(3)", "[4]", true, true).as_deref(), Some("grid(3, 4)"));
        assert_eq!(child_path("p", "*($8000)", false, false).as_deref(), Some("*p"));
        let mut c = zx::z80::Z80::new();
        assert!(reg_set(&mut c, "hl", 0x1234) && reg_set(&mut c, "A", 0x56) && reg_set(&mut c, "c", 7));
        assert_eq!((c.hl, c.af >> 8, c.bc & 0xFF), (0x1234, 0x56, 7));
        assert_eq!(reg_get(&c, "H"), Some(0x12));
        assert!(!reg_set(&mut c, "Q", 1));
    }
}
