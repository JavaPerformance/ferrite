//! Machine-readable routine contracts: the `;@` lines inside an asm
//! routine's header comment (docs/compilers/DESIGN.md section 4).
//!
//! ```text
//! ;@ name(LOC=param:type, ...) -> LOC=out:type, ...
//! ;@   clobbers AF AF' D HL      changed and not outputs
//! ;@   cost 386                  T-states (N | A..B | ~N, optionally "per char")
//! ;@   stack 4                   most bytes pushed below the return address
//! ;@   di | ei                   leaves interrupts off / on
//! ;@   pure                      writes no memory, result depends only on inputs
//! ;@   noreturn
//! ;@   pages none                never pages $C000-$FFFF nor uses memory there (M10b)
//! ;@   requires kit_init called  precondition, free text
//! ;@ var frames:u16 volatile     a data label exported as a variable
//! ;@ const SPR_SLOTS             an EQU exported as a constant
//! ```
//!
//! Records, Kit modules and patched call sites (M4):
//!
//! ```text
//! ;@ struct sprite 32            a record type (size optional)
//! ;@   field x:u8 @S_X           name:type at the next offset, or @offset
//! ;@   field user:u8[16]         arrays; pointers ptr<sprite>; nested records
//! ;@ var spr_tab:sprite[8]       typed variables (records, arrays)
//! ;@ module sprites uses core bg a Kit module ([kit] modules = [...])
//! ;@ config SPR_SLOTS 8          an EQU the game may set in [kit] (default)
//! ;@ reserve SPR_TAB 32*SPR_SLOTS page fast   memory the layout step places
//! ;@ patch .cc -> fwd_copy bwd_copy           a self-modifying CALL/JP's targets
//! ;@ callback task_fn(A=elapsed:u8)          a routine shape; fields fn<task_fn>
//! ```
//!
//! Every register that is neither an output nor clobbered is preserved,
//! including F. The one-line form (`name(...) -> ... clobbers AF cost 386`)
//! is used by C's `__contract(...)` and by generated bindings.
//!
//! [`default_abi`] gives the contract of the default calling convention;
//! [`check`] is the static checker that follows the assembled code and
//! reports registers changed but not declared.

#![forbid(unsafe_code)]

pub mod bind;
mod check;
pub mod eval;
pub mod pages;
mod regs;

pub use check::{CheckOptions, CheckResult, Ints as IntState, check, check_with};
pub use regs::{Cond, RegSet, reg_bytes};

use std::fmt;

/// Where a parameter or result is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Loc {
    /// One 8-bit register (`A`, `B`, ..., `IXH`).
    Reg8(String),
    /// A 16-bit pair (`BC`, `DE`, `HL`, `IX`, `IY`).
    Reg16(String),
    /// 32 bits in DE (high) and HL (low).
    Dehl,
    /// 32 bits in BC (high) and DE (low).
    Bcde,
    /// The ROM float order: A = exponent, E D C B = mantissa.
    Aedcb,
    /// Pushed right to left, caller pops.
    Stack,
    /// A bool result in a flag condition.
    Flag(Cond),
}

impl Loc {
    pub fn parse(s: &str) -> Option<Loc> {
        let u = s.to_ascii_uppercase();
        Some(match u.as_str() {
            "A" | "B" | "C" | "D" | "E" | "H" | "L" | "IXH" | "IXL" | "IYH" | "IYL" => Loc::Reg8(u),
            "BC" | "DE" | "HL" | "IX" | "IY" => Loc::Reg16(u),
            "DEHL" => Loc::Dehl,
            "BCDE" => Loc::Bcde,
            "AEDCB" => Loc::Aedcb,
            "STACK" => Loc::Stack,
            _ => Loc::Flag(Cond::parse(&u)?),
        })
    }

    /// `C` is register C as an input and the carry flag as an output (a
    /// non-bool output `C` is the register: see `parse_param`).
    pub fn parse_output(s: &str) -> Option<Loc> {
        let u = s.to_ascii_uppercase();
        match u.as_str() {
            "Z" | "NZ" | "C" | "NC" | "PE" | "PO" | "P" | "M" => Some(Loc::Flag(Cond::parse(&u)?)),
            _ => Loc::parse(s),
        }
    }

    /// Register bytes this location occupies.
    pub fn regs(&self) -> RegSet {
        match self {
            Loc::Reg8(r) | Loc::Reg16(r) => RegSet::parse_item(r).unwrap_or_default(),
            Loc::Dehl => RegSet::parse_item("DE").unwrap() | RegSet::parse_item("HL").unwrap(),
            Loc::Bcde => RegSet::parse_item("BC").unwrap() | RegSet::parse_item("DE").unwrap(),
            Loc::Aedcb => RegSet::parse_item("A").unwrap() | RegSet::parse_item("BC").unwrap() | RegSet::parse_item("DE").unwrap(),
            Loc::Stack => RegSet::EMPTY,
            Loc::Flag(_) => RegSet::parse_item("F").unwrap(),
        }
    }

    /// Size in bytes the location holds (0 for the stack and flags).
    pub fn bytes(&self) -> u8 {
        match self {
            Loc::Reg8(_) => 1,
            Loc::Reg16(_) => 2,
            Loc::Dehl | Loc::Bcde => 4,
            Loc::Aedcb => 5,
            Loc::Stack | Loc::Flag(_) => 0,
        }
    }
}

impl fmt::Display for Loc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Loc::Reg8(r) | Loc::Reg16(r) => f.write_str(r),
            Loc::Dehl => f.write_str("DEHL"),
            Loc::Bcde => f.write_str("BCDE"),
            Loc::Aedcb => f.write_str("AEDCB"),
            Loc::Stack => f.write_str("stack"),
            Loc::Flag(c) => f.write_str(c.name()),
        }
    }
}

/// Contract value types.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CType {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    Bool,
    Char,
    /// `ptr` or `ptr<T>` (T is kept as written).
    Ptr(Option<String>),
    Fixed,
    Float,
    Fn,
    /// A `;@ struct` record (fields and variables only).
    Struct(String),
    /// `fn<NAME>`: the address of a routine of the `;@ callback NAME(...)`
    /// shape.
    Callback(String),
    /// `T[N]` (fields and variables only): the length as written (a
    /// number or a const's name; empty for `T[]`).
    Array(Box<CType>, String),
    /// `i16.8` / `u16.8` (record fields only): 16.8 fixed point, 3
    /// bytes: a fraction byte (1/256) then a 16-bit integer part. C and
    /// BASIC see the parts (`x_frac`, `x`); the debugger the value.
    Fixed8 { signed: bool },
}

impl CType {
    /// A field's or variable's type: the scalar types, `ptr<T>`, a record
    /// name and arrays `T[N]`.
    pub fn parse_data(s: &str) -> Option<CType> {
        let s = s.trim();
        if let Some(open) = s.find('[')
            && s.ends_with(']')
        {
            // `T[A][B]`: A rows of B (as in C); only the first may be `[]`.
            let len = s[open + 1..].split(']').next()?.trim();
            let rest = &s[open + 1 + s[open + 1..].find(']')? + 1..];
            // A number, a const's name, or an expression of them
            // (`MAP_ITEMS/8`), as in `;@ reserve`.
            if !(len.is_empty() || len.bytes().all(|b| b.is_ascii_alphanumeric() || b"_$%+-*/() ".contains(&b))) {
                return None;
            }
            let elem = CType::parse_data(&format!("{}{rest}", &s[..open]))?;
            if let CType::Array(_, n) = &elem
                && n.is_empty()
            {
                return None;
            }
            if matches!(elem, CType::Array(..)) && !rest.starts_with('[') {
                return None;
            }
            return Some(CType::Array(Box::new(elem), len.to_string()));
        }
        match s {
            "i16.8" => return Some(CType::Fixed8 { signed: true }),
            "u16.8" => return Some(CType::Fixed8 { signed: false }),
            _ => {}
        }
        if let Some(t) = CType::parse(s) {
            return Some(t);
        }
        is_ident(s).then(|| CType::Struct(s.to_string()))
    }

    pub fn parse(s: &str) -> Option<CType> {
        Some(match s {
            "u8" => CType::U8,
            "i8" => CType::I8,
            "u16" => CType::U16,
            "i16" => CType::I16,
            "u32" => CType::U32,
            "i32" => CType::I32,
            "bool" => CType::Bool,
            "char" => CType::Char,
            "ptr" => CType::Ptr(None),
            "fixed" => CType::Fixed,
            "float" => CType::Float,
            "fn" => CType::Fn,
            _ => {
                if let Some(cb) = s.strip_prefix("fn<").and_then(|x| x.strip_suffix('>')) {
                    return is_ident(cb).then(|| CType::Callback(cb.to_string()));
                }
                let inner = s.strip_prefix("ptr<")?.strip_suffix('>')?;
                if inner.is_empty() {
                    return None;
                }
                CType::Ptr(Some(inner.to_string()))
            }
        })
    }

    /// Size of a scalar (0 for records and arrays: see [`bind::type_size`]).
    pub fn bytes(&self) -> u8 {
        match self {
            CType::U8 | CType::I8 | CType::Bool | CType::Char => 1,
            CType::U16 | CType::I16 | CType::Ptr(_) | CType::Fn | CType::Callback(_) => 2,
            CType::U32 | CType::I32 | CType::Fixed => 4,
            CType::Float => 5,
            CType::Fixed8 { .. } => 3,
            CType::Struct(_) | CType::Array(..) => 0,
        }
    }

    pub fn signed(&self) -> bool {
        matches!(self, CType::I8 | CType::I16 | CType::I32 | CType::Fixed | CType::Float | CType::Fixed8 { signed: true })
    }
}

impl fmt::Display for CType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            CType::U8 => "u8",
            CType::I8 => "i8",
            CType::U16 => "u16",
            CType::I16 => "i16",
            CType::U32 => "u32",
            CType::I32 => "i32",
            CType::Bool => "bool",
            CType::Char => "char",
            CType::Ptr(None) => "ptr",
            CType::Ptr(Some(t)) => return write!(f, "ptr<{t}>"),
            CType::Fixed => "fixed",
            CType::Fixed8 { signed: true } => "i16.8",
            CType::Fixed8 { signed: false } => "u16.8",
            CType::Float => "float",
            CType::Fn => "fn",
            CType::Struct(n) => n,
            CType::Callback(n) => return write!(f, "fn<{n}>"),
            CType::Array(..) => {
                // `T[A][B]`: the outer length first.
                let mut t = self;
                let mut dims = String::new();
                while let CType::Array(e, n) = t {
                    dims.push_str(&format!("[{n}]"));
                    t = e;
                }
                return write!(f, "{t}{dims}");
            }
        };
        f.write_str(s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Param {
    pub loc: Loc,
    pub name: String,
    pub ty: CType,
}

impl fmt::Display for Param {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}:{}", self.loc, self.name, self.ty)
    }
}

/// T-states (uncontended): `N`, `A..B` or `~N`, optionally `per item`,
/// plus more per-item terms: `cost 120 + 40 per pixel + 11 per byte`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Cost {
    pub min: u32,
    pub max: u32,
    /// `~N`: an estimate (within 25 %).
    pub approx: bool,
    /// `per char` and the like.
    pub per: Option<String>,
    /// Further `+ N per item` terms.
    pub more: Vec<CostTerm>,
}

/// One `+ N per item` term of a [`Cost`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CostTerm {
    pub min: u32,
    pub max: u32,
    pub approx: bool,
    pub per: Option<String>,
}

impl CostTerm {
    fn parse(v: &str) -> Result<CostTerm, String> {
        Ok(if let Some(n) = v.strip_prefix('~') {
            let n = n.parse().map_err(|_| format!("cost: bad number '{v}'"))?;
            CostTerm { min: n, max: n, approx: true, per: None }
        } else if let Some((a, b)) = v.split_once("..") {
            let a = a.parse().map_err(|_| format!("cost: bad range '{v}'"))?;
            let b = b.parse().map_err(|_| format!("cost: bad range '{v}'"))?;
            if a > b {
                return Err(format!("cost: empty range '{v}'"));
            }
            CostTerm { min: a, max: b, approx: false, per: None }
        } else {
            let n = v.parse().map_err(|_| format!("cost: bad number '{v}'"))?;
            CostTerm { min: n, max: n, approx: false, per: None }
        })
    }

    /// (lowest, highest) T-states of this term for `n` items.
    fn bounds(&self, n: f64) -> (f64, f64) {
        let (lo, hi) = if self.approx { (self.min as f64 * 0.75, self.min as f64 * 1.25) } else { (self.min as f64, self.max as f64) };
        (lo * n, hi * n)
    }
}

impl fmt::Display for CostTerm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.approx {
            write!(f, "~{}", self.min)?;
        } else if self.min == self.max {
            write!(f, "{}", self.min)?;
        } else {
            write!(f, "{}..{}", self.min, self.max)?;
        }
        if let Some(p) = &self.per {
            write!(f, " per {p}")?;
        }
        Ok(())
    }
}

impl Cost {
    /// A fixed cost of `n` T-states.
    pub fn exact(n: u32) -> Cost {
        Cost { min: n, max: n, approx: false, per: None, more: Vec::new() }
    }

    /// The terms in order (the first one is `min`/`max`/`approx`/`per`).
    pub fn terms(&self) -> Vec<CostTerm> {
        let mut v = vec![CostTerm { min: self.min, max: self.max, approx: self.approx, per: self.per.clone() }];
        v.extend(self.more.iter().cloned());
        v
    }

    /// The item names the cost counts (`per X`).
    pub fn items(&self) -> Vec<String> {
        self.terms().into_iter().filter_map(|t| t.per).collect()
    }

    /// The T-states range for item counts given by `count` (items not
    /// counted are 1).
    pub fn bounds(&self, count: &dyn Fn(&str) -> u64) -> (f64, f64) {
        let mut lo = 0.0;
        let mut hi = 0.0;
        for t in self.terms() {
            let n = t.per.as_deref().map_or(1, count) as f64;
            let (a, b) = t.bounds(n);
            lo += a;
            hi += b;
        }
        (lo, hi)
    }

    /// Does a measured `t` agree with the cost? A single `per` term is
    /// compared per item (`t / items`), as written in the Kit's tables.
    pub fn holds(&self, t: u64, count: &dyn Fn(&str) -> u64) -> bool {
        let (lo, hi) = self.bounds(count);
        let t = t as f64;
        t >= lo - 0.5 && t <= hi + 0.5
    }
}

impl fmt::Display for Cost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.terms().iter().map(|t| t.to_string()).collect();
        f.write_str(&parts.join(" + "))
    }
}

/// Interrupt state a routine leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ints {
    Di,
    Ei,
}

/// One routine's contract.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Contract {
    pub name: String,
    pub inputs: Vec<Param>,
    pub outputs: Vec<Param>,
    pub clobbers: RegSet,
    pub cost: Option<Cost>,
    /// `stack N`: most bytes pushed below the return address.
    pub stack: Option<u16>,
    /// `stack N+` (or `stack ?`): plus what a hook it calls pushes.
    pub stack_more: bool,
    pub ints: Option<Ints>,
    pub pure_: bool,
    pub noreturn: bool,
    pub requires: Vec<String>,
    /// `sp guarded N` (a number or a config name): SP points into data
    /// while interrupts are on, deliberately. The routine keeps at least N
    /// bytes below SP inside memory it will still overwrite, so an
    /// interrupt's pushes there are harmless (PUSH fills).
    pub sp_guard: Option<String>,
    /// 1-based source line of the signature (0 when not from a file).
    pub line: usize,
    /// `inline [N]`: compiled callers may paste the body (up to N bytes,
    /// default [`INLINE_BYTES`]) instead of calling it.
    pub inline: Option<u16>,
    /// `internal`: a routine for the Kit's own use (the bindings declare
    /// it only under `KIT_INTERNAL`).
    pub internal: bool,
    /// `;@ doc TEXT` lines (joined): the description the bindings show.
    pub doc: Option<String>,
    /// `;@ setup N`, `;@ start N`, `;@ frame begin N`, `;@ frame end N`:
    /// the routine is a step of a generated `kit_setup` / `kit_start` /
    /// `kit_frame_begin` / `kit_frame_end`.
    pub steps: Vec<Step>,
    /// `pages none` (M10b): the routine never pages $C000-$FFFF and uses
    /// no memory there, so 128K banked code may call it (and automatic
    /// placement may bank its callers). Derived from the code when not
    /// written ([`pages::high_use`]).
    pub pages_none: bool,
}

/// Which generated routine a step belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StepKind {
    Setup,
    Start,
    FrameBegin,
    FrameEnd,
}

impl StepKind {
    /// The generated routine's name.
    pub fn routine(self) -> &'static str {
        match self {
            StepKind::Setup => "kit_setup",
            StepKind::Start => "kit_start",
            StepKind::FrameBegin => "kit_frame_begin",
            StepKind::FrameEnd => "kit_frame_end",
        }
    }
}

/// One step: the order (lower first) and register values loaded before
/// the call (`;@ start 20 A=1`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Step {
    pub kind: StepKind,
    pub order: i32,
    pub presets: Vec<(String, String)>,
}

/// Default byte limit of `;@ inline`.
pub const INLINE_BYTES: u16 = 16;

impl Contract {
    pub fn new(name: &str) -> Contract {
        Contract {
            name: name.into(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            clobbers: RegSet::EMPTY,
            cost: None,
            stack: None,
            stack_more: false,
            ints: None,
            pure_: false,
            noreturn: false,
            requires: Vec::new(),
            sp_guard: None,
            line: 0,
            inline: None,
            internal: false,
            doc: None,
            steps: Vec::new(),
            pages_none: false,
        }
    }

    /// Registers the routine may change: outputs and clobbers.
    pub fn changed(&self) -> RegSet {
        let mut s = self.clobbers;
        for o in &self.outputs {
            s = s | o.loc.regs();
        }
        s
    }

    /// Registers kept intact.
    pub fn preserved(&self) -> RegSet {
        RegSet::ALL - self.changed()
    }

    /// The one-line form.
    pub fn to_line(&self) -> String {
        let mut s = self.signature();
        if !self.clobbers.is_empty() {
            s.push_str(" clobbers ");
            s.push_str(&self.clobbers.to_string());
        }
        if let Some(c) = &self.cost {
            s.push_str(&format!(" cost {c}"));
        }
        if let Some(st) = self.stack_text() {
            s.push_str(&format!(" stack {st}"));
        }
        match self.ints {
            Some(Ints::Di) => s.push_str(" di"),
            Some(Ints::Ei) => s.push_str(" ei"),
            None => {}
        }
        if self.pure_ {
            s.push_str(" pure");
        }
        if let Some(n) = self.inline {
            s.push_str(&format!(" inline {n}"));
        }
        if self.noreturn {
            s.push_str(" noreturn");
        }
        if let Some(g) = &self.sp_guard {
            s.push_str(&format!(" sp guarded {g}"));
        }
        if self.pages_none {
            s.push_str(" pages none");
        }
        for r in &self.requires {
            s.push_str(&format!(" requires {r}"));
        }
        s
    }

    /// The `stack` clause's value: `4`, `4+`, `?`.
    fn stack_text(&self) -> Option<String> {
        match (self.stack, self.stack_more) {
            (Some(n), false) => Some(n.to_string()),
            (Some(n), true) => Some(format!("{n}+")),
            (None, true) => Some("?".into()),
            (None, false) => None,
        }
    }

    /// The result (first output) and the further outputs.
    pub fn extra_outputs(&self) -> &[Param] {
        self.outputs.get(1..).unwrap_or(&[])
    }

    /// `name(A=x:u8, ...) -> HL=r:u16`.
    pub fn signature(&self) -> String {
        let ins: Vec<String> = self.inputs.iter().map(|p| p.to_string()).collect();
        let mut s = format!("{}({})", self.name, ins.join(", "));
        if !self.outputs.is_empty() {
            let outs: Vec<String> = self.outputs.iter().map(|p| p.to_string()).collect();
            s.push_str(" -> ");
            s.push_str(&outs.join(", "));
        }
        s
    }

    /// The `;@` lines of this contract.
    pub fn to_lines(&self) -> Vec<String> {
        let mut v = vec![format!(";@ {}", self.signature())];
        if !self.clobbers.is_empty() {
            v.push(format!(";@   clobbers {}", self.clobbers));
        }
        if let Some(c) = &self.cost {
            v.push(format!(";@   cost {c}"));
        }
        if let Some(st) = self.stack_text() {
            v.push(format!(";@   stack {st}"));
        }
        match self.ints {
            Some(Ints::Di) => v.push(";@   di".into()),
            Some(Ints::Ei) => v.push(";@   ei".into()),
            None => {}
        }
        if self.pure_ {
            v.push(";@   pure".into());
        }
        if let Some(n) = self.inline {
            v.push(format!(";@   inline {n}"));
        }
        if self.noreturn {
            v.push(";@   noreturn".into());
        }
        if self.internal {
            v.push(";@   internal".into());
        }
        if self.pages_none {
            v.push(";@   pages none".into());
        }
        if let Some(d) = &self.doc {
            v.push(format!(";@   doc {d}"));
        }
        for st in &self.steps {
            let kind = match st.kind {
                StepKind::Setup => "setup",
                StepKind::Start => "start",
                StepKind::FrameBegin => "frame begin",
                StepKind::FrameEnd => "frame end",
            };
            let presets: String = st.presets.iter().map(|(r, v)| format!(" {r}={v}")).collect();
            v.push(format!(";@   {kind} {}{presets}", st.order));
        }
        if let Some(g) = &self.sp_guard {
            v.push(format!(";@   sp guarded {g}"));
        }
        for r in &self.requires {
            v.push(format!(";@   requires {r}"));
        }
        v
    }
}

impl fmt::Display for Contract {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_line())
    }
}

/// `;@ var name:type [volatile] [readonly] [at LABEL]`: a data label
/// exported as a variable (`readonly`: the Kit writes it, games only read
/// it; `at LABEL`: the data is at another label or EQU, e.g. a table
/// `;@ var spr:sprite[SPR_SLOTS] at SPR_TAB`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarDecl {
    pub name: String,
    pub ty: CType,
    pub volatile: bool,
    pub line: usize,
    pub readonly: bool,
    pub at: Option<String>,
    /// `readonly by ROUTINE`: the routine that sets it (for the message
    /// when a game writes it).
    pub by: Option<String>,
}

impl VarDecl {
    /// The label (or EQU) the data is at.
    pub fn label(&self) -> &str {
        self.at.as_deref().unwrap_or(&self.name)
    }
}

/// `;@ const NAME[:type] [VALUE] [flag]`: an EQU exported as a constant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstDecl {
    pub name: String,
    /// `;@ const NAME VALUE`: the value as written (the bindings check it
    /// against the EQU's).
    pub value: Option<String>,
    pub line: usize,
    /// `flag`: a bit (or mask) tested with AND, not a count or a code.
    pub flag: bool,
    /// `NAME:u8`: the constant's type (else from its value).
    pub ty: Option<CType>,
}

/// `;@ module NAME [uses A B ...]`: this file is a Kit module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleDecl {
    pub name: String,
    pub uses: Vec<String>,
    pub line: usize,
}

/// `;@ config NAME [default]`: an EQU the game may set (`[kit]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigDecl {
    pub name: String,
    /// The default value as written (an expression), if any.
    pub default: Option<String>,
    pub line: usize,
}

/// Where the layout step may put a reserved block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// Uncontended RAM, $8000-$BFFF.
    Fast,
    /// Used while drawing (between `db_begin` and `db_end`): below $C000
    /// or in the 128K mirror.
    Draw,
    /// Contended RAM ($5B00-$7FFF) is fine.
    Contended,
    /// Anywhere.
    Any,
}

impl Place {
    pub fn parse(s: &str) -> Option<Place> {
        Some(match s {
            "fast" => Place::Fast,
            "draw" => Place::Draw,
            "contended" => Place::Contended,
            "any" => Place::Any,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Place::Fast => "fast",
            Place::Draw => "draw",
            Place::Contended => "contended",
            Place::Any => "any",
        }
    }
}

/// `;@ reserve NAME SIZE [page | align N] [fast | draw | contended | any]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReserveDecl {
    pub name: String,
    /// Bytes, as written (an expression over configs).
    pub size: String,
    /// 1 = none, 256 = `page`.
    pub align: u16,
    pub place: Place,
    pub line: usize,
}

/// `;@ struct NAME [SIZE]` and its `;@ field` lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructDecl {
    pub name: String,
    /// The size as written (number or const), if given.
    pub size: Option<String>,
    pub fields: Vec<FieldDecl>,
    pub line: usize,
}

/// `;@   field name:type [@offset]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldDecl {
    pub name: String,
    pub ty: CType,
    /// `@offset` as written (number or const); `None`: after the previous
    /// field.
    pub offset: Option<String>,
    pub line: usize,
    /// `readonly [by ROUTINE]`: the Kit maintains it; games read it.
    pub readonly: bool,
    pub by: Option<String>,
    /// `volatile`: changed by the interrupt.
    pub volatile: bool,
}

/// `;@ patch SITE -> TARGET...`: the CALL or JP at label SITE is patched
/// at run time to one of the targets (self-modifying code). A SITE
/// starting with `.` is local to the global label above the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchDecl {
    pub site: String,
    pub targets: Vec<String>,
    pub line: usize,
}

/// A problem in a `;@` line (1-based line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ContractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.line, self.message)
    }
}

/// Everything declared in one source file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declarations {
    pub contracts: Vec<Contract>,
    pub vars: Vec<VarDecl>,
    pub consts: Vec<ConstDecl>,
    pub errors: Vec<ContractError>,
    pub module: Option<ModuleDecl>,
    pub configs: Vec<ConfigDecl>,
    pub reserves: Vec<ReserveDecl>,
    pub structs: Vec<StructDecl>,
    pub patches: Vec<PatchDecl>,
    /// `;@ callback NAME(...)`: the shape of routines a game gives the
    /// Kit (hooks, scheduled tasks), as a contract.
    pub callbacks: Vec<Contract>,
}

impl Declarations {
    pub fn contract(&self, name: &str) -> Option<&Contract> {
        self.contracts.iter().find(|c| c.name == name)
    }

    pub fn record(&self, name: &str) -> Option<&StructDecl> {
        self.structs.iter().find(|s| s.name == name)
    }

    /// Add another file's declarations (errors keep their own lines).
    pub fn extend(&mut self, o: Declarations) {
        self.contracts.extend(o.contracts);
        self.vars.extend(o.vars);
        self.consts.extend(o.consts);
        self.errors.extend(o.errors);
        self.configs.extend(o.configs);
        self.reserves.extend(o.reserves);
        self.structs.extend(o.structs);
        self.patches.extend(o.patches);
        self.callbacks.extend(o.callbacks);
    }
}

/// What the generated bindings (`#pragma zxc ...`) and the project build
/// know about names, for diagnostics that name the fix.
#[derive(Clone, Debug, Default)]
pub struct Hints {
    /// The Kit's internal routines (declared only under KIT_INTERNAL).
    pub internal: std::collections::HashSet<String>,
    /// Constants that are bits.
    pub flags: std::collections::HashSet<String>,
    /// Variables (`name`) and fields (`record.field`) only the Kit writes,
    /// and the routine that does.
    pub readonly: std::collections::HashMap<String, String>,
    /// Names in Kit modules the game does not select, and their module
    /// (for "add it to [kit] modules").
    pub absent: std::collections::HashMap<String, String>,
    /// Callback shapes by name (`task_fn(A=elapsed:u8)`), for checking
    /// the routine a `fn<task_fn>` parameter is given.
    pub callbacks: std::collections::HashMap<String, String>,
}

impl Hints {
    /// One `#pragma zxc` line's words: `internal a b`, `flags A B`,
    /// `readonly a=set_by r.f=set_by` (`?`: set by the Kit), `absent
    /// module a b`, `callback name(R=p:t, ...)`.
    pub fn add(&mut self, line: &str) {
        let mut w = line.split_whitespace();
        let kind = w.next().unwrap_or("");
        // (The C tokenizer splits `a=b` and `r.f`: join them back.)
        let rest: String = w.collect::<Vec<_>>().join(" ").replace(" = ", "=").replace(" . ", ".").replace(" .", ".").replace(". ", ".");
        if kind == "callback" {
            // (Spaces from the C tokenizer: `task_fn ( A=elapsed : u8 )`.)
            let shape: String = rest.split_whitespace().collect::<Vec<_>>().join(" ");
            let shape = shape.replace(" (", "(").replace("( ", "(").replace(" )", ")").replace(" :", ":").replace(": ", ":").replace(" ,", ",").replace(" <", "<").replace("< ", "<").replace(" >", ">");
            if let Some((name, _)) = shape.split_once('(') {
                self.callbacks.insert(name.trim().to_string(), shape.clone());
            }
            return;
        }
        if kind == "absent" {
            let mut it = rest.split_whitespace();
            if let Some(module) = it.next() {
                for n in it {
                    self.absent.insert(n.to_string(), module.to_string());
                }
            }
            return;
        }
        for item in rest.split_whitespace() {
            match kind {
                "internal" => {
                    self.internal.insert(item.to_string());
                }
                "flags" => {
                    self.flags.insert(item.to_string());
                }
                "readonly" => {
                    if let Some((n, by)) = item.split_once('=') {
                        self.readonly.insert(n.to_string(), by.to_string());
                    }
                }
                _ => {}
            }
        }
    }
}

/// The `requires` conditions of `c` that constant arguments break:
/// `value` gives a parameter's constant value (None: not a constant, or
/// not a parameter). A condition is a chain (`1 <= period <= 127`, `d <>
/// 0`); one with a name `value` does not know is not checked. Each
/// result reads `requires 1 <= period <= 127; period is 0`.
pub fn broken_requires(c: &Contract, value: &dyn Fn(&str) -> Option<i64>) -> Vec<String> {
    const OPS: [&str; 8] = ["<=", ">=", "<>", "!=", "==", "<", ">", "="];
    let mut out = Vec::new();
    for clause in &c.requires {
        for cond in clause.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            // Split the chain at its comparisons.
            let (mut parts, mut ops, mut at) = (Vec::new(), Vec::new(), 0);
            let b = cond.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if let Some(op) = OPS.iter().find(|o| cond[i..].starts_with(**o)) {
                    parts.push(cond[at..i].trim());
                    ops.push(*op);
                    i += op.len();
                    at = i;
                } else {
                    i += 1;
                }
            }
            parts.push(cond[at..].trim());
            if ops.is_empty() {
                continue;
            }
            let vals: Vec<Option<i64>> = parts.iter().map(|p| eval::eval(p, value).ok()).collect();
            if vals.iter().any(Option::is_none) {
                continue;
            }
            let ok = ops.iter().enumerate().all(|(k, op)| {
                let (x, y) = (vals[k].unwrap(), vals[k + 1].unwrap());
                match *op {
                    "<=" => x <= y,
                    ">=" => x >= y,
                    "<>" | "!=" => x != y,
                    "==" | "=" => x == y,
                    "<" => x < y,
                    _ => x > y,
                }
            });
            if !ok {
                let named: Vec<String> = c
                    .inputs
                    .iter()
                    .filter(|p| parts.contains(&p.name.as_str()) || cond.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_').any(|w| w == p.name))
                    .filter_map(|p| value(&p.name).map(|v| format!("{} is {v}", p.name)))
                    .collect();
                out.push(format!("requires {cond}; {}", named.join(", ")));
            }
        }
    }
    out
}

/// The text after `;@` on a line, if it has one (outside quotes).
pub fn contract_comment(line: &str) -> Option<&str> {
    let mut quote = None;
    for (i, c) in line.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => {
                // `AF'` is a register, not a quote.
                if c == '\'' && line[..i].to_ascii_uppercase().ends_with("AF") {
                    continue;
                }
                quote = Some(c)
            }
            (Some(q), c) if c == q => quote = None,
            (None, ';') => return line[i + 1..].strip_prefix('@'),
            _ => {}
        }
    }
    None
}

/// Parse every `;@` line of an asm source.
pub fn parse_source(text: &str) -> Declarations {
    parse_lines(text.lines().enumerate().map(|(i, l)| (i + 1, l)))
}

/// The global label a line defines (`name:` or `name` in column 1, not
/// an EQU).
fn line_label(line: &str) -> Option<&str> {
    let first = line.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let n = line.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(line.len());
    let rest = line[n..].trim_start();
    let word = rest.trim_start_matches(':').split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    (word != "equ" && word != "=" && !rest.starts_with('=')).then(|| &line[..n])
}

/// What an open block of `;@` lines is.
enum Open {
    None,
    Contract(Contract),
    Callback(Contract),
    Struct(StructDecl),
}

/// Is `t` the declaration keyword `kw` (followed by a space or nothing,
/// not by `(`: a routine may be called `module`)?
fn keyword<'a>(t: &'a str, kw: &str) -> Option<&'a str> {
    let rest = t.strip_prefix(kw)?;
    if rest.is_empty() {
        return Some("");
    }
    rest.starts_with(char::is_whitespace).then(|| rest.trim())
}

/// Parse `;@` lines given as (1-based line, full source line).
pub fn parse_lines<'a>(lines: impl Iterator<Item = (usize, &'a str)>) -> Declarations {
    let mut d = Declarations::default();
    let mut open = Open::None;
    let mut label = String::new();
    let close = |d: &mut Declarations, open: &mut Open| match std::mem::replace(open, Open::None) {
        Open::Contract(c) => d.contracts.push(c),
        Open::Callback(c) => d.callbacks.push(c),
        Open::Struct(s) => d.structs.push(s),
        Open::None => {}
    };
    for (n, line) in lines {
        if let Some(l) = line_label(line) {
            label = l.to_string();
        }
        let Some(body) = contract_comment(line) else { continue };
        let t = body.trim();
        if t.is_empty() {
            continue;
        }
        let word = t.split_whitespace().next().unwrap_or("");
        let err = |m: String| ContractError { line: n, message: m };
        if let Some(rest) = keyword(t, "field") {
            match &mut open {
                Open::Struct(s) => match parse_field(rest) {
                    Ok(mut f) => {
                        f.line = n;
                        s.fields.push(f)
                    }
                    Err(e) => d.errors.push(err(e)),
                },
                _ => d.errors.push(err("'field' without a ;@ struct above it".into())),
            }
            continue;
        }
        if let Some(rest) = keyword(t, "var") {
            close(&mut d, &mut open);
            match parse_var(rest) {
                Ok(mut v) => {
                    v.line = n;
                    d.vars.push(v)
                }
                Err(e) => d.errors.push(err(e)),
            }
            continue;
        }
        if let Some(name) = keyword(t, "const") {
            close(&mut d, &mut open);
            let (mut name, mut value) = match name.split_once(char::is_whitespace) {
                Some((n, v)) => (n, Some(v.trim().to_string())),
                None => (name, None),
            };
            // A trailing `flag`.
            let mut flag = false;
            if let Some(v) = &value {
                if v == "flag" {
                    (flag, value) = (true, None);
                } else if let Some(x) = v.strip_suffix(" flag") {
                    (flag, value) = (true, Some(x.trim().to_string()));
                }
            }
            let mut ty = None;
            if let Some((a, b)) = name.split_once(':') {
                name = a;
                match CType::parse(b) {
                    Some(t @ (CType::U8 | CType::I8 | CType::U16 | CType::I16 | CType::U32 | CType::I32 | CType::Bool | CType::Char)) => ty = Some(t),
                    _ => {
                        d.errors.push(err(format!("const {a}: the type must be an integer type (u8, i8, u16, i16, u32, i32), found '{b}'")));
                        continue;
                    }
                }
            }
            if !is_ident(name) {
                d.errors.push(err(format!("const: expected a name and an optional value, found '{name}'")));
            } else {
                d.consts.push(ConstDecl { name: name.into(), value, line: n, flag, ty });
            }
            continue;
        }
        if let Some(rest) = keyword(t, "module") {
            close(&mut d, &mut open);
            let mut w = rest.split_whitespace();
            let name = w.next().unwrap_or("");
            let uses: Vec<&str> = w.collect();
            if !is_ident(name) {
                d.errors.push(err(format!("module: expected a name, found '{name}'")));
            } else if !uses.is_empty() && (uses[0] != "uses" || uses.len() < 2 || !uses[1..].iter().all(|u| is_ident(u))) {
                d.errors.push(err(format!("module {name}: expected 'uses NAME...' after the name, found '{}'", uses.join(" "))));
            } else if let Some(m) = &d.module {
                d.errors.push(err(format!("a second ;@ module line (the file is module {} from line {})", m.name, m.line)));
            } else {
                let uses = uses.iter().skip(1).map(|u| u.to_string()).collect();
                d.module = Some(ModuleDecl { name: name.into(), uses, line: n });
            }
            continue;
        }
        if let Some(rest) = keyword(t, "config") {
            close(&mut d, &mut open);
            let (name, default) = match rest.split_once(char::is_whitespace) {
                Some((a, b)) => (a, Some(b.trim().to_string())),
                None => (rest, None),
            };
            if is_ident(name) {
                d.configs.push(ConfigDecl { name: name.into(), default, line: n });
            } else {
                d.errors.push(err(format!("config: expected NAME [default], found '{rest}'")));
            }
            continue;
        }
        if let Some(rest) = keyword(t, "reserve") {
            close(&mut d, &mut open);
            match parse_reserve(rest) {
                Ok(mut r) => {
                    r.line = n;
                    d.reserves.push(r);
                }
                Err(e) => d.errors.push(err(e)),
            }
            continue;
        }
        if let Some(rest) = keyword(t, "struct") {
            close(&mut d, &mut open);
            let mut w = rest.split_whitespace();
            let name = w.next().unwrap_or("");
            let size = w.next().map(str::to_string);
            if !is_ident(name) || w.next().is_some() || CType::parse(name).is_some() {
                d.errors.push(err(format!("struct: expected NAME [size], found '{rest}'")));
            } else {
                open = Open::Struct(StructDecl { name: name.into(), size, fields: Vec::new(), line: n });
            }
            continue;
        }
        if let Some(rest) = keyword(t, "patch") {
            close(&mut d, &mut open);
            match rest.split_once("->") {
                Some((site, targets)) if !site.trim().is_empty() && !targets.trim().is_empty() => {
                    let mut site = site.trim().to_string();
                    if site.starts_with('.') {
                        site = format!("{label}{site}");
                    }
                    let targets: Vec<String> = targets.split_whitespace().map(str::to_string).collect();
                    if targets.iter().all(|t| is_ident(t)) {
                        d.patches.push(PatchDecl { site, targets, line: n });
                    } else {
                        d.errors.push(err(format!("patch: bad target in '{rest}'")));
                    }
                }
                _ => d.errors.push(err(format!("patch: expected SITE -> TARGET..., found '{rest}'"))),
            }
            continue;
        }
        if let Some(rest) = keyword(t, "callback") {
            close(&mut d, &mut open);
            match parse_one(rest) {
                Ok(mut c) => {
                    c.line = n;
                    open = Open::Callback(c);
                }
                Err(e) => d.errors.push(err(format!("callback: {e}"))),
            }
            continue;
        }
        if ATTRS.contains(&word) {
            match &mut open {
                Open::Contract(c) | Open::Callback(c) => {
                    if let Err(e) = parse_attrs(c, t) {
                        d.errors.push(err(e));
                    }
                }
                _ => d.errors.push(err(format!("'{word}' without a routine signature above it"))),
            }
            continue;
        }
        close(&mut d, &mut open);
        match parse_one(t) {
            Ok(mut c) => {
                c.line = n;
                open = Open::Contract(c);
            }
            Err(e) => d.errors.push(err(e)),
        }
    }
    close(&mut d, &mut open);
    let mut seen = std::collections::HashSet::new();
    for c in &d.contracts {
        if !seen.insert(c.name.clone()) {
            d.errors.push(ContractError { line: c.line, message: format!("{} has two contracts", c.name) });
        }
    }
    let mut seen = std::collections::HashSet::new();
    for s in &d.structs {
        if !seen.insert(s.name.clone()) {
            d.errors.push(ContractError { line: s.line, message: format!("struct {} is declared twice", s.name) });
        }
        let mut names = std::collections::HashSet::new();
        for f in &s.fields {
            if !names.insert(f.name.clone()) {
                d.errors.push(ContractError { line: f.line, message: format!("{}: two fields named {}", s.name, f.name) });
            }
        }
    }
    d
}

/// Words split at white space outside `<...>` (`ptr<const T>` is one).
fn type_words(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0i32, None);
    for (i, c) in s.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ => {}
        }
        if c.is_whitespace() && depth <= 0 {
            if let Some(b) = start.take() {
                out.push(&s[b..i]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(b) = start {
        out.push(&s[b..]);
    }
    out
}

fn parse_field(s: &str) -> Result<FieldDecl, String> {
    let mut words = type_words(s).into_iter().peekable();
    let decl = words.next().ok_or("field: expected name:type")?;
    let (name, ty) = decl.split_once(':').ok_or("field: expected name:type")?;
    if !is_ident(name) || name.contains('.') {
        return Err(format!("field: bad name '{name}'"));
    }
    let ty = CType::parse_data(ty).ok_or_else(|| format!("field {name}: unknown type '{ty}'"))?;
    let offset = match words.peek() {
        Some(o) if o.starts_with('@') => {
            let o = &words.next().unwrap()[1..];
            if o.is_empty() {
                return Err(format!("field {name}: empty @offset"));
            }
            Some(o.to_string())
        }
        _ => None,
    };
    let mut f = FieldDecl { name: name.into(), ty, offset, line: 0, readonly: false, by: None, volatile: false };
    while let Some(w) = words.next() {
        match w {
            "readonly" => {
                f.readonly = true;
                if words.peek() == Some(&"by") {
                    words.next();
                    match words.next() {
                        Some(r) if is_ident(r) => f.by = Some(r.to_string()),
                        _ => return Err(format!("field {name}: 'readonly by' needs a routine's name")),
                    }
                }
            }
            "volatile" => f.volatile = true,
            _ => return Err(format!("field {name}: unexpected '{w}' (expected @offset, readonly [by ROUTINE] or volatile)")),
        }
    }
    Ok(f)
}

fn parse_reserve(s: &str) -> Result<ReserveDecl, String> {
    let words: Vec<&str> = s.split_whitespace().collect();
    let (Some(name), Some(size)) = (words.first(), words.get(1)) else {
        return Err(format!("reserve: expected NAME SIZE [page | align N] [fast | draw | contended | any], found '{s}'"));
    };
    if !is_ident(name) {
        return Err(format!("reserve: bad name '{name}'"));
    }
    let mut r = ReserveDecl { name: name.to_string(), size: size.to_string(), align: 1, place: Place::Any, line: 0 };
    let mut i = 2;
    while i < words.len() {
        match words[i] {
            "page" => r.align = 256,
            "align" => {
                let v = words.get(i + 1).ok_or("reserve: align N")?;
                r.align = eval::number(v).filter(|&n| n > 0 && n <= 0x8000 && (n as u32).is_power_of_two()).ok_or_else(|| format!("reserve {name}: align {v} is not a power of two"))? as u16;
                i += 1;
            }
            w => r.place = Place::parse(w).ok_or_else(|| format!("reserve {name}: unknown word '{w}' (page, align N, fast, draw, contended, any)"))?,
        }
        i += 1;
    }
    Ok(r)
}

const ATTRS: [&str; 17] = [
    "clobbers", "cost", "stack", "di", "ei", "pure", "noreturn", "requires", "preserves", "sp", "inline", "internal", "doc", "setup", "start", "frame",
    "pages",
];

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|x| x.is_ascii_alphabetic() || x == '_') && c.all(|x| x.is_ascii_alphanumeric() || x == '_' || x == '.')
}

fn parse_var(s: &str) -> Result<VarDecl, String> {
    let mut words = type_words(s).into_iter().peekable();
    let decl = words.next().ok_or("var: expected name:type")?;
    let (name, ty) = decl.split_once(':').ok_or("var: expected name:type")?;
    if !is_ident(name) {
        return Err(format!("var: bad name '{name}'"));
    }
    let ty = CType::parse_data(ty).ok_or_else(|| format!("var: unknown type '{ty}'"))?;
    let mut v = VarDecl { name: name.into(), ty, volatile: false, line: 0, readonly: false, at: None, by: None };
    while let Some(w) = words.next() {
        match w {
            "volatile" => v.volatile = true,
            "readonly" => {
                v.readonly = true;
                if words.peek() == Some(&"by") {
                    words.next();
                    match words.next() {
                        Some(r) if is_ident(r) => v.by = Some(r.to_string()),
                        _ => return Err("var: 'readonly by' needs a routine's name".into()),
                    }
                }
            }
            "at" => match words.next() {
                Some(l) if is_ident(l) => v.at = Some(l.to_string()),
                _ => return Err("var: 'at' needs a label or EQU name".into()),
            },
            _ => return Err(format!("var: unknown word '{w}' (expected volatile, readonly [by ROUTINE] or at LABEL)")),
        }
    }
    Ok(v)
}

/// Parse a signature with optional attributes on the same line:
/// `name(A=x:u8) -> HL=r:u16 clobbers AF cost 120`.
pub fn parse_one(text: &str) -> Result<Contract, String> {
    let t = text.trim();
    let open = t.find('(').ok_or("expected name(...)")?;
    let name = t[..open].trim();
    if !is_ident(name) {
        return Err(format!("bad routine name '{name}'"));
    }
    let close = t[open..].find(')').ok_or("missing ')'")? + open;
    let mut c = Contract::new(name);
    let inner = t[open + 1..close].trim();
    if !inner.is_empty() {
        for p in inner.split(',') {
            c.inputs.push(parse_param(p.trim(), false)?);
        }
    }
    let mut rest = t[close + 1..].trim();
    if let Some(r) = rest.strip_prefix("->") {
        // Outputs run until the first attribute keyword.
        let r = r.trim();
        let end = find_attr(r).unwrap_or(r.len());
        for p in r[..end].split(',') {
            let p = p.trim();
            if !p.is_empty() {
                c.outputs.push(parse_param(p, true)?);
            }
        }
        rest = r[end..].trim();
    }
    if !rest.is_empty() {
        parse_attrs(&mut c, rest)?;
    }
    validate(&c)?;
    Ok(c)
}

/// Start of the first attribute keyword (as a whole word) in `s`.
fn find_attr(s: &str) -> Option<usize> {
    let mut pos = 0;
    for w in s.split_inclusive(char::is_whitespace) {
        let word = w.trim();
        if ATTRS.contains(&word) {
            return Some(pos);
        }
        pos += w.len();
    }
    None
}

fn parse_param(s: &str, output: bool) -> Result<Param, String> {
    let (loc, rest) = s.split_once('=').ok_or_else(|| format!("'{s}': expected LOC=name:type"))?;
    let (name, ty) = rest.split_once(':').ok_or_else(|| format!("'{s}': expected LOC=name:type"))?;
    let loc_s = loc.trim();
    let ty = CType::parse(ty.trim()).ok_or_else(|| format!("unknown type '{}'", ty.trim()))?;
    // An output `C` is the carry flag for a bool, register C otherwise.
    let loc = if output && !(loc_s.eq_ignore_ascii_case("C") && ty != CType::Bool) {
        Loc::parse_output(loc_s)
    } else {
        Loc::parse(loc_s)
    }
    .ok_or_else(|| format!("'{loc_s}' is not a register, pair, DEHL, BCDE, AEDCB, stack or flag"))?;
    if !output && matches!(loc, Loc::Flag(_)) {
        return Err(format!("'{loc_s}': flags are for bool outputs only"));
    }
    let name = name.trim();
    if !is_ident(name) {
        return Err(format!("bad parameter name '{name}'"));
    }
    let ok = match &loc {
        Loc::Reg8(_) => ty.bytes() == 1,
        Loc::Reg16(_) => ty.bytes() == 2,
        Loc::Dehl | Loc::Bcde => ty.bytes() == 4,
        Loc::Aedcb => ty == CType::Float,
        Loc::Stack => true,
        Loc::Flag(_) => ty == CType::Bool,
    };
    if !ok {
        return Err(format!("{name}: a {ty} does not fit in {loc}"));
    }
    Ok(Param { loc, name: name.into(), ty })
}

fn parse_attrs(c: &mut Contract, s: &str) -> Result<(), String> {
    let words: Vec<&str> = s.split_whitespace().collect();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        i += 1;
        match w {
            "clobbers" | "preserves" => {
                let mut set = RegSet::EMPTY;
                while i < words.len() && !ATTRS.contains(&words[i]) {
                    set = set | RegSet::parse_item(words[i]).ok_or_else(|| format!("'{}' is not a register", words[i]))?;
                    i += 1;
                }
                if w == "clobbers" {
                    c.clobbers = c.clobbers | set;
                } else {
                    // Everything else (outputs aside) is clobbered.
                    c.clobbers = c.clobbers | (RegSet::ALL - set);
                }
            }
            "cost" => {
                let mut terms = Vec::new();
                loop {
                    let v = words.get(i).ok_or("cost: expected T-states")?;
                    i += 1;
                    let mut t = CostTerm::parse(v)?;
                    if words.get(i) == Some(&"per") {
                        t.per = Some(words.get(i + 1).ok_or("cost: 'per' what?")?.to_string());
                        i += 2;
                    }
                    terms.push(t);
                    if words.get(i) == Some(&"+") {
                        i += 1;
                        continue;
                    }
                    break;
                }
                let first = terms.remove(0);
                c.cost = Some(Cost { min: first.min, max: first.max, approx: first.approx, per: first.per, more: terms });
            }
            "stack" => {
                let v = *words.get(i).ok_or("stack: expected bytes")?;
                i += 1;
                if v == "?" {
                    (c.stack, c.stack_more) = (None, true);
                } else {
                    let (n, more) = match v.strip_suffix('+') {
                        Some(n) => (n, true),
                        None => (v, false),
                    };
                    c.stack = Some(n.parse().map_err(|_| format!("stack: bad number '{v}'"))?);
                    c.stack_more = more;
                }
            }
            "di" => c.ints = Some(Ints::Di),
            "ei" => c.ints = Some(Ints::Ei),
            "pure" => c.pure_ = true,
            "noreturn" => c.noreturn = true,
            "internal" => c.internal = true,
            "pages" => {
                if words.get(i) != Some(&"none") {
                    return Err("pages: only 'pages none' (the routine never pages $C000-$FFFF nor uses memory there)".into());
                }
                c.pages_none = true;
                i += 1;
            }
            "inline" => {
                // An optional byte limit.
                match words.get(i).and_then(|w| w.parse::<u16>().ok()) {
                    Some(n) => {
                        c.inline = Some(n);
                        i += 1;
                    }
                    None => c.inline = Some(INLINE_BYTES),
                }
            }
            "sp" => {
                if words.get(i) != Some(&"guarded") {
                    return Err("sp: expected 'sp guarded N' (N bytes, or a config name)".into());
                }
                let g = *words.get(i + 1).ok_or("sp guarded: expected the bytes kept below SP (a number or a config name)")?;
                if eval::number(g).is_none() && !is_ident(g) {
                    return Err(format!("sp guarded: '{g}' is neither a number nor a name"));
                }
                c.sp_guard = Some(g.to_string());
                i += 2;
            }
            "requires" => {
                c.requires.push(words[i..].join(" "));
                i = words.len();
            }
            "doc" => {
                let text = words[i..].join(" ");
                c.doc = Some(match c.doc.take() {
                    Some(d) => format!("{d} {text}"),
                    None => text,
                });
                i = words.len();
            }
            "setup" | "start" | "frame" => {
                let kind = match w {
                    "setup" => StepKind::Setup,
                    "start" => StepKind::Start,
                    _ => {
                        let k = match words.get(i) {
                            Some(&"begin") => StepKind::FrameBegin,
                            Some(&"end") => StepKind::FrameEnd,
                            _ => return Err("frame: expected 'frame begin N' or 'frame end N'".into()),
                        };
                        i += 1;
                        k
                    }
                };
                let order = words.get(i).and_then(|n| n.parse::<i32>().ok()).ok_or_else(|| format!("{w}: expected the step's order (a number)"))?;
                i += 1;
                let mut presets = Vec::new();
                while let Some((r, v)) = words.get(i).and_then(|x| x.split_once('=')) {
                    if Loc::parse(r).is_none() || eval::number(v).is_none() {
                        return Err(format!("{w}: '{}' is not REG=NUMBER", words[i]));
                    }
                    presets.push((r.to_string(), v.to_string()));
                    i += 1;
                }
                c.steps.push(Step { kind, order, presets });
            }
            other => return Err(format!("unknown contract word '{other}'")),
        }
    }
    Ok(())
}

fn validate(c: &Contract) -> Result<(), String> {
    let mut used = RegSet::EMPTY;
    for p in &c.inputs {
        let r = p.loc.regs();
        if !(used & r).is_empty() {
            return Err(format!("{}: input registers overlap", p.name));
        }
        used = used | r;
    }
    let mut out = RegSet::EMPTY;
    for p in &c.outputs {
        if let Loc::Flag(_) = p.loc {
            continue;
        }
        let r = p.loc.regs();
        if !(out & r).is_empty() {
            return Err(format!("{}: output registers overlap", p.name));
        }
        out = out | r;
    }
    Ok(())
}

/// Width of a value for the default ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    W8,
    W16,
    W32,
}

/// Locations of the arguments under the default ABI (DESIGN.md section 4):
/// slot 1 A/HL, slot 2 E/DE, slot 3 C/BC; 32-bit values DEHL (slots 1+2)
/// or BCDE (slots 2+3); anything else on the stack (pushed right to left,
/// caller pops).
pub fn default_arg_locs(args: &[Width]) -> Vec<Loc> {
    let mut slot = 0;
    let mut out = Vec::new();
    for &w in args {
        let loc = match (w, slot) {
            (Width::W8, 0..=2) => Loc::Reg8(["A", "E", "C"][slot].into()),
            (Width::W16, 0..=2) => Loc::Reg16(["HL", "DE", "BC"][slot].into()),
            (Width::W32, 0) => Loc::Dehl,
            (Width::W32, 1) => Loc::Bcde,
            _ => {
                slot = 3;
                out.push(Loc::Stack);
                continue;
            }
        };
        slot += if w == Width::W32 { 2 } else { 1 };
        out.push(loc);
    }
    out
}

/// Location of a result under the default ABI.
pub fn default_ret_loc(w: Width) -> Loc {
    match w {
        Width::W8 => Loc::Reg8("A".into()),
        Width::W16 => Loc::Reg16("HL".into()),
        Width::W32 => Loc::Dehl,
    }
}

/// The contract of a routine called through the default ABI: every main
/// and shadow register may change; IX, IY, SP are kept.
pub fn default_abi(name: &str, args: &[(String, CType)], ret: Option<CType>) -> Contract {
    let width = |t: &CType| match t.bytes() {
        1 => Width::W8,
        2 => Width::W16,
        _ => Width::W32,
    };
    let ws: Vec<Width> = args.iter().map(|(_, t)| width(t)).collect();
    let locs = default_arg_locs(&ws);
    let mut c = Contract::new(name);
    for ((n, t), l) in args.iter().zip(locs) {
        c.inputs.push(Param { loc: l, name: n.clone(), ty: t.clone() });
    }
    if let Some(t) = ret {
        c.outputs.push(Param { loc: default_ret_loc(width(&t)), name: "result".into(), ty: t });
    }
    c.clobbers = RegSet::parse("AF BC DE HL alt").unwrap() - c.changed_outputs();
    c
}

impl Contract {
    fn changed_outputs(&self) -> RegSet {
        let mut s = RegSet::EMPTY;
        for o in &self.outputs {
            s = s | o.loc.regs();
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_design_examples() {
        let src = r#"
; ---------------------------------------------------------------------
; print_glyph: draw glyph A at cell B = column, C = row with attribute
;@ print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=attr:u8)
;@   clobbers AF AF' D HL
;@   cost 386
; ---------------------------------------------------------------------
print_glyph:
        ret
;@ spr_set(A=slot:u8, B=x:u8, C=y:u8, HL=frame:ptr, D=and_mask:u8, E=or_mask:u8) -> IX=slot_ptr:ptr
;@   clobbers AF
;@ any_key() -> NZ=pressed:bool
;@   clobbers AF BC DE HL
;@ bcd_cmp(HL=a:ptr, DE=b:ptr, B=bytes:u8) -> C=less:bool, Z=equal:bool
;@   clobbers AF B DE HL
;@ rand() -> A=value:u8, HL=seed:u16
;@   clobbers F
;@   cost 102
;@   requires kit_init called
;@ var frames:u16 volatile
;@ const SPR_SLOTS
"#;
        let d = parse_source(src);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        assert_eq!(d.contracts.len(), 5);
        let pg = d.contract("print_glyph").unwrap();
        assert_eq!(pg.line, 4);
        assert_eq!(pg.inputs[3], Param { loc: Loc::Reg8("E".into()), name: "attr".into(), ty: CType::U8 });
        assert_eq!(pg.clobbers.to_string(), "AF D HL AF'");
        assert_eq!(pg.cost.as_ref().unwrap().min, 386);
        assert!(pg.preserved().contains_item("BC"));
        assert!(pg.preserved().contains_item("E"));
        assert!(!pg.preserved().contains_item("F"));
        let any = d.contract("any_key").unwrap();
        assert_eq!(any.outputs[0].loc, Loc::Flag(Cond::NZ));
        // Output C: the carry for a bool, register C for anything else.
        let c = parse_one("f() -> C=row:u8, B=col:u8").unwrap();
        assert_eq!(c.outputs[0].loc, Loc::Reg8("C".into()));
        assert_eq!(parse_one(&c.to_line()).unwrap(), c);
        assert_eq!(parse_one("g() -> C=found:bool").unwrap().outputs[0].loc, Loc::Flag(Cond::C));
        let bc = d.contract("bcd_cmp").unwrap();
        assert_eq!(bc.outputs[0].loc, Loc::Flag(Cond::C));
        let r = d.contract("rand").unwrap();
        assert_eq!(r.requires, vec!["kit_init called".to_string()]);
        assert_eq!(d.vars[0], VarDecl { name: "frames".into(), ty: CType::U16, volatile: true, line: 20, readonly: false, at: None, by: None });
        assert_eq!(d.consts[0].name, "SPR_SLOTS");
        // One-line round trip.
        let line = pg.to_line();
        assert_eq!(line, "print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=attr:u8) clobbers AF D HL AF' cost 386");
        let mut back = parse_one(&line).unwrap();
        back.line = pg.line;
        assert_eq!(&back, pg);
    }

    #[test]
    fn errors() {
        let d = parse_source(";@ f(A=x:u16)\n;@ g(Q=x:u8)\n;@   cost x\n;@ clobbers AF\n;@ h(HL=a:u16, L=b:u8)\n");
        let lines: Vec<usize> = d.errors.iter().map(|e| e.line).collect();
        assert_eq!(lines, vec![1, 2, 3, 4, 5], "{:?}", d.errors);
        assert!(parse_one("f() -> HL=x:u8").is_err());
        assert!(parse_one("f(Z=x:bool)").is_err());
        assert!(parse_one("f(A=x:u8) clobbers QQ").is_err());
        assert_eq!(parse_one("f() -> HL=p:ptr<sprite>").unwrap().outputs[0].ty, CType::Ptr(Some("sprite".into())));
    }

    #[test]
    fn default_abi_slots() {
        use Width::*;
        let l = |v: &[Width]| default_arg_locs(v).iter().map(|l| l.to_string()).collect::<Vec<_>>().join(" ");
        assert_eq!(l(&[W8, W8, W8]), "A E C");
        assert_eq!(l(&[W16, W16, W16, W16]), "HL DE BC stack");
        assert_eq!(l(&[W8, W16]), "A DE");
        assert_eq!(l(&[W32, W8]), "DEHL C");
        assert_eq!(l(&[W8, W32]), "A BCDE");
        assert_eq!(l(&[W16, W16, W32]), "HL DE stack");
        let c = default_abi("f", &[("a".into(), CType::U8), ("b".into(), CType::I16)], Some(CType::U16));
        assert_eq!(c.to_line(), "f(A=a:u8, DE=b:i16) -> HL=result:u16 clobbers AF BC DE AF' BC' DE' HL'");
        assert!(c.preserved().contains_item("IX"));
    }

    #[test]
    fn sp_guarded() {
        let d = parse_source(";@ gx_fill(A=fill:u8)\n;@   clobbers AF BC DE HL\n;@   sp guarded GX_GUARD\n;@ f2()\n;@   sp guarded 64\n");
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        assert_eq!(d.contracts[0].sp_guard.as_deref(), Some("GX_GUARD"));
        assert_eq!(d.contracts[1].sp_guard.as_deref(), Some("64"));
        assert!(d.contracts[0].to_line().ends_with("sp guarded GX_GUARD"));
        assert!(d.contracts[1].to_lines().contains(&";@   sp guarded 64".to_string()));
        for bad in [";@ f()\n;@   sp 64\n", ";@ f()\n;@   sp guarded\n", ";@ f()\n;@   sp guarded 6-4\n"] {
            assert!(!parse_source(bad).errors.is_empty(), "{bad}");
        }
    }

    #[test]
    fn requires_with_constant_arguments() {
        let c = parse_source(";@ t(HL=routine:ptr, A=period:u8, B=phase:u8)\n;@   requires 1 <= period <= 127, phase <> period\n").contracts.remove(0);
        let at = |p: i64, ph: Option<i64>| move |n: &str| match n {
            "period" => Some(p),
            "phase" => ph,
            _ => None,
        };
        assert_eq!(broken_requires(&c, &at(0, None)), ["requires 1 <= period <= 127; period is 0"]);
        assert!(broken_requires(&c, &at(5, None)).is_empty());
        assert_eq!(broken_requires(&c, &at(128, Some(128))), ["requires 1 <= period <= 127; period is 128", "requires phase <> period; period is 128, phase is 128"]);
        // A name with no constant value: not checked.
        assert!(broken_requires(&c, &|_: &str| None).is_empty());
    }

    #[test]
    fn hints_from_pragmas() {
        let mut h = Hints::default();
        h.add("absent sprites kit_spr_set KIT_SPR_SLOTS");
        h.add("callback task_fn ( A = elapsed : u8 )");
        h.add("readonly kit_in_now = kit_read_input kit_sprite . and_mask = kit_spr_paint");
        assert_eq!(h.absent.get("KIT_SPR_SLOTS").map(String::as_str), Some("sprites"));
        assert_eq!(h.callbacks.get("task_fn").map(String::as_str), Some("task_fn(A=elapsed:u8)"));
        assert_eq!(h.readonly.get("kit_sprite.and_mask").map(String::as_str), Some("kit_spr_paint"));
    }

    #[test]
    fn typed_field_and_var_words() {
        let d = parse_source(";@ struct st 4\n;@   field p:ptr<const st> @0\n;@   field n:u8 @2 readonly by f\n;@ var v:ptr<const st> readonly\n");
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        assert_eq!(d.structs[0].fields[0].ty.to_string(), "ptr<const st>");
        assert!(d.vars[0].readonly);
    }
}
