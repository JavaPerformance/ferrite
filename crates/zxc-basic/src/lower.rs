//! The type checker and lowering to zxc-ir.
//!
//! Types (oracle-settled rules, see `crates/zxc/tests/basic_oracle.rs`):
//!
//! * Integer literals and constant expressions fold exactly (Python-like
//!   semantics: `/` gives a fraction, `MOD` floors, `AND`/`OR` give an
//!   operand); a constant meeting a typed operand takes the smallest type
//!   that holds its value (0..255 UByte, -128..-1 Byte, then UInteger,
//!   Integer, ULong, Long).
//! * A binary operator works in the common type: the larger size, signed
//!   if either side is. Comparisons and logical `AND OR XOR NOT` give
//!   UByte 0/1 at run time. Unary minus of an unsigned type gives the
//!   signed type of the same size.
//! * Undeclared variables take the type of the first value assigned (in
//!   source order); in a SUB they are local.
//! * Integer division truncates; division by zero gives -1 (x >= 0) or 1
//!   (signed x < 0), all ones (unsigned); signed MOD is |a| MOD |b|.
//!   8-bit signed division is |a| / |b| with the divisor's sign; by zero
//!   -1, but 1 for -128.
//!
//! Strings are heap handles (`ptr`, 0 = ""). Every string a statement
//! makes is freed at its end unless it was stored (ownership moves to the
//! variable); arguments are owned by the callee, which frees its string
//! locals on return.

use std::collections::{HashMap, HashSet};

use zxc_ir::{
    BinOp as IBin, BlockId, Builder, CallConv, Callee, CmpOp, DbgType, DbgVar, Extern, Function, Global, Init as IInit,
    Inst, Intr, Lang, Loc, Module, Op, SlotId, Ty, TypeId, Value,
};

use crate::ast::*;
use crate::{Diagnostic, Options, Severity};

/// One source file's program (and the files it read).
pub struct Unit {
    pub prog: Program,
    pub files: Vec<String>,
}

/// Library includes Ferrite provides (`#include <name>`; `library.rs`).
pub use crate::library::LIBRARY;

/// zxc's DRAW with an angle (default graphics): a SUB linked when used.
pub const ARC_BAS: &str = include_str!("../lib/arc.bas");

// ---------------------------------------------------------------- types

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum T {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    Str,
    /// 16.16 in a Long (the low word is the fraction).
    Fixed,
    /// The ROM's 5-byte number, a memory object: its IR value is its
    /// address.
    Float,
}

impl T {
    pub fn ir(self) -> Ty {
        match self {
            T::U8 | T::I8 => Ty::I8,
            T::U16 | T::I16 => Ty::I16,
            T::U32 | T::I32 | T::Fixed => Ty::I32,
            T::Str | T::Float => Ty::Ptr,
        }
    }
    pub fn signed(self) -> bool {
        matches!(self, T::I8 | T::I16 | T::I32 | T::Fixed | T::Float)
    }
    pub fn size(self) -> u16 {
        match self {
            T::U8 | T::I8 => 1,
            T::U16 | T::I16 | T::Str => 2,
            T::U32 | T::I32 | T::Fixed => 4,
            T::Float => 5,
        }
    }
    /// An integer type (not String, Fixed or Float).
    pub fn is_int(self) -> bool {
        !matches!(self, T::Str | T::Fixed | T::Float)
    }
    pub fn name(self) -> &'static str {
        match self {
            T::U8 => "UByte",
            T::I8 => "Byte",
            T::U16 => "UInteger",
            T::I16 => "Integer",
            T::U32 => "ULong",
            T::I32 => "Long",
            T::Str => "String",
            T::Fixed => "Fixed",
            T::Float => "Float",
        }
    }
    fn of_size(size: u16, signed: bool) -> T {
        match (size, signed) {
            (1, false) => T::U8,
            (1, true) => T::I8,
            (2, false) => T::U16,
            (2, true) => T::I16,
            (_, false) => T::U32,
            (_, true) => T::I32,
        }
    }
    /// Wrap an exact value to this type (sign-extended if signed).
    pub fn wrap(self, v: i64) -> i64 {
        if self == T::Float {
            return v;
        }
        let bits = self.size() as u32 * 8;
        let m = (1i64 << bits) - 1;
        let u = v & m;
        if self.signed() && u >> (bits - 1) != 0 { u - (1i64 << bits) } else { u }
    }
}

/// The common type of a binary operator (integers < Fixed < Float).
pub fn common(a: T, b: T) -> T {
    if a == T::Float || b == T::Float {
        return T::Float;
    }
    if a == T::Fixed || b == T::Fixed {
        return T::Fixed;
    }
    T::of_size(a.size().max(b.size()), a.signed() || b.signed())
}

/// The type a numeric constant takes (zxbc's rule, found by experiment):
/// a whole number the smallest integer type that holds it, a fraction
/// Fixed when -32768 < v < 32767, else Float; Float-typed constants
/// (PI) Float.
pub fn const_type(n: Num) -> T {
    match n {
        Num::I(v) => smallest(v),
        Num::P(_) => T::Float,
        Num::F(v) if v.fract() == 0.0 && v.abs() < 1.8e19 => {
            if v >= 0.0 && v > u32::MAX as f64 {
                T::U32
            } else {
                smallest(v as i64)
            }
        }
        Num::F(v) if v > -32768.0 && v < 32767.0 => T::Fixed,
        Num::F(_) => T::Float,
    }
}

/// A Fixed constant: the value times 65536 truncated towards zero,
/// wrapped to 32 bits (zxbc).
pub fn fixed_bits(x: f64) -> i64 {
    T::I32.wrap((x * 65536.0).trunc() as i64)
}

/// A Float constant in the ROM's form as zxbc writes it: the double's
/// mantissa truncated to 32 bits, always the float form (0 is all zero
/// bytes). `None`: too big.
pub fn float_bytes(x: f64) -> Option<[u8; 5]> {
    if x == 0.0 || !x.is_finite() && x.is_nan() {
        return Some([0; 5]);
    }
    if !x.is_finite() {
        return None;
    }
    let neg = x < 0.0;
    let bits = x.abs().to_bits();
    let (e, m) = ((bits >> 52) as i64, bits & ((1u64 << 52) - 1));
    // value = 0.1mmm * 2^exp, the mantissa with its leading 1.
    let (exp, mant) = if e == 0 {
        // Subnormal doubles: far below the ROM's range.
        return Some([0; 5]);
    } else {
        (e - 1022, (m | 1u64 << 52) << 11)
    };
    let byte = exp + 128;
    if byte > 255 {
        return None;
    }
    if byte < 1 {
        return Some([0; 5]);
    }
    let m32 = (mant >> 32) as u32;
    let b1 = ((m32 >> 24) as u8 & 0x7F) | if neg { 0x80 } else { 0 };
    Some([byte as u8, b1, (m32 >> 16) as u8, (m32 >> 8) as u8, m32 as u8])
}

/// The exact decimal of a Fixed value, as zxbc prints it: sign, integer
/// part, and every digit of the fraction.
pub fn fixed_text(v: i64) -> String {
    let v = T::I32.wrap(v);
    let neg = v < 0;
    let m = v.unsigned_abs();
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push_str(&((m >> 16) & 0xFFFF).to_string());
    let mut f = m & 0xFFFF;
    if f != 0 {
        s.push('.');
        while f != 0 {
            f *= 10;
            s.push((b'0' + (f >> 16) as u8) as char);
            f &= 0xFFFF;
        }
    }
    s
}

/// The smallest type that holds a constant.
pub fn smallest(v: i64) -> T {
    match v {
        0..=255 => T::U8,
        -128..=-1 => T::I8,
        256..=65535 => T::U16,
        -32768..=-129 => T::I16,
        65536..=0xFFFF_FFFF => T::U32,
        _ => T::I32,
    }
}

fn of_typename(t: TypeName) -> Option<T> {
    Some(match t {
        TypeName::Byte => T::I8,
        TypeName::UByte => T::U8,
        TypeName::Integer => T::I16,
        TypeName::UInteger => T::U16,
        TypeName::Long => T::I32,
        TypeName::ULong => T::U32,
        TypeName::String => T::Str,
        TypeName::Fixed => T::Fixed,
        TypeName::Float => T::Float,
        // A record's address is a UInteger (CAST, PEEK).
        TypeName::RecPtr(_) => T::U16,
        TypeName::Record(_) => return None,
    })
}

/// A compile-time number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    I(i64),
    F(f64),
    /// A Float-typed constant: PI, a maths function, VAL or CAST to
    /// Float of constants (an operator or ABS on constants gives `F`:
    /// `fold`).
    P(f64),
}

impl Num {
    fn f(self) -> f64 {
        match self {
            Num::I(v) => v as f64,
            Num::F(v) | Num::P(v) => v,
        }
    }
    fn truthy(self) -> bool {
        match self {
            Num::I(v) => v != 0,
            Num::F(v) | Num::P(v) => v != 0.0,
        }
    }
    /// As an integer (fractions truncated).
    fn int(self) -> i64 {
        match self {
            Num::I(v) => v,
            Num::F(v) | Num::P(v) => v.trunc() as i64,
        }
    }
    /// As an integer the way a run-time conversion does it (floor,
    /// zxbc's rule for Float and Fixed values).
    fn floor(self) -> i64 {
        match self {
            Num::I(v) => v,
            Num::F(v) | Num::P(v) => v.floor() as i64,
        }
    }
}

/// A compile-time value.
#[derive(Clone, Debug, PartialEq)]
pub enum KVal {
    N(Num),
    S(Vec<u8>),
}

/// An evaluated expression.
#[derive(Clone, Debug)]
enum Ev {
    K(Num),
    KS(Vec<u8>),
    I(Value, T),
    /// A string handle; `true` if it is a temporary of this statement.
    S(Value, bool),
    /// A Float: the address of its 5 bytes (a variable, a constant or a
    /// temporary of this statement).
    F(Value),
    /// `RND`: `RND * n` scales a 16-bit fraction to an integer; elsewhere
    /// it is a Float.
    Rnd,
    /// A Float that is a whole number held as an integer (Float
    /// demotion, `demote.rs`).
    N(Dn),
    /// An error was reported.
    Bad,
}

/// A demoted Float: the integer `v` of type `t` (Integer, UInteger or
/// Long) whose value lies in `lo..=hi` (within `demote::EXACT`). Its 5
/// bytes are the normalised form of the number (`float_bytes`, which
/// `__zxc_ffromi` writes), already at `home` for a demoted FOR counter.
#[derive(Clone, Copy, Debug)]
struct Dn {
    v: Value,
    t: T,
    lo: i64,
    hi: i64,
    home: Option<Value>,
}

/// A FOR counter running on an integer (Float demotion): the variable
/// (its storage), the slot holding the integer, its range.
#[derive(Clone, Debug)]
struct Demoted {
    store: Store,
    slot: SlotId,
    c: crate::demote::Counter,
}

// ---------------------------------------------------------------- symbols

#[derive(Clone, Debug, PartialEq)]
enum Store {
    Global(String),
    Slot(SlotId),
    /// `DIM ... AT address`.
    Addr(i64),
    /// `DIM ... AT @other + k`.
    GlobalOff(String, i32),
    /// A ByRef parameter: the slot holds the address.
    Ref(SlotId),
}

#[derive(Clone, Debug)]
struct Var {
    ty: T,
    store: Store,
    /// Array dimensions (lower, upper).
    dims: Option<Vec<(i64, i64)>>,
    /// A record (`ty` is UInteger: a TYPE PTR's value, or unused).
    rec: Option<RecRef>,
    /// An array with run-time bounds, through a descriptor (a dynamic
    /// array, whose storage is its descriptor, or an array parameter,
    /// which holds a descriptor's address): its number of dimensions (0:
    /// not known here). `dims` is None then.
    desc: Option<u8>,
}

impl Var {
    fn is_array(&self) -> bool {
        self.dims.is_some() || self.desc.is_some()
    }
}

/// An array descriptor: `[data:u16][dims:u8]`, then `[lo:i16][count:u16]`
/// per dimension (zxc_debug::Type::DynArray reads the same layout).
fn desc_size(dims: u8) -> u16 {
    3 + 4 * dims.max(1) as u16
}

/// Dimensions a descriptor of unknown rank has room for.
const DESC_DIMS_MAX: u8 = zxc_debug::DYN_DIMS_MAX;

/// A record use: TYPE `id`, by address (`ptr`: a `T PTR`, which holds
/// the address) or in place.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RecRef {
    id: usize,
    ptr: bool,
}

/// A field's type.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FT {
    S(T),
    Rec(usize),
    Ptr(usize),
}

#[derive(Clone, Debug)]
struct RField {
    name: String,
    off: u16,
    ty: FT,
    dims: Option<Vec<(i64, i64)>>,
}

/// A TYPE: its fields at their offsets (packed, as in Sinclair memory).
#[derive(Clone, Debug)]
struct Rec {
    name: String,
    size: u16,
    fields: Vec<RField>,
    dbg: TypeId,
    /// END TYPE seen (its layout is known).
    done: bool,
}

impl Var {
    fn count(&self) -> i64 {
        self.dims.as_ref().map_or(1, |d| d.iter().map(|(l, u)| (u - l + 1).max(0)).product())
    }
}

#[derive(Clone, Debug)]
struct PInfo {
    name: String,
    ty: Option<T>,
    byref: bool,
    rec: Option<RecRef>,
    /// `= value`: an optional parameter's default.
    default: Option<Expr>,
    /// `a()`: an array parameter (a descriptor's address) and the number
    /// of indexes the body uses with it (0: none).
    array: Option<u8>,
}

#[derive(Clone, Debug)]
struct FnInfo {
    ir: String,
    params: Vec<PInfo>,
    ret: Option<T>,
    /// `AS name PTR`: the result is a record's address.
    ret_rec: Option<RecRef>,
    is_function: bool,
    conv: Conv,
    contract: Option<zxc_contract::Contract>,
    /// The body is ASM only: string arguments are borrowed, not owned.
    asm_only: bool,
    /// A signature zxc cannot call (Float through an ASM or contract
    /// routine, an array or optional parameter): calling it is unsupported.
    unsupported: Option<(&'static str, String)>,
    loc: Loc,
    unit: usize,
    defined: bool,
}

// ---------------------------------------------------------------- module context

struct Cx {
    m: Module,
    opts: Options,
    diags: Vec<Diagnostic>,
    /// unit -> (unit file index -> module file index)
    fmap: Vec<Vec<u32>>,
    names: Vec<Vec<String>>,
    unit: usize,
    globals: HashMap<String, Var>,
    consts: HashMap<String, KVal>,
    funcs: HashMap<String, FnInfo>,
    missing_library: bool,
    strlits: HashMap<Vec<u8>, String>,
    /// 0-terminated constant texts (Kit text parameters).
    textlits: HashMap<Vec<u8>, String>,
    /// Float constants (5 bytes -> global).
    fconsts: HashMap<[u8; 5], String>,
    rt: HashMap<String, zxc_contract::Contract>,
    asm_k: u32,
    asm_symbols: Vec<String>,
    /// Globals declared at run time positions with debug info.
    tmp_k: u32,
    recs: Vec<Rec>,
    rec_keys: HashMap<String, usize>,
    /// zxc extensions the program uses (`check --compat`).
    exts: Vec<Diagnostic>,
    /// RESTORE targets: (owner, label key) -> offset in the DATA table
    /// (owner: a SUB's key, or "" for the main program).
    data_labels: HashMap<(String, String), u16>,
    /// Built-ins of zxbc's libraries the program included (`point`,
    /// `attr`, `screen`).
    libs: HashSet<String>,
    /// What the generated bindings say about names (`#pragma zxc_*`).
    hints: zxc_contract::Hints,
    /// Kit modules a "not selected" error was given for (once each), and
    /// the error (its index in `diags`).
    absent_told: HashMap<String, usize>,
    /// `#pragma push(name)`: the options saved, innermost last.
    pstack: Vec<(&'static str, u8)>,
    /// `case_insensitive` where the pragmas stand (`opts.ignore_case`
    /// is the whole program's).
    case_here: bool,
    /// SUBs and FUNCTIONs declared where `case_insensitive` held, in a
    /// case-sensitive program (zxbc's libraries): lower case -> the
    /// name as declared, so any spelling finds them (`MID`, `Left`).
    any_case: HashMap<String, String>,
    /// The options at the start of each top-level item, per unit (see
    /// `program`: zxbc's options hold from their `#pragma` line on).
    at_item: Vec<Vec<OptState>>,
    /// Float demotion: on (release builds), and what the program does
    /// to its variables (`demote::Facts`).
    demote: Option<crate::demote::Facts>,
    /// `#pragma zxc_bank = N` (M8): the 128K RAM bank of the SUBs and
    /// FUNCTIONs that follow (`None`: main memory), and each one's bank
    /// (by key).
    bank_now: Option<u8>,
    fn_banks: HashMap<String, u8>,
    /// `#pragma zxc_noinline` (M7.1): the next SUB or FUNCTION is never
    /// inlined; the ones so marked (by key).
    noinline_next: bool,
    fn_noinline: std::collections::HashSet<String>,
    /// `#pragma zxc_cold` (M11): the next SUB or FUNCTION is rarely run
    /// (compact code under `[compile] compact = "cold"`).
    cold_next: bool,
    fn_cold: std::collections::HashSet<String>,
    /// `#pragma zxc_used` (M12a): the next SUB or FUNCTION is kept in a
    /// release build even when nothing calls it.
    used_next: bool,
    fn_used: std::collections::HashSet<String>,
}

/// The options `#pragma` sets where it stands, and its `push` stack.
/// (Case sensitivity is the whole program's: its value at the end.)
#[derive(Clone, Debug)]
struct OptState {
    array_base: u8,
    string_base: u8,
    explicit: bool,
    strict: bool,
    case_here: bool,
    stack: Vec<(&'static str, u8)>,
}

/// The options `#pragma push(name)` / `pop(name)` save and restore.
const PRAGMA_OPTIONS: &[&str] = &["array_base", "string_base", "case_insensitive", "explicit", "strict"];

impl Cx {
    fn opt_state(&self) -> OptState {
        OptState {
            array_base: self.opts.array_base,
            string_base: self.opts.string_base,
            explicit: self.opts.explicit,
            strict: self.opts.strict,
            case_here: self.case_here,
            stack: self.pstack.clone(),
        }
    }

    fn set_opt_state(&mut self, s: &OptState) {
        self.opts.array_base = s.array_base;
        self.opts.string_base = s.string_base;
        self.opts.explicit = s.explicit;
        self.opts.strict = s.strict;
        self.case_here = s.case_here;
        self.pstack = s.stack.clone();
    }

    /// The options where top-level item `i` of the current unit starts.
    fn options_at(&mut self, i: usize) {
        if let Some(s) = self.at_item.get(self.unit).and_then(|v| v.get(i)).cloned() {
            self.set_opt_state(&s);
        }
    }

    fn option(&self, n: &str) -> u8 {
        match n {
            "array_base" => self.opts.array_base,
            "string_base" => self.opts.string_base,
            "case_insensitive" => self.case_here as u8,
            "explicit" => self.opts.explicit as u8,
            "strict" => self.opts.strict as u8,
            _ => 0,
        }
    }

    /// Set an option where the pragma stands (`first`: the first pass,
    /// which also settles case sensitivity for the whole program).
    fn set_option(&mut self, n: &str, v: u8, first: bool) {
        match n {
            "array_base" => self.opts.array_base = v,
            "string_base" => self.opts.string_base = v,
            "case_insensitive" => {
                self.case_here = v != 0;
                if first {
                    self.opts.ignore_case = v != 0;
                }
            }
            "explicit" => self.opts.explicit = v != 0,
            "strict" => self.opts.strict = v != 0,
            _ => {}
        }
    }
    fn key(&self, n: &str) -> String {
        if self.opts.ignore_case {
            return n.to_ascii_lowercase();
        }
        if !self.any_case.is_empty()
            && let Some(k) = self.any_case.get(&n.to_ascii_lowercase())
        {
            return k.clone();
        }
        n.to_string()
    }

    /// A SUB or FUNCTION declared: where `case_insensitive` holds in a
    /// case-sensitive program, any spelling of its name finds it.
    fn any_case_name(&mut self, n: &str) {
        if self.case_here && !self.opts.ignore_case {
            self.any_case.entry(n.to_ascii_lowercase()).or_insert_with(|| n.to_string());
        }
    }

    /// Inline assembler through the adapter (zxbasm syntax to ours), with
    /// the source line of each line.
    fn asm_lines(&mut self, lines: &[(String, Loc)], l: Loc) -> Vec<(String, Loc)> {
        self.asm_k += 1;
        let k = self.asm_k;
        let raw: Vec<String> = lines.iter().map(|x| x.0.clone()).collect();
        let a = crate::asm::adapt(&raw, k);
        for (i, e) in a.errors {
            let at = lines.get(i).map_or(l, |x| x.1);
            self.err(at, e);
        }
        for s in a.symbols {
            if !self.asm_symbols.contains(&s) {
                self.asm_symbols.push(s);
            }
        }
        a.lines.into_iter().map(|(t, i)| (t, lines.get(i).map_or(l, |x| x.1))).collect()
    }

    /// Labels and ASM blocks no BASIC statement reaches (after END, a
    /// GOTO or RETURN, or outside the main program): their own piece of
    /// code (an internal function nothing calls), so data and routines
    /// there are kept and `@label` gives their address.
    fn detach(&mut self, owner: &str, items: &[&Stmt]) {
        let mut lines = Vec::new();
        for s in items {
            match s {
                Stmt::Label(n, l) => lines.push((format!("{} equ $", label_symbol(owner, &self.key(n))), *l)),
                Stmt::Asm(ls, l) => lines.extend(self.asm_lines(ls, *l)),
                _ => {}
            }
        }
        let Some(first) = items.first() else { return };
        self.tmp_k += 1;
        let mut f = Function::new(&format!("__asm{}", self.tmp_k), &[], None);
        f.symbol = format!("__zxc_asm{}", self.tmp_k);
        f.attrs.internal = true;
        f.loc = self.loc(first.loc());
        let mut b = Builder::new(&mut f);
        for (text, l) in asm_groups(&lines) {
            b.loc = self.loc(l);
            b.stmt();
            b.asm(&text, None);
        }
        b.unreachable();
        drop(b);
        self.m.functions.push(f);
    }

    fn loc(&self, l: Loc) -> Loc {
        let f = self.fmap[self.unit].get(l.file as usize).copied().unwrap_or(0);
        Loc::new(f, l.line, l.col)
    }

    fn file(&self, l: Loc) -> String {
        self.names[self.unit].get(l.file as usize).cloned().unwrap_or_default()
    }

    fn err(&mut self, l: Loc, msg: impl Into<String>) {
        let f = self.file(l);
        self.diags.push(Diagnostic::new(&f, l.line, l.col, Severity::Error, msg.into()));
    }

    fn warn(&mut self, l: Loc, msg: impl Into<String>) {
        let f = self.file(l);
        self.diags.push(Diagnostic::new(&f, l.line, l.col, Severity::Warning, msg.into()));
    }

    /// Did the program skip a library include (so unknown names may be
    /// that library's)?
    fn missing_library(&self) -> bool {
        self.missing_library
    }

    fn unsupported(&mut self, l: Loc, key: &str, detail: Option<&str>) {
        let f = self.file(l);
        self.diags.push(crate::unsupported::diag(key, &f, l.line, l.col, detail));
    }

    // ------------------------------------------------ names the bindings know (ERGONOMICS §3)

    /// A hint table's entry for a name (case-insensitively with
    /// --ignore-case).
    fn hint<'h, V>(&self, map: &'h HashMap<String, V>, n: &str) -> Option<&'h V> {
        map.get(n).or_else(|| if self.opts.ignore_case { map.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v) } else { None })
    }

    /// Is `n` a bit constant of the bindings (`#pragma zxc_flags`)?
    fn is_flag(&self, n: &str) -> bool {
        self.hints.flags.contains(n) || (self.opts.ignore_case && self.hints.flags.iter().any(|k| k.eq_ignore_ascii_case(n)))
    }

    /// A name of a Kit module the game does not select: one error per
    /// module (the first name used), instead of "unknown SUB" or "not
    /// declared" for each. True if `n` is one.
    fn absent(&mut self, n: &str, l: Loc) -> bool {
        let Some(m) = self.hint(&self.hints.absent, n).cloned() else { return false };
        let msg = format!("{n} is in Kit module '{m}', which ferrite-game.toml does not select: add \"{m}\" to [kit] modules");
        match self.absent_told.get(&m) {
            None => {
                self.absent_told.insert(m, self.diags.len());
                self.err(l, msg);
            }
            // Declarations are checked before statements: the error is
            // at the first use in the file.
            Some(&i) => {
                let file = self.file(l);
                let d = &mut self.diags[i];
                if d.file == file && (l.line, l.col) < (d.line, d.col) {
                    (d.line, d.col, d.message) = (l.line, l.col, msg);
                }
            }
        }
        true
    }

    /// A Kit routine only the Kit calls (declared under KIT_INTERNAL).
    /// True if `n` is one (reported).
    fn internal(&mut self, n: &str, l: Loc) -> bool {
        let hit = self.hints.internal.contains(n) || (self.opts.ignore_case && self.hints.internal.iter().any(|k| k.eq_ignore_ascii_case(n)));
        if hit {
            self.err(l, format!("{n} is internal to the Kit; games don't call it"));
        }
        hit
    }

    /// An unknown name the bindings explain (internal, or in a module not
    /// selected): reported. True if it was one.
    fn kit_name(&mut self, n: &str, l: Loc) -> bool {
        self.internal(n, l) || self.absent(n, l)
    }

    /// Who writes a read-only Kit variable or field (`name` or
    /// `record.field`): "the Kit" or the routine.
    fn readonly(&self, key: &str) -> Option<String> {
        self.hint(&self.hints.readonly, key).map(|by| if by == "?" { "the Kit".to_string() } else { by.clone() })
    }

    /// ": did you mean X?" for an unknown SUB or FUNCTION (the closest
    /// routine of the program or its bindings), or "" when none is close.
    fn routine_hint(&self, n: &str) -> String {
        // In declaration order.
        let mut fs: Vec<&FnInfo> = self.funcs.values().filter(|f| f.ir != "main.basic").collect();
        fs.sort_by_key(|f| (f.unit, f.loc.file, f.loc.line, f.loc.col));
        let near = closest(n, fs.iter().map(|f| f.ir.as_str()));
        match near.first() {
            Some(c) if c.eq_ignore_ascii_case(n) && c.starts_with("kit_") && self.funcs.get(&self.key(c)).is_some_and(|f| f.contract.is_some()) => {
                format!(": Kit routines are lower case: {c}")
            }
            Some(_) => format!(": did you mean {}?", one_of(&near)),
            None => String::new(),
        }
    }

    fn dbg_type(&mut self, t: T) -> TypeId {
        let ty = match t {
            T::Str => DbgType::BasicString,
            T::Fixed => DbgType::Fixed,
            T::Float => DbgType::Float,
            _ => DbgType::Int { name: t.name().into(), size: t.size() as u8, signed: t.signed() },
        };
        self.m.add_type(ty)
    }

    /// A zxc extension (zxbc has no equivalent): noted for `check --compat`.
    fn ext(&mut self, l: Loc, key: &str) {
        let file = self.file(l);
        let d = crate::unsupported::extension(key, &file, l.line, l.col);
        if !self.exts.iter().any(|x| x.code == d.code && x.file == d.file && x.line == d.line) {
            self.exts.push(d);
        }
    }

    /// The bytes a variable's storage takes (a dynamic array's: its
    /// descriptor).
    fn storage(&self, v: &Var) -> i64 {
        match v.desc {
            Some(n) => desc_size(n) as i64,
            None => self.esize(v) * v.count(),
        }
    }

    /// The size of one element of a variable.
    fn esize(&self, v: &Var) -> i64 {
        match v.rec {
            Some(r) if !r.ptr => self.recs[r.id].size as i64,
            _ => v.ty.size() as i64,
        }
    }

    /// A type name: its T and record (records are used through their
    /// addresses: the T of one is UInteger).
    fn resolve(&mut self, t: TypeName, l: Loc) -> Option<(T, Option<RecRef>)> {
        match t {
            TypeName::Record(i) | TypeName::RecPtr(i) => {
                let n = crate::ast::type_ident(i);
                let Some(&id) = self.rec_keys.get(&self.key(&n)) else {
                    if !self.absent(&n, l) {
                        self.err(l, format!("TYPE {n} is not declared (declare it with TYPE {n} ... END TYPE before using it)"));
                    }
                    return None;
                };
                let ptr = matches!(t, TypeName::RecPtr(_));
                if ptr {
                    self.ext(l, "ptr");
                }
                Some((T::U16, Some(RecRef { id, ptr })))
            }
            t => of_typename(t).map(|x| (x, None)),
        }
    }

    /// `T PTR` for the debugger: a pointer named as BASIC writes it.
    fn rec_ptr_dbg(&mut self, id: usize) -> TypeId {
        let to = self.recs[id].dbg;
        let p = self.m.add_type(DbgType::Pointer { to: Some(to) });
        self.m.add_type(DbgType::Typedef { name: format!("{} PTR", self.recs[id].name), ty: p })
    }

    fn dbg_var_type(&mut self, v: &Var) -> TypeId {
        let e = match v.rec {
            Some(r) if !r.ptr => self.recs[r.id].dbg,
            Some(r) => self.rec_ptr_dbg(r.id),
            None => self.dbg_type(v.ty),
        };
        if let Some(n) = v.desc {
            return self.m.add_type(DbgType::DynArray { elem: e, dims: n });
        }
        match &v.dims {
            Some(d) => {
                let dims = d.iter().map(|(l, u)| zxc_debug::Dim { lo: *l as i32, count: (u - l + 1).max(0) as u32 }).collect();
                self.m.add_type(DbgType::Array { elem: e, dims })
            }
            None => e,
        }
    }

    /// A runtime routine, declared as an extern with its contract.
    fn rt(&mut self, name: &str) -> String {
        if self.m.extern_(name).is_none() {
            let c = self.rt.get(name).cloned().unwrap_or_else(|| panic!("no runtime routine {name}"));
            let params = c.inputs.iter().map(|p| contract_ty(&p.ty)).collect();
            let ret = c.outputs.first().map(|p| contract_ty(&p.ty));
            self.m.externs.push(Extern {
                name: name.into(),
                symbol: name.into(),
                params,
                ret,
                contract: Some(c.to_line()),
                ret_bool: false,
            });
        }
        name.to_string()
    }

    /// A Float constant's global.
    fn fconst(&mut self, b: [u8; 5]) -> String {
        if let Some(n) = self.fconsts.get(&b) {
            return n.clone();
        }
        let n = format!("__bfp{}", self.fconsts.len());
        self.m.globals.push(Global {
            name: n.clone(),
            symbol: format!("__zxc_fp{}", self.fconsts.len()),
            size: 5,
            align: 1,
            init: Some(vec![IInit::Bytes(b.to_vec())]),
            konst: true,
            volatile: false,
            internal: true,
            dbg: None,
            external: false,
        });
        self.fconsts.insert(b, n.clone());
        n
    }

    /// A string literal's handle global (`[len:u16][bytes]`).
    /// Constant text for a Kit text parameter: the bytes and a 0.
    fn textlit(&mut self, s: &[u8]) -> String {
        let mut z = s.to_vec();
        z.push(0);
        if let Some(n) = self.textlits.get(&z) {
            return n.clone();
        }
        let n = format!("__btxt{}", self.textlits.len());
        self.m.globals.push(Global {
            name: n.clone(),
            symbol: format!("__zxc_bz{}", self.textlits.len()),
            size: z.len() as u16,
            align: 1,
            init: Some(vec![IInit::Bytes(z.clone())]),
            konst: true,
            volatile: false,
            internal: true,
            dbg: None,
            external: false,
        });
        self.textlits.insert(z, n.clone());
        n
    }

    fn strlit(&mut self, s: &[u8]) -> String {
        if let Some(n) = self.strlits.get(s) {
            return n.clone();
        }
        let n = format!("__bstr{}", self.strlits.len());
        let mut bytes = vec![s.len() as u8, (s.len() >> 8) as u8];
        bytes.extend_from_slice(s);
        self.m.globals.push(Global {
            name: n.clone(),
            symbol: format!("__zxc_bs{}", self.strlits.len()),
            size: bytes.len() as u16,
            align: 1,
            init: Some(vec![IInit::Bytes(bytes)]),
            konst: true,
            volatile: false,
            internal: true,
            dbg: None,
            external: false,
        });
        self.strlits.insert(s.to_vec(), n.clone());
        n
    }
}

fn contract_ty(t: &zxc_contract::CType) -> Ty {
    use zxc_contract::CType as C;
    match t {
        C::U8 | C::I8 | C::Bool | C::Char => Ty::I8,
        C::U16 | C::I16 => Ty::I16,
        C::U32 | C::I32 | C::Fixed => Ty::I32,
        C::Ptr(_) | C::Fn | C::Callback(_) | C::Struct(_) => Ty::Ptr,
        C::Float => Ty::I32,
        C::Array(t, _) => contract_ty(t),
        // (Record fields only; its integer part.)
        C::Fixed8 { .. } => Ty::I16,
    }
}

/// Python-like folding of constants. The result is a new number typed
/// by its value, as zxbc types a literal (Fixed for a fraction in
/// range), even when an operand was Float-typed: zxbc 1.19 makes
/// `PI / 7 + n` and `-SIN(200) + n` Fixed sums (n an Integer) but keeps
/// `SIN(200) + n` Float (`zxc differ --fuzz-float`, seed 168). Assigned
/// to a Float, a constant keeps its exact value either way.
fn fold(op: BinOp, a: Num, b: Num) -> Result<Num, &'static str> {
    fold_num(op, a, b)
}

fn fold_num(op: BinOp, a: Num, b: Num) -> Result<Num, &'static str> {
    use Num::*;
    let both_int = matches!((a, b), (I(_), I(_)));
    let (x, y) = (a.int(), b.int());
    Ok(match op {
        BinOp::Add if both_int => I(x.wrapping_add(y)),
        BinOp::Sub if both_int => I(x.wrapping_sub(y)),
        BinOp::Mul if both_int => I(x.wrapping_mul(y)),
        BinOp::Add => F(a.f() + b.f()),
        BinOp::Sub => F(a.f() - b.f()),
        BinOp::Mul => F(a.f() * b.f()),
        BinOp::Div => {
            if b.f() == 0.0 {
                return Err("division by zero");
            }
            let r = a.f() / b.f();
            if r.fract() == 0.0 && both_int && r.abs() < 9e15 { I(r as i64) } else { F(r) }
        }
        BinOp::Mod => {
            if b.f() == 0.0 {
                return Err("division by zero");
            }
            if both_int { I(pymod(x, y)) } else { F(a.f() - b.f() * (a.f() / b.f()).floor()) }
        }
        BinOp::Pow => {
            // `^` is a Float (the ROM's to-power) even for integers.
            P(a.f().powf(b.f()))
        }
        BinOp::Eq => I((a.f() == b.f()) as i64),
        BinOp::Ne => I((a.f() != b.f()) as i64),
        BinOp::Lt => I((a.f() < b.f()) as i64),
        BinOp::Le => I((a.f() <= b.f()) as i64),
        BinOp::Gt => I((a.f() > b.f()) as i64),
        BinOp::Ge => I((a.f() >= b.f()) as i64),
        BinOp::And => {
            if a.truthy() {
                b
            } else {
                a
            }
        }
        BinOp::Or => {
            if a.truthy() {
                a
            } else {
                b
            }
        }
        BinOp::Xor => I((a.truthy() != b.truthy()) as i64),
        BinOp::BAnd => I(x & y),
        BinOp::BOr => I(x | y),
        BinOp::BXor => I(x ^ y),
        BinOp::Shl => I(if (0..63).contains(&y) { x << y } else { 0 }),
        BinOp::Shr => I(if (0..63).contains(&y) { x >> y } else if x < 0 { -1 } else { 0 }),
    })
}

/// A GOTO or GOSUB statement in `body`, at any depth.
fn jumps(body: &[Stmt]) -> bool {
    body.iter().any(|s| match s {
        Stmt::Goto(..) | Stmt::Gosub(..) => true,
        Stmt::If(arms, els, _) => arms.iter().any(|(_, b)| jumps(b)) || els.as_deref().is_some_and(jumps),
        Stmt::For { body, .. } | Stmt::While(_, body, _) | Stmt::Do { body, .. } => jumps(body),
        _ => false,
    })
}

/// Python's floor modulo.
fn pymod(x: i64, y: i64) -> i64 {
    let r = x % y;
    if r != 0 && ((r < 0) != (y < 0)) { r + y } else { r }
}

// ---------------------------------------------------------------- the program

pub fn program(units: &[Unit], opts: &Options) -> (Module, Vec<String>, Vec<Diagnostic>) {
    let mut cx = Cx {
        m: Module::default(),
        opts: opts.clone(),
        diags: Vec::new(),
        fmap: Vec::new(),
        names: Vec::new(),
        unit: 0,
        globals: HashMap::new(),
        consts: HashMap::new(),
        funcs: HashMap::new(),
        missing_library: units.iter().any(|u| u.prog.missing_library),
        strlits: HashMap::new(),
        textlits: HashMap::new(),
        fconsts: HashMap::new(),
        rt: zxc_rt::contracts().contracts.into_iter().map(|c| (c.name.clone(), c)).collect(),
        asm_k: 0,
        asm_symbols: Vec::new(),
        tmp_k: 0,
        recs: Vec::new(),
        rec_keys: HashMap::new(),
        exts: Vec::new(),
        data_labels: HashMap::new(),
        libs: HashSet::new(),
        hints: zxc_contract::Hints::default(),
        absent_told: HashMap::new(),
        pstack: Vec::new(),
        case_here: opts.ignore_case,
        any_case: HashMap::new(),
        at_item: Vec::new(),
        demote: None,
        bank_now: None,
        fn_banks: HashMap::new(),
        noinline_next: false,
        fn_noinline: Default::default(),
        cold_next: false,
        fn_cold: Default::default(),
        used_next: false,
        fn_used: Default::default(),
    };
    for u in units {
        let map = u.files.iter().map(|f| cx.m.add_file(f, Lang::Basic)).collect();
        cx.fmap.push(map);
        cx.names.push(u.files.clone());
    }
    // Pragmas. zxbc's options hold from their line on, and `push(name)`
    // / `pop(name)` save and restore one (a library's own string base).
    // This first pass, in source order, reports their problems, keeps
    // the options at the start of every top-level item (each later pass
    // starts an item there and follows the pragmas inside it), and
    // settles what is the whole program's: case sensitivity (its value
    // at the end), the bindings' hints, the library built-ins.
    let start = cx.opt_state();
    for (k, u) in units.iter().enumerate() {
        cx.unit = k;
        let mut at = Vec::with_capacity(u.prog.items.len());
        for it in &u.prog.items {
            at.push(cx.opt_state());
            match it {
                Item::Stmt(s) => each_pragma(std::slice::from_ref(s), &mut |n, v, l| pragma(&mut cx, n, v, l, true)),
                Item::Func(f) => {
                    if let Some(b) = cx.bank_now {
                        let key = cx.key(&f.name);
                        cx.fn_banks.insert(key, b);
                    }
                    if std::mem::take(&mut cx.noinline_next) {
                        let key = cx.key(&f.name);
                        cx.fn_noinline.insert(key);
                    }
                    if std::mem::take(&mut cx.cold_next) {
                        let key = cx.key(&f.name);
                        cx.fn_cold.insert(key);
                    }
                    if std::mem::take(&mut cx.used_next) {
                        let key = cx.key(&f.name);
                        cx.fn_used.insert(key);
                    }
                    each_pragma(&f.body, &mut |n, v, l| pragma(&mut cx, n, v, l, true))
                }
                _ => {}
            }
        }
        cx.at_item.push(at);
    }
    cx.set_opt_state(&start);
    // TYPE names (signatures and records refer to them; the layouts come
    // in source order with the globals).
    for (k, u) in units.iter().enumerate() {
        cx.unit = k;
        for it in &u.prog.items {
            if let Item::Stmt(Stmt::TypeDecl(n, _, l)) = it {
                let key = cx.key(n);
                if cx.rec_keys.contains_key(&key) {
                    cx.err(*l, format!("TYPE {n} is declared twice"));
                    continue;
                }
                cx.ext(*l, "type");
                // The debugger names it as BASIC does (`Pt`, not
                // `struct Pt`): a name for the record's layout.
                let s = cx.m.add_type(DbgType::Struct { name: n.clone(), size: 0, fields: Vec::new(), union: false });
                let dbg = cx.m.add_type(DbgType::Typedef { name: n.clone(), ty: s });
                cx.rec_keys.insert(key, cx.recs.len());
                cx.recs.push(Rec { name: n.clone(), size: 0, fields: Vec::new(), dbg, done: false });
            }
        }
    }
    // Signatures.
    for (k, u) in units.iter().enumerate() {
        cx.unit = k;
        for (i, it) in u.prog.items.iter().enumerate() {
            cx.options_at(i);
            match it {
                Item::Func(f) => cx.any_case_name(&f.name),
                Item::Declare(d) => cx.any_case_name(&d.name),
                _ => {}
            }
            match it {
                Item::Func(f) => declare_fn(&mut cx, &f.name, f.is_function, &f.params, f.ret, f.dollar, f.conv, None, f.loc, true, asm_only(&f.body)),
                Item::Declare(d) => {
                    declare_fn(&mut cx, &d.name, d.is_function, &d.params, d.ret, d.dollar, d.conv, d.contract.as_deref(), d.loc, false, false)
                }
                _ => {}
            }
        }
    }
    // Globals and constants, in source order.
    for (k, u) in units.iter().enumerate() {
        cx.unit = k;
        let mut stmts = Vec::new();
        let mut scope = Scope::default();
        // (The item the statements in `stmts` start at.)
        let mut first = 0;
        for (i, it) in u.prog.items.iter().enumerate() {
            match it {
                Item::Stmt(s) => {
                    if stmts.is_empty() {
                        first = i;
                    }
                    stmts.push(s.clone())
                }
                Item::Extern(name, bounds, ty, label, l) => {
                    // What comes before it first (its TYPE, in source order).
                    cx.options_at(first);
                    declare_vars(&mut cx, &std::mem::take(&mut stmts), &mut scope, true);
                    cx.options_at(i);
                    cx.ext(*l, "extern");
                    let key = cx.key(name);
                    let (t, rec) = cx.resolve(*ty, *l).unwrap_or((T::U8, None));
                    // A table: constant bounds (lower default: the array base).
                    let dims = bounds.as_ref().map(|bs| {
                        let mut dims = Vec::new();
                        // `name()`: a table of unknown length, as one
                        // element (its name is its address).
                        if bs.is_empty() {
                            let b = cx.opts.array_base as i64;
                            dims.push((b, b));
                        }
                        for (lo, hi) in bs {
                            let tc = TypeCx { cx: &cx, scope: Some(&scope), global: true };
                            let lo_v = lo.as_ref().map_or(Some(cx.opts.array_base as i64), |e| tc.konst_int(e));
                            match (lo_v, tc.konst_int(hi)) {
                                (Some(a), Some(b)) if b >= a => dims.push((a, b)),
                                _ => cx.err(*l, format!("DECLARE EXTERN {name}: the bounds must be constants, upper at least lower")),
                            }
                        }
                        dims
                    });
                    let var = Var { ty: t, store: Store::Global(String::new()), dims: dims.clone(), rec, desc: None };
                    let count: i64 = dims.as_ref().map_or(1, |d| d.iter().map(|(a, b)| b - a + 1).product());
                    let size = (cx.esize(&var) * count).min(0xFFFF) as u16;
                    let ir = name.to_string();
                    if !cx.m.globals.iter().any(|g| g.name == ir) {
                        let dbg = cx.dbg_var_type(&var);
                        let loc = cx.loc(*l);
                        cx.m.globals.push(Global {
                            name: ir.clone(),
                            symbol: label.clone(),
                            size,
                            align: 1,
                            init: None,
                            konst: false,
                            volatile: true,
                            internal: false,
                            dbg: Some((dbg, loc)),
                            external: true,
                        });
                    }
                    cx.globals.insert(key, Var { ty: t, store: Store::Global(ir), dims, rec, desc: None });
                }
                _ => {}
            }
        }
        cx.options_at(first);
        declare_vars(&mut cx, &stmts, &mut scope, true);
    }
    data_table(&mut cx, units);
    // Float demotion: what the program does to its variables.
    if opts.demote && !opts.debug {
        let items = || units.iter().flat_map(|u| u.prog.items.iter());
        let main: Vec<&Stmt> = items().filter_map(|i| if let Item::Stmt(s) = i { Some(s) } else { None }).collect();
        let fns: Vec<&FuncDef> = items().filter_map(|i| if let Item::Func(f) = i { Some(f) } else { None }).collect();
        let byref = |n: &str, i: usize| cx.funcs.get(&cx.key(n)).is_some_and(|f| f.params.get(i).is_some_and(|p| p.byref));
        let facts = crate::demote::facts(&main, &fns, &byref);
        cx.demote = Some(facts);
    }
    // Functions.
    for (k, u) in units.iter().enumerate() {
        cx.unit = k;
        for (i, it) in u.prog.items.iter().enumerate() {
            if let Item::Func(fd) = it {
                cx.options_at(i);
                let f = lower_function(&mut cx, fd);
                cx.m.functions.push(f);
            }
        }
    }
    // The main program: the first unit's statements.
    for (k, u) in units.iter().enumerate() {
        cx.unit = k;
        let stmts: Vec<&Stmt> = u.prog.items.iter().filter_map(|i| if let Item::Stmt(s) = i { Some(s) } else { None }).collect();
        cx.options_at(0);
        if k == 0 && opts.main_program {
            let f = lower_main(&mut cx, &stmts);
            cx.m.functions.push(f);
        } else if let Some(s) = stmts.iter().find(|s| executable(s)) {
            let l = s.loc();
            let msg = if opts.main_program {
                "statements outside SUB and FUNCTION run only in the main program (the first source)"
            } else {
                "statements outside SUB and FUNCTION run only in a BASIC main program (this program starts in C or asm)"
            };
            cx.err(l, msg);
        }
    }
    let asm_symbols = std::mem::take(&mut cx.asm_symbols);
    let mut diags = cx.diags;
    diags.extend(cx.exts);
    (cx.m, asm_symbols, diags)
}

/// The DATA table (`__data`, every item in source order, see bdata.asm)
/// and its pointer `__data_ptr`, when the program reads DATA.
fn data_table(cx: &mut Cx, units: &[Unit]) {
    fn walk(cx: &mut Cx, owner: &str, stmts: &[Stmt], out: &mut Vec<u8>, any: &mut bool) {
        for s in stmts {
            match s {
                Stmt::Label(n, _) => {
                    let k = (owner.to_string(), cx.key(n));
                    cx.data_labels.entry(k).or_insert(out.len() as u16);
                }
                Stmt::Data(items, _) => {
                    *any = true;
                    for e in items {
                        let k = TypeCx { cx, scope: None, global: true }.konst(e);
                        match k {
                            Some(KVal::S(b)) => {
                                out.push(2);
                                out.extend_from_slice(&(b.len() as u16).to_le_bytes());
                                out.extend_from_slice(&b);
                            }
                            Some(KVal::N(n)) => {
                                let bytes = match n {
                                    Num::I(v) if (-65535..=65535).contains(&v) => {
                                        let w = (v as i32 as u32 & 0xFFFF) as u16;
                                        let w = if v < 0 { w } else { v as u16 };
                                        Some([0, if v < 0 { 0xFF } else { 0 }, w as u8, (w >> 8) as u8, 0])
                                    }
                                    n => float_bytes(n.f()),
                                };
                                match bytes {
                                    Some(b) => {
                                        out.push(1);
                                        out.extend_from_slice(&b);
                                    }
                                    None => cx.err(e.loc(), "this DATA number is too big for a Float"),
                                }
                            }
                            None => cx.err(e.loc(), "DATA items must be constants: numbers, strings or CONSTs (READ a variable's value with a LET instead)"),
                        }
                    }
                }
                Stmt::Read(..) | Stmt::Restore(..) => *any = true,
                Stmt::If(arms, els, _) => {
                    for (_, b) in arms {
                        walk(cx, owner, b, out, any);
                    }
                    if let Some(b) = els {
                        walk(cx, owner, b, out, any);
                    }
                }
                Stmt::For { body, .. } | Stmt::While(_, body, _) | Stmt::Do { body, .. } => walk(cx, owner, body, out, any),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    let mut any = false;
    for (k, u) in units.iter().enumerate() {
        cx.unit = k;
        for it in &u.prog.items {
            match it {
                Item::Stmt(s) => walk(cx, "", std::slice::from_ref(s), &mut out, &mut any),
                Item::Func(fd) => {
                    let owner = cx.key(&fd.name);
                    walk(cx, &owner, &fd.body, &mut out, &mut any);
                }
                _ => {}
            }
        }
    }
    if !any {
        return;
    }
    out.push(0);
    for (name, size, init, konst) in [
        ("__data", out.len() as u16, IInit::Bytes(out.clone()), true),
        ("__data_ptr", 2, IInit::Addr("__data".into(), 0), false),
    ] {
        cx.m.globals.push(Global {
            name: name.into(),
            symbol: format!("__zxc_{}", &name[2..]),
            size,
            align: 1,
            init: Some(vec![init]),
            konst,
            volatile: false,
            internal: true,
            dbg: None,
            external: false,
        });
    }
}

/// The layout of `TYPE name` (at its place among the globals).
fn layout_rec(cx: &mut Cx, scope: &Scope, name: &str, fields: &[TField], l: Loc) {
    let Some(&id) = cx.rec_keys.get(&cx.key(name)) else { return };
    if cx.recs[id].done {
        return;
    }
    let mut off = 0i64;
    let mut fs: Vec<RField> = Vec::new();
    let mut dfs = Vec::new();
    for f in fields {
        let fkey = cx.key(&f.name);
        if fs.iter().any(|x| cx.key(&x.name) == fkey) {
            cx.err(f.loc, format!("TYPE {name}: field {} is declared twice", f.name));
            continue;
        }
        let ty = match f.ty {
            TypeName::Record(_) | TypeName::RecPtr(_) => {
                let Some((_, Some(r))) = cx.resolve(f.ty, f.loc) else { continue };
                if r.ptr {
                    FT::Ptr(r.id)
                } else if !cx.recs[r.id].done {
                    let inner = cx.recs[r.id].name.clone();
                    cx.err(f.loc, format!("TYPE {name}: field {} holds a whole {inner}, so TYPE {inner} must be complete (END TYPE) before TYPE {name}; a field AS {inner} PTR can point at it instead", f.name));
                    continue;
                } else {
                    FT::Rec(r.id)
                }
            }
            TypeName::String => {
                cx.err(f.loc, format!("TYPE {name}: field {} is a String, which a record cannot hold (its size changes): use a UByte array ({}(0 TO 31) AS UByte) or a separate String variable", f.name, f.name));
                continue;
            }
            t => FT::S(of_typename(t).unwrap()),
        };
        let mut dims = None;
        if let Some(bs) = &f.bounds {
            let mut d = Vec::new();
            for (lo, hi) in bs {
                let tc = TypeCx { cx, scope: Some(scope), global: true };
                let a = match lo {
                    Some(e) => tc.konst_int(e),
                    None => Some(cx.opts.array_base as i64),
                };
                let b = tc.konst_int(hi);
                match (a, b) {
                    (Some(a), Some(b)) if b >= a => d.push((a, b)),
                    _ => cx.err(f.loc, format!("TYPE {name}: the bounds of field {} must be constants with the upper one not below the lower one", f.name)),
                }
            }
            dims = Some(d);
        }
        let esz = match ty {
            FT::S(t) => t.size() as i64,
            FT::Rec(i) => cx.recs[i].size as i64,
            FT::Ptr(_) => 2,
        };
        let count: i64 = dims.as_ref().map_or(1, |d: &Vec<(i64, i64)>| d.iter().map(|(a, b)| b - a + 1).product());
        let mut dt = match ty {
            FT::S(t) => cx.dbg_type(t),
            FT::Rec(i) => cx.recs[i].dbg,
            FT::Ptr(i) => cx.rec_ptr_dbg(i),
        };
        if let Some(d) = &dims {
            let dims = d.iter().map(|(a, b)| zxc_debug::Dim { lo: *a as i32, count: (b - a + 1) as u32 }).collect();
            dt = cx.m.add_type(DbgType::Array { elem: dt, dims });
        }
        dfs.push(zxc_debug::Field { name: f.name.clone(), ty: dt, offset: off as u32 });
        fs.push(RField { name: f.name.clone(), off: off as u16, ty, dims });
        off += esz * count;
    }
    if off > 0xFFFF {
        cx.err(l, format!("TYPE {name} is larger than 65535 bytes"));
        off = 0;
    }
    let r = &mut cx.recs[id];
    r.size = off as u16;
    r.fields = fs;
    r.done = true;
    let dbg = match cx.m.types[r.dbg as usize] {
        DbgType::Typedef { ty, .. } => ty as usize,
        _ => r.dbg as usize,
    };
    cx.m.types[dbg] = DbgType::Struct { name: name.to_string(), size: off as u32, fields: dfs, union: false };
}

/// Inline assembler lines in pieces of one instruction each (labels and
/// comments go with the next instruction, trailing ones with the last).
fn asm_groups(lines: &[(String, Loc)]) -> Vec<(String, Loc)> {
    let code = |t: &str| {
        let t = t.trim();
        !t.is_empty() && !t.starts_with(';') && !t.to_ascii_lowercase().contains(" equ ") && !t.ends_with(':')
    };
    let mut groups: Vec<(String, Loc)> = Vec::new();
    let mut pending = String::new();
    for (t, l) in lines {
        pending.push_str(t);
        pending.push('\n');
        if code(t) {
            groups.push((std::mem::take(&mut pending), *l));
        }
    }
    match groups.last_mut() {
        Some(g) => g.0.push_str(&pending),
        None => groups.push((pending, lines.first().map_or(Loc::default(), |x| x.1))),
    }
    groups
}

/// The assembler symbol of BASIC label `key` of function `owner` (for
/// `@label`).
fn label_symbol(owner: &str, key: &str) -> String {
    format!("__zxc_lbl_{owner}_{key}")
}

/// In `jump_targets`' set when the code has a GOSUB (RETURN can then
/// enter a loop body from outside it: values live across a loop are kept
/// in memory).
const GOSUB_MARK: &str = "\0gosub";

/// GOSUBs a SUB may have pending at once (its frame's return stack).
const GOSUB_DEPTH: u16 = 32;

/// A value kept for a loop: a constant, or a global holding it.
enum Kept {
    Ssa(Value),
    Const(Ty, i64),
    Mem(String, Ty),
}

/// Labels GOTO and GOSUB jump to (keys), in nested statements too.
fn jump_targets(cx: &Cx, stmts: &[&Stmt], out: &mut HashSet<String>) {
    for s in stmts {
        match s {
            Stmt::Goto(n, _) => {
                out.insert(cx.key(n));
            }
            Stmt::Gosub(n, _) => {
                out.insert(cx.key(n));
                out.insert(GOSUB_MARK.into());
            }
            Stmt::On(_, sub, ns, _) => {
                for n in ns {
                    out.insert(cx.key(n));
                }
                if *sub {
                    out.insert(GOSUB_MARK.into());
                }
            }
            Stmt::If(arms, els, _) => {
                for (_, b) in arms {
                    jump_targets(cx, &b.iter().collect::<Vec<_>>(), out);
                }
                if let Some(b) = els {
                    jump_targets(cx, &b.iter().collect::<Vec<_>>(), out);
                }
            }
            Stmt::For { body, .. } | Stmt::While(_, body, _) | Stmt::Do { body, .. } => {
                jump_targets(cx, &body.iter().collect::<Vec<_>>(), out);
            }
            _ => {}
        }
    }
}

/// How many statements from the start of `stmts` are labels nothing
/// jumps to and ASM blocks, up to the last ASM block (0: none).
fn detached_run(cx: &Cx, stmts: &[&Stmt], jumps: &HashSet<String>) -> usize {
    let mut n = 0;
    for (i, s) in stmts.iter().enumerate() {
        match s {
            Stmt::Asm(..) => n = i + 1,
            Stmt::Label(l, _) if !jumps.contains(&cx.key(l)) => {}
            _ => break,
        }
    }
    n
}

fn executable(s: &Stmt) -> bool {
    !matches!(
        s,
        Stmt::Dim(..)
            | Stmt::Const(..)
            | Stmt::Pragma(..)
            | Stmt::Label(..)
            | Stmt::Asm(..)
            | Stmt::Unsupported(..)
            | Stmt::TypeDecl(..)
            | Stmt::Data(..)
    )
}

/// Every `#pragma` in `stmts` (nested ones too), in source order.
fn each_pragma(stmts: &[Stmt], f: &mut dyn FnMut(&str, &str, Loc)) {
    for s in stmts {
        match s {
            Stmt::Pragma(n, v, l) => f(n, v, *l),
            Stmt::If(arms, els, _) => {
                for (_, b) in arms {
                    each_pragma(b, f);
                }
                if let Some(b) = els {
                    each_pragma(b, f);
                }
            }
            Stmt::For { body, .. } | Stmt::While(_, body, _) | Stmt::Do { body, .. } => each_pragma(body, f),
            _ => {}
        }
    }
}

/// A `#pragma` where it stands. `first`: the first pass over the program
/// (see `program`), which reports problems and settles what holds for the
/// whole program; the later passes only follow the options.
fn pragma(cx: &mut Cx, n: &str, v: &str, l: Loc, first: bool) {
    let n = n.to_ascii_lowercase();
    // The bindings' notes on names (kit.bas): internal routines, bits,
    // what only the Kit writes.
    if let Some(kind) = n.strip_prefix("zxc_")
        && matches!(kind, "internal" | "flags" | "readonly" | "absent" | "callback")
    {
        if first {
            cx.hints.add(&format!("{kind} {}", v.trim().trim_matches('"')));
        }
        return;
    }
    // `push(name)` / `pop(name)`: save / restore an option (zxbc's
    // option stack).
    let stack_op = |op: &str| {
        let r = n.strip_prefix(op)?.trim().strip_prefix('(')?.strip_suffix(')')?.trim();
        Some(r.to_string())
    };
    for (op, push) in [("push", true), ("pop", false)] {
        let Some(name) = stack_op(op) else { continue };
        let Some(o) = PRAGMA_OPTIONS.iter().copied().find(|o| *o == name) else {
            if first {
                cx.warn(l, format!("#pragma {op}({name}): not an option zxc keeps ({}); ignored", PRAGMA_OPTIONS.join(", ")));
            }
            return;
        };
        if push {
            let v = cx.option(o);
            cx.pstack.push((o, v));
        } else {
            match cx.pstack.iter().rposition(|(k, _)| *k == o) {
                Some(i) => {
                    let (_, v) = cx.pstack.remove(i);
                    cx.set_option(o, v, first);
                }
                None if first => cx.err(l, format!("#pragma pop({name}) without a push({name}) before it")),
                None => {}
            }
        }
        return;
    }
    let v = v.trim().trim_matches('"').to_ascii_lowercase();
    let flag = matches!(v.as_str(), "true" | "1" | "on" | "") as u8;
    match n.as_str() {
        "array_base" | "string_base" => match v.parse::<u8>() {
            Ok(b @ (0 | 1)) => cx.set_option(&n, b, first),
            _ if first => cx.err(l, format!("#pragma {n} must be 0 or 1")),
            _ => {}
        },
        "case_insensitive" | "explicit" | "strict" => cx.set_option(&n, flag, first),
        "push" | "pop" | "once" => {}
        // 128K banking (M8): the SUBs and FUNCTIONs after it go into
        // RAM bank N; `main` (or `none`) puts the next ones in main memory.
        "zxc_bank" => {
            if !first {
                return;
            }
            cx.bank_now = match v.as_str() {
                "main" | "none" => None,
                _ => match v.parse::<u8>() {
                    Ok(b @ (0 | 1 | 3 | 4 | 6 | 7)) => Some(b),
                    Ok(b @ (2 | 5)) => {
                        cx.err(l, format!("#pragma zxc_bank = {b}: bank {b} is always paged in on the 128K (main memory); use 0, 1, 3, 4, 6 or 7, or main"));
                        None
                    }
                    _ => {
                        cx.err(l, format!("#pragma zxc_bank = {v}: the bank must be 0, 1, 3, 4, 6 or 7, or main"));
                        None
                    }
                },
            };
        }
        // M7.1: the SUB or FUNCTION after it is never inlined.
        "zxc_noinline" => {
            if first {
                cx.noinline_next = true;
            }
        }
        // M11: the SUB or FUNCTION after it is rarely run.
        "zxc_cold" => {
            if first {
                cx.cold_next = true;
            }
        }
        // M12a: the SUB or FUNCTION after it is kept when nothing calls it.
        "zxc_used" => {
            if first {
                cx.used_next = true;
            }
        }
        // zxc's library includes (<point.bas>, ...): built-ins they enable.
        "zxc_library" => {
            if first {
                cx.libs.insert(v);
            }
        }
        _ if first => cx.warn(l, format!("#pragma {n} is ignored")),
        _ => {}
    }
}

/// Is a SUB's body inline assembler only (with labels and comments)?
fn asm_only(body: &[Stmt]) -> bool {
    body.iter().any(|s| matches!(s, Stmt::Asm(..))) && body.iter().all(|s| matches!(s, Stmt::Asm(..) | Stmt::Pragma(..)))
}

#[allow(clippy::too_many_arguments)]
fn declare_fn(
    cx: &mut Cx,
    name: &str,
    is_function: bool,
    params: &[Param],
    ret: Option<TypeName>,
    dollar: bool,
    conv: Conv,
    contract: Option<&str>,
    loc: Loc,
    define: bool,
    asm: bool,
) {
    let key = cx.key(name);
    let mut unsupported = None;
    let mut ps = Vec::new();
    // Float values cross calls of compiled BASIC only (by address); ASM
    // bodies, contracts and other languages' functions would need the
    // 5-byte AEDCB convention.
    let float_abi = define && !asm;
    for p in params {
        let mut rec = None;
        let mut byref = p.byref;
        let ty = match p.ty {
            Some(t @ (TypeName::Record(_) | TypeName::RecPtr(_))) => {
                let r = cx.resolve(t, p.loc);
                rec = r.and_then(|r| r.1);
                // A record is passed by address (always ByRef).
                if rec.is_some_and(|r| !r.ptr) {
                    byref = true;
                }
                Some(T::U16)
            }
            Some(t) => of_typename(t),
            None => {
                if cx.opts.strict {
                    cx.err(p.loc, format!("parameter {} has no type (--strict)", p.name));
                }
                Some(T::Float)
            }
        };
        if ty == Some(T::Float) && !p.byref && !float_abi {
            unsupported.get_or_insert(("float", format!("Float parameter {} of an ASM, CONTRACT or external routine", p.name)));
        }
        if p.array && (contract.is_some() || asm) {
            unsupported.get_or_insert(("array param", format!("array parameter {} of an ASM or CONTRACT routine", p.name)));
        }
        // Optional parameters are filled at the call (also ByRef ones,
        // whose default must then be a variable, as in zxbc, and those of
        // CONTRACT routines).
        if p.optional && p.default.is_none() {
            unsupported.get_or_insert(("optional", format!("optional parameter {} without a value", p.name)));
        }
        if !p.optional && params.iter().take_while(|q| q.name != p.name).any(|q| q.optional) {
            cx.err(p.loc, format!("parameter {} follows an optional one: optional parameters (= value) come last", p.name));
        }
        ps.push(PInfo { name: p.name.clone(), ty, byref: byref || p.array, rec, default: p.default.clone(), array: p.array.then_some(0) });
    }
    let mut ret_rec = None;
    let ret_t = if is_function {
        match ret {
            Some(t @ TypeName::RecPtr(_)) => {
                ret_rec = cx.resolve(t, loc).and_then(|r| r.1);
                Some(T::U16)
            }
            Some(TypeName::Record(i)) => {
                let n = crate::ast::type_ident(i);
                cx.err(loc, format!("FUNCTION {name} returns a whole {n}: return its address instead (AS {n} PTR)"));
                Some(T::U16)
            }
            Some(t) => of_typename(t),
            None if dollar => Some(T::Str),
            None => {
                if cx.opts.strict {
                    cx.err(loc, format!("FUNCTION {name} has no type (--strict)"));
                }
                Some(T::Float)
            }
        }
    } else {
        None
    };
    if ret_t == Some(T::Float) && !float_abi {
        unsupported.get_or_insert(("float", format!("the Float result of {name} (an ASM, CONTRACT or external routine)")));
    }
    if contract.is_some() && !define {
        cx.ext(loc, "contract");
    }
    let parsed = match contract {
        Some(text) => match zxc_contract::parse_one(text) {
            Ok(c) => Some(c),
            Err(e) => {
                cx.err(loc, format!("CONTRACT of {name}: {e}"));
                None
            }
        },
        None => None,
    };
    if let Some(prev) = cx.funcs.get_mut(&key) {
        if define {
            if prev.defined {
                let l = loc;
                cx.err(l, format!("{name} is defined twice"));
                return;
            }
            prev.defined = true;
            prev.asm_only = asm;
            prev.unsupported = unsupported;
            prev.conv = conv;
            prev.loc = loc;
            prev.unit = cx.unit;
        }
        return;
    }
    let ir = if key == "main" { "main.basic".to_string() } else { name.to_string() };
    cx.funcs.insert(
        key,
        FnInfo {
            ir,
            params: ps,
            ret: ret_t,
            ret_rec,
            is_function,
            conv,
            contract: parsed,
            asm_only: asm,
            unsupported,
            loc,
            unit: cx.unit,
            defined: define,
        },
    );
}

/// Variables of a scope (the main program's globals or a SUB's locals).
#[derive(Default)]
struct Scope {
    vars: HashMap<String, Var>,
    /// Declaration order (name, var, declaring loc).
    order: Vec<(String, Loc)>,
    consts: HashMap<String, KVal>,
}

/// Declare the DIMs and implicit variables of statements, in order.
fn declare_vars(cx: &mut Cx, stmts: &[Stmt], scope: &mut Scope, global: bool) {
    for s in stmts {
        match s {
            Stmt::TypeDecl(n, fields, l) => {
                if global {
                    layout_rec(cx, scope, n, fields, *l);
                } else {
                    cx.err(*l, format!("TYPE {n} must be declared outside SUBs and FUNCTIONs"));
                }
            }
            Stmt::Dim(d, l) => dim_decl(cx, d, *l, scope, global),
            Stmt::Const(name, ty, e, l) => {
                let key = cx.key(name);
                let v = {
                    let tc = TypeCx { cx, scope: Some(scope), global };
                    tc.konst(e)
                };
                match v {
                    Some(KVal::N(n)) => {
                        let n = match ty.and_then(of_typename) {
                            Some(T::Str) => {
                                cx.err(*l, "a String constant needs a string value");
                                n
                            }
                            Some(t) => Num::I(t.wrap(n.int())),
                            None => n,
                        };
                        if global { cx.consts.insert(key, KVal::N(n)) } else { scope.consts.insert(key, KVal::N(n)) };
                    }
                    Some(KVal::S(b)) => {
                        if global { cx.consts.insert(key, KVal::S(b)) } else { scope.consts.insert(key, KVal::S(b)) };
                    }
                    None => cx.err(*l, format!("CONST {name} needs a constant value")),
                }
            }
            Stmt::Let(lv, e, l) if lv.args.is_empty() => {
                let key = cx.key(&lv.name);
                if lookup_var(cx, scope, &key, global).is_some() || cx.consts.contains_key(&key) || scope.consts.contains_key(&key) {
                    continue;
                }
                if cx.funcs.contains_key(&key) {
                    continue;
                }
                // A Kit variable of a module not selected: reported where it
                // is assigned, not made a fresh variable.
                if cx.hint(&cx.hints.absent, &lv.name).is_some() {
                    continue;
                }
                if cx.opts.explicit {
                    cx.err(*l, format!("variable {} is not declared (--explicit: use DIM)", lv.name));
                    continue;
                }
                let t = {
                    let tc = TypeCx { cx, scope: Some(scope), global };
                    tc.ty(e)
                };
                implicit(cx, scope, &lv.name, t.unwrap_or(T::Float), *l, global);
            }
            Stmt::For { var, from, to, step, body, .. } => {
                let key = cx.key(&var.name);
                if lookup_var(cx, scope, &key, global).is_none() && !cx.opts.explicit {
                    let t = {
                        let tc = TypeCx { cx, scope: Some(scope), global };
                        let mut t = tc.ty(from);
                        for e in std::iter::once(to).chain(step.as_ref()) {
                            t = match (t, tc.ty(e)) {
                                (Some(a), Some(b)) if a != T::Str && b != T::Str => Some(common(a, b)),
                                _ => None,
                            };
                        }
                        t
                    };
                    implicit(cx, scope, &var.name, t.unwrap_or(T::Float), var.loc, global);
                } else if lookup_var(cx, scope, &key, global).is_none() {
                    cx.err(var.loc, format!("variable {} is not declared (--explicit: use DIM)", var.name));
                }
                declare_vars(cx, body, scope, global);
            }
            Stmt::If(arms, els, _) => {
                for (_, b) in arms {
                    declare_vars(cx, b, scope, global);
                }
                if let Some(b) = els {
                    declare_vars(cx, b, scope, global);
                }
            }
            Stmt::While(_, b, _) | Stmt::Do { body: b, .. } => declare_vars(cx, b, scope, global),
            // The options from here on (array_base: DIM's lower bound).
            Stmt::Pragma(n, v, l) => pragma(cx, n, v, *l, false),
            _ => {}
        }
    }
}

fn lookup_var<'s>(cx: &'s Cx, scope: &'s Scope, key: &str, global: bool) -> Option<&'s Var> {
    if global { cx.globals.get(key) } else { scope.vars.get(key).or_else(|| cx.globals.get(key)) }
}

fn implicit(cx: &mut Cx, scope: &mut Scope, name: &str, t: T, l: Loc, global: bool) {
    let key = cx.key(name);
    let var = Var { ty: t, store: Store::Global(String::new()), dims: None, rec: None, desc: None };
    add_var(cx, scope, &key, name, var, l, global, None);
}

/// Add a declared variable: a global (with storage) or a local (storage
/// is made by the function lowering).
#[allow(clippy::too_many_arguments)]
fn add_var(cx: &mut Cx, scope: &mut Scope, key: &str, name: &str, mut var: Var, l: Loc, global: bool, init: Option<Vec<IInit>>) {
    if global {
        if cx.globals.contains_key(key) {
            cx.err(l, format!("{name} is declared twice"));
            return;
        }
        if matches!(var.store, Store::Global(_)) {
            let ir = if cx.m.globals.iter().any(|g| g.name == name) || cx.funcs.contains_key(key) {
                cx.tmp_k += 1;
                format!("{name}.{}", cx.tmp_k)
            } else {
                name.to_string()
            };
            let dbg = cx.dbg_var_type(&var);
            let loc = cx.loc(l);
            let size = cx.storage(&var).clamp(0, 0xFFFF) as u16;
            cx.m.globals.push(Global {
                name: ir.clone(),
                symbol: format!("_{name}"),
                size,
                align: 1,
                init,
                konst: false,
                volatile: false,
                internal: false,
                dbg: Some((dbg, loc)),
                external: false,
            });
            var.store = Store::Global(ir);
        }
        cx.globals.insert(key.to_string(), var);
    } else {
        if scope.vars.contains_key(key) {
            cx.err(l, format!("{name} is declared twice"));
            return;
        }
        scope.vars.insert(key.to_string(), var);
        scope.order.push((name.to_string(), l));
    }
}

fn dim_decl(cx: &mut Cx, d: &Dim, l: Loc, scope: &mut Scope, global: bool) {
    let mut rec = None;
    let t = match d.ty {
        Some(t) => match cx.resolve(t, l) {
            Some((t, r)) => {
                rec = r;
                if let Some(r) = r
                    && !r.ptr
                    && !cx.recs[r.id].done
                {
                    let n = cx.recs[r.id].name.clone();
                    cx.err(l, format!("TYPE {n} is used before its END TYPE"));
                }
                t
            }
            None => T::U8,
        },
        None => {
            if cx.opts.strict {
                cx.err(l, "DIM without a type (--strict)");
            }
            // The type of the initial value, else Float.
            let it = match &d.init {
                Some(Init::Expr(e)) => {
                    let tc = TypeCx { cx, scope: Some(scope), global };
                    tc.ty(e)
                }
                _ => None,
            };
            it.unwrap_or(T::Float)
        }
    };
    for v in &d.vars {
        let key = cx.key(&v.name);
        let mut desc = None;
        let dims = match &v.bounds {
            None => None,
            Some(bs) => {
                let mut dims = Vec::new();
                for (lo, hi) in bs {
                    let tc = TypeCx { cx, scope: Some(scope), global };
                    let lo_v = match lo {
                        Some(e) => tc.konst_int(e),
                        None => Some(cx.opts.array_base as i64),
                    };
                    let tc = TypeCx { cx, scope: Some(scope), global };
                    let hi_v = tc.konst_int(hi);
                    match (lo_v, hi_v) {
                        (Some(a), Some(b)) if b >= a => dims.push((a, b)),
                        (Some(_), Some(_)) => cx.err(v.loc, format!("array {}: the upper bound is below the lower bound", v.name)),
                        // Bounds known at run time: a dynamic array (a
                        // descriptor; the elements on the heap, made when
                        // the DIM runs).
                        _ => desc = Some(bs.len() as u8),
                    }
                }
                if d.dynamic {
                    desc = Some(bs.len() as u8);
                }
                if desc.is_some() {
                    if bs.len() > DESC_DIMS_MAX as usize {
                        cx.err(v.loc, format!("array {}: a dynamic array has at most {DESC_DIMS_MAX} dimensions", v.name));
                    }
                    if d.at.is_some() || d.init.is_some() {
                        cx.err(v.loc, format!("array {}: its bounds are known only at run time, so it has no AT or initial values", v.name));
                    }
                    cx.ext(v.loc, "dynamic array");
                    None
                } else {
                    Some(dims)
                }
            }
        };
        let mut store = Store::Global(String::new());
        if let Some(at) = &d.at {
            let tc = TypeCx { cx, scope: Some(scope), global };
            match tc.konst_int(at) {
                Some(a) => store = Store::Addr(a & 0xFFFF),
                None => match at_global(cx, at) {
                    Some((g, k)) => store = Store::GlobalOff(g, k),
                    None => cx.err(l, "AT needs a constant address or @variable"),
                },
            }
        }
        let var = Var { ty: t, store, dims: dims.clone(), rec, desc };
        // Static initial values (globals with constant initialisers).
        let mut init = None;
        if global
            && desc.is_none()
            && let Some(i) = &d.init
            && matches!(var.store, Store::Global(_))
        {
            init = static_init(cx, scope, &var, i);
            if init.is_none() && dims.is_some() {
                cx.err(l, "array initialisers must be constant");
            }
        }
        add_var(cx, scope, &key, &v.name, var, v.loc, global, init);
    }
}

/// `AT @name [+ k]`.
fn at_global(cx: &Cx, e: &Expr) -> Option<(String, i32)> {
    match e {
        Expr::AddrOf(inner, _) => match &**inner {
            Expr::Name(n, _) => match cx.globals.get(&cx.key(n))?.store.clone() {
                Store::Global(g) => Some((g, 0)),
                Store::GlobalOff(g, k) => Some((g, k)),
                _ => None,
            },
            _ => None,
        },
        Expr::Binary(op @ (BinOp::Add | BinOp::Sub), a, b, _) => {
            let (g, k) = at_global(cx, a)?;
            let n = match &**b {
                Expr::Int(v, _) => *v as i32,
                _ => return None,
            };
            Some((g, if *op == BinOp::Add { k + n } else { k - n }))
        }
        _ => None,
    }
}

/// Constant initial bytes of a global.
fn static_init(cx: &mut Cx, scope: &Scope, var: &Var, init: &Init) -> Option<Vec<IInit>> {
    let mut vals = Vec::new();
    fn flat(i: &Init, out: &mut Vec<Expr>) {
        match i {
            Init::Expr(e) => out.push(e.clone()),
            Init::List(v, _) => v.iter().for_each(|x| flat(x, out)),
        }
    }
    if let Some(r) = var.rec.filter(|r| !r.ptr) {
        return Some(record_init(cx, scope, var, r.id, init));
    }
    flat(init, &mut vals);
    if var.ty == T::Str {
        return None;
    }
    if var.dims.is_none() && vals.len() != 1 {
        return None;
    }
    let n = var.count();
    if var.dims.is_some() && vals.len() as i64 != n {
        let l = match init {
            Init::List(_, l) => *l,
            Init::Expr(e) => e.loc(),
        };
        cx.err(l, format!("the initialiser has {} values for {n} elements", vals.len()));
        return Some(vec![IInit::Zero((n * var.ty.size() as i64) as u16)]);
    }
    let mut bytes = Vec::new();
    for e in &vals {
        let tc = TypeCx { cx, scope: Some(scope), global: true };
        let n = match tc.konst(e) {
            Some(KVal::N(n)) => n,
            _ => return None,
        };
        if var.ty == T::Float {
            match float_bytes(n.f()) {
                Some(b) => bytes.extend_from_slice(&b),
                None => {
                    cx.err(e.loc(), "number too big for a Float");
                    bytes.extend_from_slice(&[0; 5]);
                }
            }
            continue;
        }
        let v = match var.ty {
            T::Fixed => fixed_bits(n.f()),
            t => t.wrap(n.floor()),
        };
        for k in 0..var.ty.size() {
            bytes.push((v >> (8 * k)) as u8);
        }
    }
    Some(vec![IInit::Bytes(bytes)])
}

/// The initial value of a TYPE variable or array (a zxc extension, like
/// TYPE itself in zxbc 1.19): `=> {f1, f2, ...}` gives a record's fields
/// in their order, `=> {{...}, {...}}` an array's records; a field that is
/// a record or an array takes a list of its own. Trailing fields may be
/// left out (zero, as C's initialisers; so `{KIT_SFX_END}` ends a list).
/// (kit.bas spells a Kit record's padding as `_padN` fields: they count.)
/// Address fields (a PTR, or a UInteger) take a constant or `@name [+ k]`.
fn record_init(cx: &mut Cx, scope: &Scope, var: &Var, id: usize, init: &Init) -> Vec<IInit> {
    let size = cx.recs[id].size as usize;
    let n = var.count().max(0) as usize;
    let mut bytes = vec![0u8; size * n];
    let mut addrs: Vec<(usize, String, i32)> = Vec::new();
    let at = |i: &Init| match i {
        Init::List(_, l) => *l,
        Init::Expr(e) => e.loc(),
    };
    let elems: Vec<&Init> = match (var.dims.is_some(), init) {
        (true, Init::List(v, _)) => v.iter().collect(),
        (false, Init::List(..)) => vec![init],
        _ => {
            let name = cx.recs[id].name.clone();
            cx.err(at(init), format!("a {name}'s initial value is the list of its fields: => {{...}}"));
            return vec![IInit::Zero((size * n) as u16)];
        }
    };
    if elems.len() > n {
        cx.err(at(init), format!("the initialiser has {} records for {n} elements", elems.len()));
        return vec![IInit::Zero((size * n) as u16)];
    }
    struct W<'a> {
        bytes: &'a mut Vec<u8>,
        addrs: &'a mut Vec<(usize, String, i32)>,
    }
    fn fill(cx: &mut Cx, scope: &Scope, w: &mut W, id: usize, base: usize, i: &Init) {
        let rec = cx.recs[id].clone();
        let Init::List(vals, l) = i else {
            cx.err(i_loc(i), format!("a {} is a list of its fields: {{...}}", rec.name));
            return;
        };
        if vals.len() > rec.fields.len() {
            cx.err(*l, format!("{} values for the {} fields of {}", vals.len(), rec.fields.len(), rec.name));
            return;
        }
        for (f, v) in rec.fields.iter().zip(vals) {
            let off = base + f.off as usize;
            let count = f.dims.as_ref().map_or(1, |d| d.iter().map(|(lo, hi)| (hi - lo + 1).max(0) as usize).product());
            let fsize = match f.ty {
                FT::S(t) => t.size() as usize,
                FT::Ptr(_) => 2,
                FT::Rec(r) => cx.recs[r].size as usize,
            };
            let items: Vec<&Init> = match (f.dims.is_some(), v) {
                (true, Init::List(xs, l)) => {
                    if xs.len() > count {
                        cx.err(*l, format!("{} values for the {count} elements of {}", xs.len(), f.name));
                        continue;
                    }
                    xs.iter().collect()
                }
                (true, _) => {
                    cx.err(i_loc(v), format!("{} is an array: give its values as a list {{...}}", f.name));
                    continue;
                }
                (false, _) => vec![v],
            };
            for (k, item) in items.into_iter().enumerate() {
                let o = off + k * fsize;
                match f.ty {
                    FT::Rec(r) => fill(cx, scope, w, r, o, item),
                    FT::S(T::Str) => cx.err(i_loc(item), format!("{} is a String: a record's String fields start empty", f.name)),
                    ft => {
                        let Init::Expr(e) = item else {
                            cx.err(i_loc(item), format!("{} is one value, not a list", f.name));
                            continue;
                        };
                        let t = match ft {
                            FT::S(t) => t,
                            _ => T::U16,
                        };
                        if t == T::U16 && let Some((g, k)) = at_global(cx, e) {
                            w.addrs.push((o, g, k));
                            continue;
                        }
                        let tc = TypeCx { cx, scope: Some(scope), global: true };
                        let Some(KVal::N(n)) = tc.konst(e) else {
                            cx.err(e.loc(), format!("{}: a record's initial values must be constant", f.name));
                            continue;
                        };
                        let b: Vec<u8> = match t {
                            T::Float => float_bytes(n.f()).map_or(vec![0; 5], |b| b.to_vec()),
                            T::Fixed => (0..4).map(|k| (fixed_bits(n.f()) >> (8 * k)) as u8).collect(),
                            t => (0..t.size()).map(|k| (t.wrap(n.floor()) >> (8 * k)) as u8).collect(),
                        };
                        w.bytes[o..o + b.len()].copy_from_slice(&b);
                    }
                }
            }
        }
    }
    fn i_loc(i: &Init) -> Loc {
        match i {
            Init::List(_, l) => *l,
            Init::Expr(e) => e.loc(),
        }
    }
    let mut w = W { bytes: &mut bytes, addrs: &mut addrs };
    for (k, e) in elems.into_iter().enumerate() {
        fill(cx, scope, &mut w, id, k * size, e);
    }
    // Bytes, with the addresses in their places.
    addrs.sort_by_key(|a| a.0);
    let mut out = Vec::new();
    let mut pos = 0;
    for (o, g, k) in addrs {
        if o > pos {
            out.push(IInit::Bytes(bytes[pos..o].to_vec()));
        }
        out.push(IInit::Addr(g, k));
        pos = o + 2;
    }
    if pos < bytes.len() {
        out.push(IInit::Bytes(bytes[pos..].to_vec()));
    }
    out
}

// ---------------------------------------------------------------- static typing

/// Typing without code: constants and expression types.
struct TypeCx<'a> {
    cx: &'a Cx,
    scope: Option<&'a Scope>,
    global: bool,
}

impl TypeCx<'_> {
    /// The TYPE of record expression `e` (a record or a PTR to one).
    fn rec_of(&self, e: &Expr) -> Option<usize> {
        match e {
            Expr::Name(n, _) | Expr::Index(n, _, _) => {
                if let Some(v) = self.var(n) {
                    return v.rec.map(|r| r.id);
                }
                self.cx.funcs.get(&self.cx.key(n))?.ret_rec.map(|r| r.id)
            }
            Expr::Field(..) => match self.field_ft(e)? {
                FT::Rec(i) | FT::Ptr(i) => Some(i),
                FT::S(_) => None,
            },
            _ => None,
        }
    }

    /// The type of field expression `e`.
    fn field_ft(&self, e: &Expr) -> Option<FT> {
        let Expr::Field(b, f, _, _) = e else { return None };
        let id = self.rec_of(b)?;
        let k = self.cx.key(f);
        self.cx.recs[id].fields.iter().find(|x| self.cx.key(&x.name) == k).map(|x| x.ty)
    }

    fn var(&self, name: &str) -> Option<&Var> {
        let k = self.cx.key(name);
        if !self.global
            && let Some(s) = self.scope
            && let Some(v) = s.vars.get(&k)
        {
            return Some(v);
        }
        self.cx.globals.get(&k)
    }

    fn konst_of_name(&self, name: &str) -> Option<KVal> {
        let k = self.cx.key(name);
        if let Some(s) = self.scope
            && let Some(v) = s.consts.get(&k)
        {
            return Some(v.clone());
        }
        if self.var(name).is_some() {
            return None;
        }
        self.cx.consts.get(&k).cloned()
    }

    fn konst_int(&self, e: &Expr) -> Option<i64> {
        match self.konst(e)? {
            KVal::N(n) => Some(n.int()),
            KVal::S(_) => None,
        }
    }

    fn konst(&self, e: &Expr) -> Option<KVal> {
        Some(match e {
            Expr::Int(v, _) => KVal::N(Num::I(*v)),
            Expr::Float(v, _) => KVal::N(Num::F(*v)),
            Expr::Str(s, _) => KVal::S(s.clone()),
            Expr::Name(n, _) => {
                if self.var(n).is_none() && n.eq_ignore_ascii_case("PI") {
                    return Some(KVal::N(Num::P(std::f64::consts::PI)));
                }
                self.konst_of_name(n)?
            }
            Expr::Unary(op, a, _) => match (op, self.konst(a)?) {
                (UnOp::Neg, KVal::N(Num::I(v))) => KVal::N(Num::I(v.wrapping_neg())),
                (UnOp::Neg, KVal::N(Num::F(v))) => KVal::N(Num::F(-v)),
                (UnOp::Neg, KVal::N(Num::P(v))) => KVal::N(Num::F(-v)),
                (UnOp::Plus, x) => x,
                (UnOp::Not, KVal::N(n)) => KVal::N(Num::I((!n.truthy()) as i64)),
                (UnOp::BNot, KVal::N(n)) => KVal::N(Num::I(!n.int())),
                _ => return None,
            },
            Expr::Binary(op, a, b, _) => match (self.konst(a)?, self.konst(b)?) {
                (KVal::N(x), KVal::N(y)) => KVal::N(fold(*op, x, y).ok()?),
                (KVal::S(x), KVal::S(y)) => match op {
                    BinOp::Add => KVal::S([x, y].concat()),
                    BinOp::Eq => KVal::N(Num::I((x == y) as i64)),
                    BinOp::Ne => KVal::N(Num::I((x != y) as i64)),
                    BinOp::Lt => KVal::N(Num::I((x < y) as i64)),
                    BinOp::Le => KVal::N(Num::I((x <= y) as i64)),
                    BinOp::Gt => KVal::N(Num::I((x > y) as i64)),
                    BinOp::Ge => KVal::N(Num::I((x >= y) as i64)),
                    _ => return None,
                },
                _ => return None,
            },
            // LBOUND/UBOUND of an array with constant bounds (dimension
            // 0: the number of dimensions).
            Expr::Index(n, args, _)
                if matches!(n.to_ascii_uppercase().as_str(), "LBOUND" | "UBOUND") && self.var(n).is_none() =>
            {
                let (Some(Arg::E(Expr::Name(a, _))), rest) = (args.first(), &args[1.min(args.len())..]) else { return None };
                let dims = self.var(a)?.dims.clone()?;
                let k = match rest {
                    [] => 1,
                    [Arg::E(e)] => match self.konst(e)? {
                        KVal::N(x) => x.int(),
                        KVal::S(_) => return None,
                    },
                    _ => return None,
                };
                let up = n.eq_ignore_ascii_case("UBOUND");
                KVal::N(Num::I(match k {
                    0 => dims.len() as i64,
                    k if k >= 1 && k as usize <= dims.len() => {
                        let (lo, hi) = dims[k as usize - 1];
                        if up { hi } else { lo }
                    }
                    _ => return None,
                }))
            }
            Expr::Index(n, args, _) if self.var(n).is_none() && !self.cx.funcs.contains_key(&self.cx.key(n)) => {
                let u = n.to_ascii_uppercase();
                let ks: Option<Vec<KVal>> =
                    args.iter().map(|a| if let Arg::E(e) = a { self.konst(e) } else { None }).collect();
                let ks = ks?;
                match (u.as_str(), ks.as_slice()) {
                    ("CHR", _) => {
                        let mut s = Vec::new();
                        for k in ks {
                            match k {
                                KVal::N(n) => s.push(n.int() as u8),
                                KVal::S(_) => return None,
                            }
                        }
                        KVal::S(s)
                    }
                    ("CODE", [KVal::S(s)]) => KVal::N(Num::I(s.first().copied().unwrap_or(0) as i64)),
                    // zxbc folds the maths of constants (in doubles).
                    (f, [KVal::N(n)]) if calc_literal(f).is_some() => {
                        let x = n.f();
                        let r = match f {
                            "SIN" => x.sin(),
                            "COS" => x.cos(),
                            "TAN" => x.tan(),
                            "ASN" => x.asin(),
                            "ACS" => x.acos(),
                            "ATN" => x.atan(),
                            "LN" => x.ln(),
                            "EXP" => x.exp(),
                            _ => x.sqrt(),
                        };
                        if !r.is_finite() || float_bytes(r).is_none() {
                            return None;
                        }
                        KVal::N(Num::P(r))
                    }
                    ("VAL", [KVal::S(s)]) => {
                        let t = std::str::from_utf8(s).ok()?.trim();
                        if t.is_empty() || !t.bytes().all(|c| c.is_ascii_digit() || b".eE+-".contains(&c)) {
                            return None;
                        }
                        KVal::N(Num::P(t.parse::<f64>().ok()?))
                    }
                    ("INT", [KVal::N(n)]) => KVal::N(Num::I(n.floor())),
                    ("SGN", [KVal::N(n)]) => KVal::N(Num::I(if n.f() > 0.0 { 1 } else if n.f() < 0.0 { -1 } else { 0 })),
                    // ABS makes a new number, like an operator (`fold`):
                    // zxbc's ABS(PI) and ABS(SIN(200)) are Fixed.
                    ("ABS", [KVal::N(n)]) => KVal::N(match *n {
                        Num::I(v) => Num::I(v.wrapping_abs()),
                        Num::F(v) | Num::P(v) => Num::F(v.abs()),
                    }),
                    ("LEN", [KVal::S(s)]) => KVal::N(Num::I(s.len() as i64)),
                    ("STR", [KVal::N(Num::I(v))]) => KVal::S(v.to_string().into_bytes()),
                    _ => return None,
                }
            }
            Expr::Cast(t, a, _) => match (of_typename(*t), self.konst(a)?) {
                (Some(T::Float), KVal::N(n)) => KVal::N(Num::P(n.f())),
                (Some(T::Fixed), KVal::N(n)) => KVal::N(Num::F(fixed_bits(n.f()) as f64 / 65536.0)),
                (Some(t), KVal::N(n)) if t != T::Str => KVal::N(Num::I(t.wrap(n.int()))),
                _ => return None,
            },
            _ => return None,
        })
    }

    /// The static type (`None`: Float or unknown).
    /// zxbc's `0 <= c` and `0 > c` where `c` is an equality of 16- or
    /// 32-bit operands give `c` and `NOT c` (it is not the order of a 0/1
    /// byte against 0; found by the differential test, seed 1143):
    /// `Some(negate, c)`. `+ 0`, `- 0` and `* 1` around `c` fold away
    /// first, as in zxbc; byte equalities and the other comparisons are
    /// ordinary.
    fn zero_vs_wide_eq<'e>(&self, op: BinOp, a: &Expr, b: &'e Expr) -> Option<(bool, &'e Expr)> {
        let neg = match op {
            BinOp::Le => false,
            BinOp::Gt => true,
            _ => return None,
        };
        if !matches!(self.konst(a)?, KVal::N(Num::I(0))) {
            return None;
        }
        let is = |e: &Expr, k: i64| matches!(self.konst(e), Some(KVal::N(Num::I(v))) if v == k);
        let mut c = b;
        loop {
            c = match c {
                Expr::Binary(BinOp::Add | BinOp::Sub, x, y, _) if is(y, 0) => x,
                Expr::Binary(BinOp::Add, x, y, _) if is(x, 0) => y,
                Expr::Binary(BinOp::Mul, x, y, _) if is(y, 1) => x,
                Expr::Binary(BinOp::Mul, x, y, _) if is(x, 1) => y,
                _ => break,
            };
        }
        let Expr::Binary(BinOp::Eq, x, y, _) = c else { return None };
        let (tx, ty) = (self.ty(x)?, self.ty(y)?);
        if !tx.is_int() || !ty.is_int() || common(tx, ty).size() < 2 {
            return None;
        }
        Some((neg, c))
    }

    fn ty(&self, e: &Expr) -> Option<T> {
        // INT is a Long, also of a constant (zxbc; `konst` still folds it
        // for constant contexts).
        if let Expr::Index(f, args, _) = e
            && f.eq_ignore_ascii_case("INT")
            && self.var(f).is_none()
            && let [Arg::E(a)] = args.as_slice()
            && !is_rnd_scaled(a)
        {
            return Some(T::I32);
        }
        if let Some(k) = self.konst(e) {
            return match k {
                KVal::N(n) => Some(const_type(n)),
                KVal::S(_) => Some(T::Str),
            };
        }
        match e {
            Expr::Int(..) | Expr::Str(..) => None,
            Expr::Field(..) => match self.field_ft(e)? {
                FT::S(t) => Some(t),
                FT::Ptr(_) => Some(T::U16),
                FT::Rec(_) => None,
            },
            Expr::Name(n, _) => {
                if let Some(v) = self.var(n) {
                    return Some(v.ty);
                }
                if let Some(f) = self.cx.funcs.get(&self.cx.key(n)) {
                    return f.ret;
                }
                builtin_type(n, &[])
            }
            Expr::Index(n, args, _) => {
                if let Some(v) = self.var(n) {
                    return Some(v.ty);
                }
                if let Some(f) = self.cx.funcs.get(&self.cx.key(n)) {
                    return f.ret;
                }
                let u = n.to_ascii_uppercase();
                if u == "PEEK"
                    && let Some(Arg::E(Expr::Name(t, _))) = args.first()
                    && let Some(tn) = t.strip_prefix('\u{0}')
                {
                    return crate::parse::type_from_str(tn).and_then(of_typename);
                }
                if matches!(u.as_str(), "INT" | "ABS")
                    && let Some(Arg::E(a)) = args.first()
                {
                    if is_rnd_scaled(a) {
                        return self.ty_rnd_scale(a);
                    }
                    let t = self.ty(a)?;
                    // INT is a Long (zxbc: also of an integer, so
                    // `-INT(b)` of a UByte 150 is -150).
                    return Some(if u == "INT" { T::I32 } else { t });
                }
                if u == "CAST"
                    && let Some(Arg::E(Expr::Name(t, _))) = args.first()
                    && let Some(tn) = t.strip_prefix('\u{0}')
                {
                    return crate::parse::type_from_str(tn).and_then(of_typename);
                }
                if u == "SGN" {
                    return Some(T::I8);
                }
                builtin_type(n, args)
            }
            Expr::Slice(..) => Some(T::Str),
            Expr::Unary(op, a, _) => {
                let t = self.ty(a)?;
                Some(match op {
                    UnOp::Neg if !t.is_int() => t,
                    UnOp::Neg => T::of_size(t.size(), true),
                    UnOp::BNot if !t.is_int() => T::I32,
                    UnOp::Plus | UnOp::BNot => t,
                    UnOp::Not => T::U8,
                })
            }
            Expr::Binary(op, a, b, _) => {
                if *op == BinOp::Mul && (is_rnd(a) || is_rnd(b)) {
                    return self.ty_rnd_scale(e);
                }
                let ta = self.ty(a)?;
                let tb = self.ty(b)?;
                Some(match op {
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or | BinOp::Xor => {
                        T::U8
                    }
                    BinOp::Shl | BinOp::Shr if !ta.is_int() => T::I32,
                    BinOp::Shl | BinOp::Shr => ta,
                    BinOp::Pow => T::Float,
                    _ if ta == T::Str || tb == T::Str => T::Str,
                    BinOp::BAnd | BinOp::BOr | BinOp::BXor if !ta.is_int() || !tb.is_int() => T::I32,
                    _ => common(ta, tb),
                })
            }
            Expr::AddrOf(..) => Some(T::U16),
            Expr::Cast(t, ..) => of_typename(*t),
            Expr::Peek(t, ..) => t.map_or(Some(T::U8), of_typename),
            Expr::Float(..) => None,
        }
    }

    /// zxbc gathers the constants of a Fixed or Float sum or product one
    /// level down, folded as Python folds them: `(a * c1) * c2`,
    /// `c1 * (a * c2)` (either side) are `a * (c1 * c2)`, and
    /// `(a + c1) + (b + c2)` is `(a + b) + (c1 + c2)`; not `-` or `/`,
    /// not deeper (`((a * c1) * b) * c2` stays), not when an inner sum
    /// or product has another type (`(n * 3) * 0.1`, n an Integer). That
    /// changes the rounding, so zxc does the same (M7; `zxc differ
    /// --fuzz-float` seed 2028; basic_oracle `constants_gathered_*`).
    /// Integer sums and products are left alone (the same either way, but
    /// for zxbc's overflowed constants).
    fn regroup(&self, e: &Expr) -> Option<Expr> {
        let Expr::Binary(op @ (BinOp::Add | BinOp::Mul), a, b, l) = e else { return None };
        let t = self.ty(e)?;
        if !matches!(t, T::Fixed | T::Float) || self.konst(e).is_some() || is_rnd(a) || is_rnd(b) {
            return None;
        }
        let num = |x: &Expr| match self.konst(x) {
            Some(KVal::N(c)) => Some(c),
            _ => None,
        };
        // An operand `x op c` or `c op x` of the same type: (x, c).
        let split = |x: &Expr| -> Option<(Expr, Num)> {
            let Expr::Binary(o, p, q, _) = x else { return None };
            if o != op || self.ty(x) != Some(t) || is_rnd(p) || is_rnd(q) {
                return None;
            }
            match (num(p), num(q)) {
                (None, Some(c)) => Some(((**p).clone(), c)),
                (Some(c), None) => Some(((**q).clone(), c)),
                _ => None,
            }
        };
        let (rest, c1, c2) = match (split(a), split(b), num(a), num(b)) {
            (Some((x, c1)), Some((y, c2)), _, _) => (Expr::Binary(*op, Box::new(x), Box::new(y), *l), c1, c2),
            (Some((x, c1)), _, _, Some(c2)) => (x, c1, c2),
            (_, Some((x, c2)), Some(c1), _) => (x, c1, c2),
            _ => return None,
        };
        let c = fold(*op, c1, c2).ok()?;
        // (Beyond Fixed's range zxbc's choice is unknown: left as written.)
        if t == T::Fixed && c.f().abs() >= 32768.0 {
            return None;
        }
        let ce = match c {
            Num::I(v) => Expr::Int(v, *l),
            Num::F(v) | Num::P(v) => Expr::Float(v, *l),
        };
        let r = Expr::Binary(*op, Box::new(rest), Box::new(ce), *l);
        (self.ty(&r) == Some(t)).then_some(r)
    }

    fn ty_rnd_scale(&self, e: &Expr) -> Option<T> {
        match e {
            Expr::Binary(BinOp::Mul, a, b, _) => {
                let other = if is_rnd(a) { b } else { a };
                let t = self.ty(other)?;
                Some(T::of_size(t.size().max(2), t.signed()))
            }
            _ => None,
        }
    }
}

fn is_rnd(e: &Expr) -> bool {
    matches!(e, Expr::Name(n, _) if n.eq_ignore_ascii_case("RND"))
}

fn is_rnd_scaled(e: &Expr) -> bool {
    matches!(e, Expr::Binary(BinOp::Mul, a, b, _) if is_rnd(a) || is_rnd(b))
}

/// Result types of the built-in functions (case-insensitive).
fn builtin_type(name: &str, _args: &[Arg]) -> Option<T> {
    Some(match name.to_ascii_uppercase().as_str() {
        "LEN" => T::U16,
        "CHR" | "STR" | "INKEY" | "SCREEN" => T::Str,
        "POINT" | "ATTR" => T::U8,
        "CODE" | "PEEK" | "IN" => T::U8,
        "USR" => T::U16,
        "SIN" | "COS" | "TAN" | "ASN" | "ACS" | "ATN" | "LN" | "EXP" | "SQR" | "VAL" | "PI" | "RND" => T::Float,
        "SGN" => T::I8,
        _ => return None,
    })
}

/// The ROM calculator's literal of a one-argument maths function.
fn calc_literal(name: &str) -> Option<i64> {
    Some(match name {
        "SIN" => 0x1F,
        "COS" => 0x20,
        "TAN" => 0x21,
        "ASN" => 0x22,
        "ACS" => 0x23,
        "ATN" => 0x24,
        "LN" => 0x25,
        "EXP" => 0x26,
        "SQR" => 0x28,
        _ => return None,
    })
}

// ---------------------------------------------------------------- functions

struct Fx<'c, 'f> {
    cx: &'c mut Cx,
    b: Builder<'f>,
    scope: Scope,
    /// Lowering the main program (variables are globals).
    global: bool,
    /// Strings made by the current statement, freed at its end.
    temps: Vec<Value>,
    /// Set by `rec_at`: the record was reached through a pointer (a PTR
    /// variable or field, a FUNCTION giving one).
    rec_via_ptr: bool,
    /// Set by `field_at`: the TYPE the field belongs to.
    field_rec: usize,
    loops: Vec<(LoopKind, BlockId, BlockId)>,
    labels: HashMap<String, (BlockId, bool, Loc)>,
    /// The function's exit block (parameter: the result).
    exit: Option<BlockId>,
    ret: Option<T>,
    gosub_ret: Option<BlockId>,
    gosub_points: Vec<BlockId>,
    /// GOSUB inside a SUB or FUNCTION (a zxc extension): the frame's own
    /// return stack and its depth (slots; RETURN with GOSUBs pending goes
    /// back to the last one, else leaves the SUB).
    gosub_local: Option<(SlotId, SlotId)>,
    /// String locals and ByVal parameters freed on return: (slot, count).
    owned: Vec<(SlotId, i64)>,
    /// Local dynamic arrays (freed when the SUB returns).
    dyn_owned: Vec<Var>,
    /// Labels GOTO/GOSUB jump to (keys).
    jumps: HashSet<String>,
    /// `@label` uses: (key, name, where).
    addr_labels: Vec<(String, String, Loc)>,
    /// Labels in detached code (keys).
    detached: HashSet<String>,
    name: String,
    /// Float temporaries: their storage (reused from statement to
    /// statement) and how many this statement uses.
    ftemps: Vec<FTemp>,
    ftemp_used: usize,
    /// A Float FUNCTION: the slot with the result's address (a hidden
    /// last parameter).
    fret: Option<SlotId>,
    /// The FOR counters running on integers here (Float demotion).
    demoted: Vec<Demoted>,
}

/// Where a Float temporary lives: a global in the main program, a frame
/// slot in a SUB or FUNCTION (they may recurse).
#[derive(Clone, Debug)]
enum FTemp {
    Global(String),
    Slot(SlotId),
}

fn conv_of(c: Conv, body: &[Stmt]) -> CallConv {
    match c {
        Conv::Stdcall => CallConv::Stdcall,
        Conv::Fastcall => CallConv::Fastcall,
        // Boriel's default is STDCALL: ASM in the body may read the
        // arguments from the stack frame.
        Conv::Default if has_asm(body) => CallConv::Stdcall,
        Conv::Default => CallConv::Default,
    }
}

fn has_asm(body: &[Stmt]) -> bool {
    body.iter().any(|s| match s {
        Stmt::Asm(..) => true,
        Stmt::If(arms, els, _) => arms.iter().any(|(_, b)| has_asm(b)) || els.as_ref().is_some_and(|b| has_asm(b)),
        Stmt::For { body, .. } | Stmt::While(_, body, _) | Stmt::Do { body, .. } => has_asm(body),
        _ => false,
    })
}

fn lower_function(cx: &mut Cx, fd: &FuncDef) -> Function {
    let start = cx.opt_state();
    let key = cx.key(&fd.name);
    let info = cx.funcs[&key].clone();
    // A Float parameter is the address of the value (the function copies
    // it); a Float result goes to the address in a hidden last parameter.
    let float_ret = info.ret == Some(T::Float) && info.unsupported.is_none();
    let ret_ir = info.ret.map(T::ir);
    let mut params_ir = Vec::new();
    for p in &info.params {
        params_ir.push(if p.byref { Ty::Ptr } else { p.ty.map_or(Ty::I32, T::ir) });
    }
    if float_ret {
        params_ir.push(Ty::Ptr);
    }
    let ret_sig = if float_ret { None } else if info.is_function { Some(ret_ir.unwrap_or(Ty::I32)) } else { None };
    let mut f = Function::new(&info.ir, &params_ir, ret_sig);
    f.symbol = format!("_{}", fd.name);
    f.loc = cx.loc(fd.loc);
    if let Some((k, what)) = &info.unsupported {
        let (k, what) = (*k, what.clone());
        cx.unsupported(fd.loc, k, Some(&what));
        let mut b = Builder::new(&mut f);
        let r = b.f.ret.map(|t| b.iconst(t, 0));
        b.ret(r);
        return f;
    }
    let conv = conv_of(fd.conv, &fd.body);
    f.attrs.conv = conv;
    if let Some(b) = cx.fn_banks.get(&cx.key(&fd.name)) {
        f.attrs.section = format!("bank{b}");
    }
    f.attrs.noinline = cx.fn_noinline.contains(&cx.key(&fd.name));
    f.attrs.cold = cx.fn_cold.contains(&cx.key(&fd.name));
    f.attrs.used = cx.fn_used.contains(&cx.key(&fd.name));
    let asm = info.asm_only;
    if asm && conv == CallConv::Fastcall {
        f.attrs.asm_pops = true;
    }
    // Debug type.
    let rt = info.ret.map(|t| cx.dbg_type(t));
    let pts: Vec<TypeId> = info.params.iter().map(|p| cx.dbg_type(p.ty.unwrap_or(T::I32))).collect();
    f.dbg_ty = Some(cx.m.add_type(DbgType::Function { ret: rt, params: pts }));
    // Parameters: where they live.
    let mut scope = Scope::default();
    let mut param_slots = Vec::new();
    for (k, p) in info.params.iter().enumerate() {
        let t = p.ty.unwrap_or(T::I32);
        let w = if p.byref { 2 } else { t.size() };
        let on_stack = match conv {
            CallConv::Stdcall => true,
            CallConv::Fastcall => k > 0,
            CallConv::Default => false,
        };
        // A Float's address on the stack; its value in a slot of its own.
        let fval = t == T::Float && !p.byref;
        let slot = if on_stack { f.add_param_slot(if fval { 2 } else { w.max(2) }, &p.name, k as u32) } else { f.add_slot(w, 1, &p.name) };
        param_slots.push((slot, on_stack));
        let own = if fval && on_stack { f.add_slot(5, 1, &p.name) } else { slot };
        let store = if p.byref { Store::Ref(slot) } else { Store::Slot(own) };
        let key = cx.key(&p.name);
        scope.vars.insert(key, Var { ty: t, store, dims: None, rec: p.rec, desc: p.array });
        scope.order.push((p.name.clone(), p.ty.map_or(fd.loc, |_| fd.loc)));
    }
    let nparams = info.params.len();
    let fret = float_ret.then(|| {
        let on_stack = conv != CallConv::Default;
        if on_stack { f.add_param_slot(2, "__fret", nparams as u32) } else { f.add_slot(2, 1, "__fret") }
    });
    declare_vars(cx, &fd.body, &mut scope, false);
    // Storage for the locals.
    let order = scope.order.clone();
    let mut dbg_vars = Vec::new();
    for (i, (name, l)) in order.iter().enumerate() {
        let key = cx.key(name);
        let mut v = scope.vars[&key].clone();
        if i >= nparams && matches!(&v.store, Store::Global(g) if g.is_empty()) {
            let size = cx.storage(&v).clamp(1, 0xFFFF) as u16;
            v.store = Store::Slot(f.add_slot(size, 1, name));
            scope.vars.insert(key.clone(), v.clone());
        }
        let ty = cx.dbg_var_type(&v);
        let ty = if i < nparams && info.params[i].byref { cx.m.add_type(DbgType::Pointer { to: Some(ty) }) } else { ty };
        let var = f.add_var(DbgVar { name: name.clone(), ty, scope: 0, line: l.line, param: (i < nparams).then_some(i as u32) });
        dbg_vars.push((var, v));
    }
    let b = Builder::new(&mut f);
    let mut fx = Fx {
        cx,
        b,
        scope,
        global: false,
        temps: Vec::new(),
        rec_via_ptr: false,
        field_rec: 0,
        loops: Vec::new(),
        labels: HashMap::new(),
        exit: None,
        ret: info.ret,
        gosub_ret: None,
        gosub_points: Vec::new(),
        gosub_local: None,
        owned: Vec::new(),
        dyn_owned: Vec::new(),
        name: fd.name.clone(),
        jumps: HashSet::new(),
        addr_labels: Vec::new(),
        detached: HashSet::new(),
        ftemps: Vec::new(),
        ftemp_used: 0,
        fret,
        demoted: Vec::new(),
    };
    // The body's pragmas again, from the function's start.
    fx.cx.set_opt_state(&start);
    jump_targets(fx.cx, &fd.body.iter().collect::<Vec<_>>(), &mut fx.jumps);
    fx.at(fd.loc);
    let entry = fx.b.params(BlockId(0));
    for (i, (var, v)) in dbg_vars.iter().enumerate() {
        let slot = match v.store {
            Store::Slot(s) | Store::Ref(s) => s,
            _ => continue,
        };
        fx.b.dbg_declare(*var, slot);
        if i < nparams {
            let (_, on_stack) = param_slots[i];
            if v.ty == T::Float && !info.params[i].byref {
                // The caller's value, copied into the parameter.
                let src = if on_stack {
                    let pp = fx.b.slot_addr(param_slots[i].0);
                    fx.b.load(Ty::Ptr, pp, false)
                } else {
                    entry[i]
                };
                let own = fx.b.slot_addr(slot);
                fx.fcopy(own, src);
            } else if !on_stack && !asm {
                let p = fx.b.slot_addr(slot);
                fx.b.store(p, entry[i], false);
            }
            if v.ty == T::Str && !info.params[i].byref && !asm {
                fx.owned.push((slot, 1));
            }
        } else if !asm {
            // Locals start at zero (strings empty).
            let p = fx.b.slot_addr(slot);
            let n = v.count();
            if v.desc.is_some() {
                // A dynamic array: not allocated until its DIM runs; freed
                // when the SUB returns.
                let z = fx.b.iconst(Ty::Ptr, 0);
                fx.b.store(p, z, false);
                fx.dyn_owned.push(v.clone());
            } else if v.dims.is_some() || v.ty.size() > 4 {
                let z = fx.b.iconst(Ty::I8, 0);
                let len = fx.b.iconst(Ty::I16, n * v.ty.size() as i64);
                fx.b.intrinsic(Intr::MemSet, vec![p, z, len]);
            } else {
                let z = fx.b.iconst(v.ty.ir(), 0);
                fx.b.store(p, z, false);
            }
            if v.ty == T::Str && v.desc.is_none() {
                fx.owned.push((slot, n));
            }
        }
    }
    if let Some(fr) = fx.fret
        && conv == CallConv::Default
    {
        let p = fx.b.slot_addr(fr);
        fx.b.store(p, entry[nparams], false);
    }
    if asm {
        // FASTCALL / STDCALL with an ASM body: the arguments are where the
        // convention puts them; the ASM leaves the result in A/HL/DEHL.
        let mut lines = Vec::new();
        for s in &fd.body {
            if let Stmt::Asm(ls, l) = s {
                lines.extend(fx.asm_lines(ls, *l));
            }
        }
        let r = fx.emit_asm(&lines, fx.b.f.ret);
        fx.at(fd.end_loc);
        fx.b.ret(r);
        drop(fx);
        return f;
    }
    let exit = fx.b.new_block(&fx.b.f.ret.into_iter().collect::<Vec<_>>());
    fx.exit = Some(exit);
    if fx.jumps.contains(GOSUB_MARK) {
        // GOSUB in a SUB: this activation's own return stack, empty.
        let stack = fx.b.f.add_slot(GOSUB_DEPTH, 1, "__gosub_stack");
        let sp = fx.b.f.add_slot(1, 1, "__gosub_sp");
        let p = fx.b.slot_addr(sp);
        let z = fx.b.iconst(Ty::I8, 0);
        fx.b.store(p, z, false);
        fx.gosub_local = Some((stack, sp));
    }
    fx.block(&fd.body);
    fx.at(fd.end_loc);
    if !fx.b.is_terminated() {
        fx.b.stmt();
        if fx.fret.is_some() {
            fx.ret_stmt(None, fd.end_loc);
        }
    }
    if !fx.b.is_terminated() {
        let args = match fx.b.f.ret {
            Some(Ty::Ptr) => vec![fx.b.iconst(Ty::Ptr, 0)],
            Some(t) => vec![fx.b.iconst(t, 0)],
            None => vec![],
        };
        fx.b.br(exit, args);
    }
    if let Some(gr) = fx.gosub_ret {
        // RETURN with a GOSUB pending: back after the last GOSUB.
        let end = fx.b.new_block(&[]);
        fx.gosub_dispatch(gr, end);
        fx.b.switch_to(end);
        fx.b.unreachable();
    }
    fx.b.switch_to(exit);
    let r = fx.b.params(exit).first().copied();
    let owned = fx.owned.clone();
    for (slot, n) in owned {
        fx.free_slot(slot, n);
    }
    for v in fx.dyn_owned.clone() {
        fx.erase(&v);
    }
    fx.b.ret(r);
    fx.finish();
    drop(fx);
    f
}

fn lower_main(cx: &mut Cx, stmts: &[&Stmt]) -> Function {
    let mut f = Function::new("main", &[], Some(Ty::I16));
    f.symbol = "_main".into();
    f.loc = stmts.first().map_or(Loc::NONE, |s| cx.loc(s.loc()));
    f.dbg_ty = Some(cx.m.add_type(DbgType::Function { ret: None, params: vec![] }));
    let b = Builder::new(&mut f);
    let mut fx = Fx {
        cx,
        b,
        scope: Scope::default(),
        global: true,
        temps: Vec::new(),
        rec_via_ptr: false,
        field_rec: 0,
        loops: Vec::new(),
        labels: HashMap::new(),
        exit: None,
        ret: None,
        gosub_ret: None,
        gosub_points: Vec::new(),
        gosub_local: None,
        owned: Vec::new(),
        dyn_owned: Vec::new(),
        name: "main".into(),
        jumps: HashSet::new(),
        addr_labels: Vec::new(),
        detached: HashSet::new(),
        ftemps: Vec::new(),
        ftemp_used: 0,
        fret: None,
        demoted: Vec::new(),
    };
    jump_targets(fx.cx, stmts, &mut fx.jumps);
    fx.stmt_list(stmts);
    if !fx.b.is_terminated() {
        let z = fx.b.iconst(Ty::I16, 0);
        fx.b.ret(Some(z));
    }
    // RETURN after GOSUB: back to the statement after the GOSUB.
    if let Some(gr) = fx.gosub_ret {
        let end = fx.b.new_block(&[]);
        fx.gosub_dispatch(gr, end);
        fx.b.switch_to(end);
        let z = fx.b.iconst(Ty::I16, 0);
        fx.b.ret(Some(z));
    }
    fx.finish();
    drop(fx);
    f
}

impl Fx<'_, '_> {
    fn at(&mut self, l: Loc) {
        self.b.loc = self.cx.loc(l);
    }

    fn tc(&self) -> TypeCx<'_> {
        TypeCx { cx: self.cx, scope: Some(&self.scope), global: self.global }
    }

    fn live(&mut self) {
        if self.b.is_terminated() {
            let nb = self.b.new_block(&[]);
            self.b.switch_to(nb);
        }
    }

    /// Labels used but not defined; terminators everywhere.
    fn finish(&mut self) {
        // `@label`: an assembler label at the start of the label's block
        // (detached code has its own).
        let owner = self.b.f.name.clone();
        let reach: HashSet<BlockId> = self.b.f.rpo().into_iter().collect();
        let mut placed = HashSet::new();
        for (key, n, l) in std::mem::take(&mut self.addr_labels) {
            if self.detached.contains(&key) {
                continue;
            }
            match self.labels.get(&key) {
                Some(&(b, true, _)) if reach.contains(&b) => {
                    if placed.insert(key.clone()) {
                        let blk = &mut self.b.f.blocks[b.0 as usize];
                        let at = blk.insts.first().map_or(blk.term_loc, |i| i.loc);
                        let text = format!("{} equ $\n", label_symbol(&owner, &key));
                        blk.insts.insert(0, Inst { res: None, op: Op::Asm(text), loc: at, scope: 0 });
                    }
                }
                Some(&(_, true, _)) => self.cx.err(
                    l,
                    format!("@{n}: no statement reaches label {n} (code after END, GOTO or RETURN): jump to it, or put only ASM after it"),
                ),
                _ => self.cx.err(l, format!("@{n}: not a variable, SUB, FUNCTION or label")),
            }
        }
        let labels: Vec<_> = self.labels.iter().map(|(n, v)| (n.clone(), *v)).collect();
        for (n, (_, def, l)) in labels {
            if !def {
                self.cx.err(l, format!("label {n} is not defined in {}", if self.global { "the main program".to_string() } else { self.name.clone() }));
            }
        }
        for i in 0..self.b.f.blocks.len() {
            self.b.switch_to(BlockId(i as u32));
            if !self.b.is_terminated() {
                self.b.unreachable();
            }
        }
    }

    /// The GOSUB return stack's base and depth addresses: globals in the
    /// main program, frame slots in a SUB.
    fn gosub_addrs(&mut self) -> (Value, Value) {
        if let Some((stack, sp)) = self.gosub_local {
            return (self.b.slot_addr(stack), self.b.slot_addr(sp));
        }
        let (stack, sp) = self.gosub_globals();
        (self.b.addr(&stack, 0), self.b.addr(&sp, 0))
    }

    /// At block `gr`: pop the last GOSUB's return point and go there
    /// (`end` when none matches).
    fn gosub_dispatch(&mut self, gr: BlockId, end: BlockId) {
        self.b.switch_to(gr);
        let (base, spa) = self.gosub_addrs();
        let n = self.b.load(Ty::I8, spa, false);
        let one = self.b.iconst(Ty::I8, 1);
        let n1 = self.b.bin(IBin::Sub, n, one);
        self.b.store(spa, n1, false);
        let off = self.b.resize(n1, Ty::I16, false);
        let p = self.b.ptradd(base, off);
        let k = self.b.load(Ty::I8, p, false);
        let points = self.gosub_points.clone();
        self.b.switch(k, points.iter().enumerate().map(|(i, b)| (i as i64, *b)).collect(), end);
    }

    /// Push GOSUB return point `back` (RETURN comes back there).
    fn gosub_push(&mut self, back: BlockId) {
        let k = match self.gosub_points.iter().position(|b| *b == back) {
            Some(k) => k as i64,
            None => {
                self.gosub_points.push(back);
                self.gosub_points.len() as i64 - 1
            }
        };
        let (base, spa) = self.gosub_addrs();
        let n = self.b.load(Ty::I8, spa, false);
        let off = self.b.resize(n, Ty::I16, false);
        let p = self.b.ptradd(base, off);
        let kv = self.b.iconst(Ty::I8, k);
        self.b.store(p, kv, false);
        let one = self.b.iconst(Ty::I8, 1);
        let n1 = self.b.bin(IBin::Add, n, one);
        self.b.store(spa, n1, false);
    }

    fn gosub_globals(&mut self) -> (String, String) {
        let (stack, sp) = ("__gosub_stack".to_string(), "__gosub_sp".to_string());
        if self.cx.m.global(&stack).is_none() {
            for (n, size) in [(&stack, 64u16), (&sp, 1)] {
                self.cx.m.globals.push(Global {
                    name: n.clone(),
                    symbol: format!("__zxc_{}", &n[2..]),
                    size,
                    align: 1,
                    init: None,
                    konst: false,
                    volatile: false,
                    internal: true,
                    dbg: None,
                    external: false,
                });
            }
        }
        (stack, sp)
    }

    fn call_rt(&mut self, name: &str, args: Vec<Value>) -> Option<Value> {
        let n = self.cx.rt(name);
        let ret = self.cx.m.extern_(&n).and_then(|e| e.ret);
        self.b.call(Callee::Direct(n), args, ret)
    }

    /// Free the strings of a slot (`n` handles).
    fn free_slot(&mut self, slot: SlotId, n: i64) {
        let base = self.b.slot_addr(slot);
        for k in 0..n.min(64) {
            let off = self.b.iconst(Ty::I16, k * 2);
            let p = self.b.ptradd(base, off);
            let h = self.b.load(Ty::Ptr, p, false);
            self.call_rt("__zxc_free", vec![h]);
        }
        if n > 64 {
            self.call_rt_free_array(base, n);
        }
    }

    fn call_rt_free_array(&mut self, base: Value, n: i64) {
        let k = self.b.iconst(Ty::I16, n);
        self.call_rt("__zxc_str_free_n", vec![base, k]);
    }

    /// Free this statement's strings (its Float temporaries are free
    /// again too).
    fn free_temps(&mut self) {
        self.ftemp_used = 0;
        for v in std::mem::take(&mut self.temps) {
            if !self.b.is_terminated() {
                self.call_rt("__zxc_free", vec![v]);
            }
        }
    }

    /// Inline assembler, a line at a time with its source line (so each
    /// takes a breakpoint and steps like a statement); the last piece has
    /// the result.
    fn emit_asm(&mut self, lines: &[(String, Loc)], ret: Option<Ty>) -> Option<Value> {
        let groups = asm_groups(lines);
        let n = groups.len();
        let mut r = None;
        for (i, (t, l)) in groups.into_iter().enumerate() {
            self.at(l);
            self.b.stmt();
            r = self.b.asm(&t, if i + 1 == n { ret } else { None });
        }
        r
    }

    fn asm_lines(&mut self, lines: &[(String, Loc)], l: Loc) -> Vec<(String, Loc)> {
        self.cx.asm_lines(lines, l)
    }

    // ------------------------------------------------------------ statements

    fn block(&mut self, stmts: &[Stmt]) {
        self.stmt_list(&stmts.iter().collect::<Vec<_>>());
    }

    /// Statements in order; labels and ASM blocks no statement reaches
    /// become detached code (`Cx::detach`).
    fn stmt_list(&mut self, stmts: &[&Stmt]) {
        let mut i = 0;
        while i < stmts.len() {
            if self.b.is_terminated() {
                let n = detached_run(self.cx, &stmts[i..], &self.jumps);
                if n > 0 {
                    for s in &stmts[i..i + n] {
                        if let Stmt::Label(l, _) = s {
                            self.detached.insert(self.cx.key(l));
                        }
                    }
                    let owner = self.b.f.name.clone();
                    self.cx.detach(&owner, &stmts[i..i + n]);
                    i += n;
                    continue;
                }
            }
            self.stmt(stmts[i]);
            i += 1;
        }
    }

    fn label_block(&mut self, n: &str, l: Loc) -> BlockId {
        let key = self.cx.key(n);
        if let Some(x) = self.labels.get(&key) {
            return x.0;
        }
        let b = self.b.new_block(&[]);
        self.labels.insert(key, (b, false, l));
        b
    }

    fn stmt(&mut self, s: &Stmt) {
        let l = s.loc();
        match s {
            Stmt::Label(n, _) => {
                let b = self.label_block(n, l);
                let key = self.cx.key(n);
                let e = self.labels.get_mut(&key).unwrap();
                if e.1 {
                    self.cx.err(l, format!("label {n} is defined twice"));
                }
                self.labels.get_mut(&key).unwrap().1 = true;
                if !self.b.is_terminated() {
                    self.b.br(b, vec![]);
                }
                self.b.switch_to(b);
                return;
            }
            Stmt::Pragma(n, v, pl) => {
                pragma(self.cx, n, v, *pl, false);
                return;
            }
            Stmt::Const(..) | Stmt::TypeDecl(..) | Stmt::Data(..) => return,
            Stmt::Unsupported(k, _) => {
                self.cx.unsupported(l, k, None);
                return;
            }
            Stmt::Dim(d, _) if d.init.is_none() && !d.vars.iter().any(|v| self.var(&v.name).is_some_and(|v| v.desc.is_some())) => return,
            _ => {}
        }
        self.live();
        self.at(l);
        self.b.stmt();
        match s {
            Stmt::Dim(d, _) => {
                for dv in &d.vars {
                    if let Some(v) = self.var(&dv.name)
                        && v.desc.is_some()
                        && let Some(bs) = &dv.bounds
                    {
                        self.redim_var(&v, &dv.name, bs, false, dv.loc);
                    }
                }
                self.dim_init(d, l)
            }
            Stmt::Redim(preserve, vars, _) => {
                for dv in vars {
                    match self.var(&dv.name) {
                        Some(v) if v.desc.is_some_and(|n| n > 0) => {
                            if !self.is_dynamic_here(&dv.name) {
                                self.cx.err(dv.loc, format!("REDIM {}: an array parameter's bounds belong to the caller's array", dv.name));
                                continue;
                            }
                            self.cx.ext(dv.loc, "dynamic array");
                            self.redim_var(&v, &dv.name, dv.bounds.as_deref().unwrap_or(&[]), *preserve, dv.loc);
                        }
                        Some(v) if v.is_array() => self.cx.err(
                            dv.loc,
                            format!("REDIM {0}: {0} has constant bounds; declare it DIM DYNAMIC {0}(...) to change them later", dv.name),
                        ),
                        _ => self.cx.err(dv.loc, format!("REDIM {0}: {0} is not an array (DIM DYNAMIC {0}(...) declares one REDIM can change)", dv.name)),
                    }
                }
            }
            Stmt::Erase(names, _) => {
                for (n, nl) in names {
                    match self.var(n) {
                        Some(v) if v.desc.is_some_and(|k| k > 0) && self.is_dynamic_here(n) => {
                            self.cx.ext(*nl, "dynamic array");
                            self.erase(&v);
                        }
                        Some(v) if v.is_array() => {
                            self.cx.err(*nl, format!("ERASE {n}: only a dynamic array (DIM DYNAMIC, or bounds known at run time) can be erased"))
                        }
                        _ => self.cx.err(*nl, format!("ERASE {n}: {n} is not an array")),
                    }
                }
            }
            Stmt::Tape(op, name, data, _) => self.tape(*op, name, data, l),
            Stmt::Printer(op, items, _) => self.printer(*op, items, l),
            Stmt::Let(lv, e, _) => self.assign(lv, e, l),
            Stmt::If(arms, els, _) => self.if_stmt(arms, els.as_deref(), l),
            Stmt::For { var, from, to, step, body, next_loc, .. } => self.for_stmt(var, from, to, step.as_ref(), body, *next_loc, l),
            Stmt::While(c, body, _) => {
                let head = self.b.new_block(&[]);
                let bodyb = self.b.new_block(&[]);
                let exit = self.b.new_block(&[]);
                self.b.br(head, vec![]);
                self.b.switch_to(head);
                let c = self.cond(c);
                self.b.cond_br(c, bodyb, vec![], exit, vec![]);
                self.b.switch_to(bodyb);
                self.loops.push((LoopKind::While, exit, head));
                self.block(body);
                self.loops.pop();
                if !self.b.is_terminated() {
                    self.b.br(head, vec![]);
                }
                self.b.switch_to(exit);
            }
            Stmt::Do { pre, post, body, end_loc, .. } => {
                let head = self.b.new_block(&[]);
                let bodyb = self.b.new_block(&[]);
                let cont = self.b.new_block(&[]);
                let exit = self.b.new_block(&[]);
                self.b.br(head, vec![]);
                self.b.switch_to(head);
                match pre {
                    Some((until, c)) => {
                        let c = self.cond(c);
                        if *until {
                            self.b.cond_br(c, exit, vec![], bodyb, vec![]);
                        } else {
                            self.b.cond_br(c, bodyb, vec![], exit, vec![]);
                        }
                    }
                    None => self.b.br(bodyb, vec![]),
                }
                self.b.switch_to(bodyb);
                self.loops.push((LoopKind::Do, exit, cont));
                self.block(body);
                self.loops.pop();
                if !self.b.is_terminated() {
                    self.b.br(cont, vec![]);
                }
                self.b.switch_to(cont);
                self.at(*end_loc);
                match post {
                    Some((until, c)) => {
                        self.b.stmt();
                        let c = self.cond(c);
                        if *until {
                            self.b.cond_br(c, exit, vec![], head, vec![]);
                        } else {
                            self.b.cond_br(c, head, vec![], exit, vec![]);
                        }
                    }
                    None => self.b.br(head, vec![]),
                }
                self.b.switch_to(exit);
            }
            Stmt::Exit(k, _) | Stmt::Continue(k, _) => {
                let exit = matches!(s, Stmt::Exit(..));
                match self.loops.iter().rev().find(|x| x.0 == *k) {
                    Some(&(_, e, c)) => self.b.br(if exit { e } else { c }, vec![]),
                    None => self.cx.err(l, format!("{} outside a matching loop", if exit { "EXIT" } else { "CONTINUE" })),
                }
            }
            Stmt::Goto(n, _) => {
                let b = self.label_block(n, l);
                self.b.br(b, vec![]);
            }
            Stmt::Gosub(n, _) => {
                if !self.global {
                    self.cx.ext(l, "gosub sub");
                }
                let target = self.label_block(n, l);
                let back = self.b.new_block(&[]);
                self.gosub_push(back);
                self.b.br(target, vec![]);
                self.b.switch_to(back);
            }
            Stmt::Restore(label, _) => {
                let off = match label {
                    None => 0,
                    Some(n) => {
                        let owner = if self.global { String::new() } else { self.cx.key(&self.name) };
                        match self.cx.data_labels.get(&(owner, self.cx.key(n))) {
                            Some(o) => *o as i32,
                            None => {
                                self.cx.err(l, format!("RESTORE {n}: there is no label {n} here (RESTORE takes a label or line number before a DATA)"));
                                return;
                            }
                        }
                    }
                };
                let a = self.b.addr("__data", off);
                let a = self.b.resize(a, Ty::I16, false);
                let p = self.b.addr("__data_ptr", 0);
                self.b.store(p, a, false);
            }
            Stmt::Read(lvs, _) => {
                for lv in lvs {
                    self.read_into(lv, l);
                    self.free_temps();
                }
            }
            Stmt::On(e, sub, targets, _) => {
                if *sub && !self.global {
                    self.cx.ext(l, "gosub sub");
                }
                // 0 takes the first label (zxbc's rule); past the list: on
                // to the next statement.
                let v = self.expr(e);
                let v = self.coerce_int(v, T::U8, e.loc());
                let next = self.b.new_block(&[]);
                let mut cases = Vec::new();
                for (i, n) in targets.iter().enumerate() {
                    let target = self.label_block(n, l);
                    if *sub {
                        let b = self.b.new_block(&[]);
                        cases.push((i as i64, b));
                    } else {
                        cases.push((i as i64, target));
                    }
                }
                self.b.switch(v, cases.clone(), next);
                if *sub {
                    for ((_, b), n) in cases.iter().zip(targets) {
                        let target = self.label_block(n, l);
                        self.b.switch_to(*b);
                        self.gosub_push(next);
                        self.b.br(target, vec![]);
                    }
                }
                self.b.switch_to(next);
            }
            Stmt::Return(e, _) => {
                if self.global {
                    if e.is_some() {
                        self.cx.err(l, "RETURN with a value outside a FUNCTION");
                    }
                    let gr = *self.gosub_ret.get_or_insert_with(|| self.b.new_block(&[]));
                    self.b.br(gr, vec![]);
                } else if e.is_none()
                    && let Some((_, sp)) = self.gosub_local
                {
                    // In a SUB with GOSUBs: back to the last one pending,
                    // else out of the SUB.
                    let gr = *self.gosub_ret.get_or_insert_with(|| self.b.new_block(&[]));
                    let spa = self.b.slot_addr(sp);
                    let n = self.b.load(Ty::I8, spa, false);
                    let z = self.b.iconst(Ty::I8, 0);
                    let pending = self.b.cmp(CmpOp::Ne, n, z);
                    let leave = self.b.new_block(&[]);
                    self.b.cond_br(pending, gr, vec![], leave, vec![]);
                    self.b.switch_to(leave);
                    self.ret_stmt(None, l);
                } else {
                    self.ret_stmt(e.as_ref(), l);
                }
            }
            Stmt::Call(n, args, _) => self.call_stmt(n, args, l),
            Stmt::Print(items, _) => self.print(items, l),
            Stmt::Graphics(g, attrs, args, _) => self.graphics(*g, attrs, args, l),
            Stmt::Attr(a, e, _) => {
                let v = self.expr(e);
                let v = self.coerce_int(v, T::U8, e.loc());
                let code = self.b.iconst(Ty::I8, attr_code(*a));
                let f = if matches!(a, Attr::Bold | Attr::Italic) { "__zxc_pr_sperm" } else { "__zxc_pr_perm" };
                self.call_rt(f, vec![code, v]);
            }
            Stmt::Cls(_) => {
                self.call_rt("__zxc_cls", vec![]);
            }
            Stmt::Border(e, _) => {
                let v = self.expr(e);
                let v = self.coerce_int(v, T::U8, e.loc());
                self.call_rt("__zxc_border", vec![v]);
            }
            Stmt::Pause(e, _) => {
                let v = self.expr(e);
                let v = self.coerce_int(v, T::U16, e.loc());
                self.call_rt("__zxc_pause", vec![v]);
            }
            Stmt::Beep(d, p, _) => self.beep(d, p, l),
            Stmt::Poke(t, a, v, _) => {
                let a = self.expr(a);
                let a = self.coerce_int(a, T::U16, l);
                let p = self.b.resize(a, Ty::Ptr, false);
                let ev = self.expr(v);
                let t = t.and_then(of_typename).unwrap_or(T::U8);
                if t == T::Str {
                    self.cx.err(l, "POKE String is not supported");
                    return;
                }
                if t == T::Float {
                    let x = self.float_of(ev, v.loc());
                    self.fcopy(p, x);
                } else {
                    let v = self.coerce_int(ev, t, v.loc());
                    self.b.store(p, v, true);
                }
            }
            Stmt::Out(port, v, _) => {
                let p = self.expr(port);
                let p = self.coerce_int(p, T::U16, l);
                let v = self.expr(v);
                let v = self.coerce_int(v, T::U8, l);
                self.b.intrinsic(Intr::Out, vec![p, v]);
            }
            Stmt::Randomize(e, _) => {
                let v = match e {
                    Some(e) => {
                        let v = self.expr(e);
                        self.coerce_int(v, T::U16, l)
                    }
                    None => self.b.iconst(Ty::I16, 0),
                };
                self.call_rt("__zxc_randomize", vec![v]);
            }
            Stmt::End(..) | Stmt::Stop(_) => {
                let code = match s {
                    Stmt::End(Some(e), _) => {
                        let v = self.expr(e);
                        self.coerce_int(v, T::U16, l)
                    }
                    Stmt::Stop(_) => self.b.iconst(Ty::I16, 9),
                    _ => self.b.iconst(Ty::I16, 0),
                };
                self.free_temps();
                self.call_rt("__zxc_exit", vec![code]);
                self.b.unreachable();
            }
            Stmt::Asm(lines, _) => {
                let ls = self.asm_lines(lines, l);
                self.emit_asm(&ls, None);
            }
            _ => {}
        }
        self.free_temps();
    }

    fn ret_stmt(&mut self, e: Option<&Expr>, l: Loc) {
        let Some(exit) = self.exit else { return };
        if let Some(fr) = self.fret {
            // A Float result: to the caller's address.
            let pp = self.b.slot_addr(fr);
            let d = self.b.load(Ty::Ptr, pp, false);
            match e {
                Some(e) => self.store_float(e, d),
                None => {
                    let z = self.fconst(0.0, l);
                    self.fcopy(d, z);
                }
            }
            self.free_temps();
            self.b.br(exit, vec![]);
            return;
        }
        let args = match (self.ret, e) {
            (Some(T::Str), Some(e)) => {
                let v = self.expr(e);
                let (h, owned) = self.str_of(v, e.loc());
                vec![self.own(h, owned)]
            }
            (Some(t), Some(e)) => {
                let v = self.expr(e);
                vec![self.coerce_int(v, t, e.loc())]
            }
            (None, Some(_)) => {
                self.cx.err(l, "RETURN with a value in a SUB");
                vec![]
            }
            (Some(t), None) => {
                if self.b.f.ret.is_some() {
                    vec![self.b.iconst(t.ir(), 0)]
                } else {
                    vec![]
                }
            }
            (None, None) => vec![],
        };
        let args = if self.b.f.ret.is_some() && args.is_empty() { vec![self.b.iconst(self.b.f.ret.unwrap(), 0)] } else { args };
        self.free_temps();
        self.b.br(exit, args);
    }

    fn if_stmt(&mut self, arms: &[(Expr, Vec<Stmt>)], els: Option<&[Stmt]>, _l: Loc) {
        // `DIM a AS T, b AS U` is parsed as an IF without arms.
        if arms.is_empty() {
            if let Some(b) = els {
                self.block(b);
            }
            return;
        }
        let end = self.b.new_block(&[]);
        for (c, body) in arms {
            self.live();
            self.at(c.loc());
            let t = self.b.new_block(&[]);
            let f = self.b.new_block(&[]);
            let cv = self.cond(c);
            self.b.cond_br(cv, t, vec![], f, vec![]);
            self.b.switch_to(t);
            self.block(body);
            if !self.b.is_terminated() {
                self.b.br(end, vec![]);
            }
            self.b.switch_to(f);
        }
        if let Some(b) = els {
            self.block(b);
        }
        if !self.b.is_terminated() {
            self.b.br(end, vec![]);
        }
        self.b.switch_to(end);
    }

    #[allow(clippy::too_many_arguments)]
    fn for_stmt(&mut self, var: &LValue, from: &Expr, to: &Expr, step: Option<&Expr>, body: &[Stmt], next_loc: Loc, l: Loc) {
        let Some(v) = self.var(&var.name) else {
            self.cx.err(var.loc, format!("FOR variable {} is not declared", var.name));
            return;
        };
        if v.is_array() || v.ty == T::Str {
            self.cx.err(var.loc, "the FOR variable must be an integer variable");
            return;
        }
        let vt = v.ty;
        // A loop that cannot run (constant bounds) is left out entirely,
        // assignment included (zxbc's behaviour), unless its body has a
        // GOTO or GOSUB at any depth: zxbc then keeps the loop (the
        // counter gets its start; not for ON ... GOTO, EXIT FOR, END,
        // RETURN or a call; M7, found by `program_demote`).
        let num = |k: Option<KVal>| match k {
            Some(KVal::N(n)) => Some(n.f()),
            _ => None,
        };
        let (kf, kt, ksf) = {
            let tc = self.tc();
            (num(tc.konst(from)), num(tc.konst(to)), step.map_or(Some(1.0), |s| num(tc.konst(s))))
        };
        if let (Some(a), Some(b), Some(s)) = (kf, kt, ksf)
            && ((s >= 0.0 && a > b) || (s < 0.0 && a < b))
            && !jumps(body)
        {
            return;
        }
        if vt == T::Float {
            if let Some(d) = self.demotable(&var.name, &v, from, to, step, body) {
                self.for_demoted(&v, d, from, body, next_loc);
                return;
            }
            self.for_float(&v, from, to, step, ksf, body, next_loc);
            return;
        }
        // The sign of a constant step (a fraction keeps its sign).
        let ks = ksf.map(|s| if s < 0.0 { -1 } else { 1 });
        let ev = self.expr(from);
        let start = self.coerce_int(ev, vt, from.loc());
        let addr = self.var_addr(&v);
        self.b.store(addr, start, false);
        // Limit and step are evaluated once.
        // (A Float limit or step is compared as Fixed: exact for the
        // values an integer or Fixed counter can reach.)
        let nf = |t: T| if t == T::Float { T::Fixed } else { t };
        let tt = {
            let tc = self.tc();
            tc.ty(to).filter(|t| *t != T::Str).map_or(vt, nf)
        };
        let st = step.map(|s| self.tc().ty(s).filter(|t| *t != T::Str).map_or(vt, nf));
        let ct = common(vt, tt);
        let ev = self.expr(to);
        let limit = self.coerce_int(ev, ct, to.loc());
        let step_v = match step {
            Some(s) => {
                let e = self.expr(s);
                let stt = common(vt, st.unwrap());
                Some((self.coerce_int(e, stt, s.loc()), stt))
            }
            None => None,
        };
        self.free_temps();
        let limit_k = self.keep(limit);
        let step_k = step_v.map(|(v, t)| (self.keep(v), t));
        let head = self.b.new_block(&[]);
        let bodyb = self.b.new_block(&[]);
        let inc = self.b.new_block(&[]);
        let exit = self.b.new_block(&[]);
        self.b.br(head, vec![]);
        self.b.switch_to(head);
        let limit = self.kept(&limit_k);
        let step_v = step_k.as_ref().map(|(k, t)| (self.kept(k), *t));
        let addr = self.var_addr(&v);
        let cur = self.b.load(vt.ir(), addr, false);
        let curc = self.b.resize(cur, ct.ir(), vt.signed());
        let (gt, lt) = if ct.signed() { (CmpOp::Sgt, CmpOp::Slt) } else { (CmpOp::Ugt, CmpOp::Ult) };
        let done = match (ks, &step_v) {
            (Some(s), _) if s >= 0 => self.b.cmp(gt, curc, limit),
            (Some(_), _) => self.b.cmp(lt, curc, limit),
            (None, Some((sv, stt))) => {
                // Sign of the step at run time.
                let zero = self.b.iconst(stt.ir(), 0);
                let neg = if stt.signed() { self.b.cmp(CmpOp::Slt, *sv, zero) } else { self.b.cmp(CmpOp::Ult, *sv, zero) };
                let up = self.b.cmp(gt, curc, limit);
                let down = self.b.cmp(lt, curc, limit);
                self.b.select(neg, down, up)
            }
            (None, None) => unreachable!(),
        };
        self.b.cond_br(done, exit, vec![], bodyb, vec![]);
        self.b.switch_to(bodyb);
        self.loops.push((LoopKind::For, exit, inc));
        self.block(body);
        self.loops.pop();
        if !self.b.is_terminated() {
            self.b.br(inc, vec![]);
        }
        self.b.switch_to(inc);
        self.at(next_loc);
        self.b.stmt();
        let addr = self.var_addr(&v);
        let cur = self.b.load(vt.ir(), addr, false);
        let step_v = step_k.as_ref().map(|(k, t)| (self.kept(k), *t));
        let sv = match &step_v {
            Some((sv, stt)) => self.b.resize(*sv, vt.ir(), stt.signed()),
            None => self.b.iconst(vt.ir(), if vt == T::Fixed { 65536 } else { 1 }),
        };
        let n = self.b.bin(IBin::Add, cur, sv);
        self.b.store(addr, n, false);
        self.b.br(head, vec![]);
        self.b.switch_to(exit);
        let _ = l;
    }

    /// Keep a FOR loop's limit or step for the loop (see GOSUB_MARK).
    fn keep(&mut self, v: Value) -> Kept {
        if !(self.global && self.jumps.contains(GOSUB_MARK)) {
            return Kept::Ssa(v);
        }
        let t = self.b.f.ty(v);
        if let Some(c) = self.b.f.const_of(v) {
            return Kept::Const(t, c);
        }
        self.cx.tmp_k += 1;
        let n = format!("__for{}", self.cx.tmp_k);
        self.cx.m.globals.push(Global {
            name: n.clone(),
            symbol: format!("__zxc_for{}", self.cx.tmp_k),
            size: t.bytes(),
            align: 1,
            init: None,
            konst: false,
            volatile: false,
            internal: true,
            dbg: None,
            external: false,
        });
        let a = self.b.addr(&n, 0);
        self.b.store(a, v, false);
        Kept::Mem(n, t)
    }

    fn kept(&mut self, k: &Kept) -> Value {
        match k {
            Kept::Ssa(v) => *v,
            Kept::Const(t, c) => self.b.iconst(*t, *c),
            Kept::Mem(n, t) => {
                let a = self.b.addr(n, 0);
                self.b.load(*t, a, false)
            }
        }
    }

    /// Storage for a Float that lives longer than a statement (a FOR
    /// loop's limit and step).
    fn fpersist(&mut self) -> Value {
        self.cx.tmp_k += 1;
        let k = self.cx.tmp_k;
        if self.global {
            let n = format!("__ffor{k}");
            self.cx.m.globals.push(Global {
                name: n.clone(),
                symbol: format!("__zxc_ffor{k}"),
                size: 5,
                align: 1,
                init: None,
                konst: false,
                volatile: false,
                internal: true,
                dbg: None,
                external: false,
            });
            self.b.addr(&n, 0)
        } else {
            let s = self.b.f.add_slot(5, 1, &format!("__ffor{k}"));
            self.b.slot_addr(s)
        }
    }

    /// The address `v` again, defined in the current block (a FOR loop's
    /// Float limit or step, for code that GOSUB's RETURN enters).
    fn readdr(&mut self, v: Value) -> Value {
        for b in &self.b.f.blocks {
            for i in &b.insts {
                if i.res == Some(v) {
                    match &i.op {
                        zxc_ir::Op::Addr(n, o) => {
                            let (n, o) = (n.clone(), *o);
                            return self.b.addr(&n, o);
                        }
                        zxc_ir::Op::SlotAddr(sl) => {
                            let sl = *sl;
                            return self.b.slot_addr(sl);
                        }
                        _ => return v,
                    }
                }
            }
        }
        v
    }

    /// FOR with a Float counter: the ROM's comparisons and addition.
    #[allow(clippy::too_many_arguments)]
    fn for_float(&mut self, v: &Var, from: &Expr, to: &Expr, step: Option<&Expr>, ks: Option<f64>, body: &[Stmt], next_loc: Loc) {
        let addr = self.var_addr(v);
        self.store_float(from, addr);
        let limit = self.fpersist();
        self.store_float(to, limit);
        let stepv = match step {
            Some(s) if ks.is_none() => {
                let p = self.fpersist();
                self.store_float(s, p);
                p
            }
            Some(_) => self.fconst(ks.unwrap(), next_loc),
            None => self.fconst(1.0, next_loc),
        };
        self.free_temps();
        let head = self.b.new_block(&[]);
        let bodyb = self.b.new_block(&[]);
        let inc = self.b.new_block(&[]);
        let exit = self.b.new_block(&[]);
        self.b.br(head, vec![]);
        self.b.switch_to(head);
        let (limit, stepv) = (self.readdr(limit), self.readdr(stepv));
        let addr = self.var_addr(v);
        let done = match ks {
            Some(s) => self.fcompare(if s >= 0.0 { BinOp::Gt } else { BinOp::Lt }, Ev::F(addr), Ev::F(limit), next_loc),
            None => {
                let sg = self.call_rt("__zxc_fsgn", vec![stepv]).unwrap();
                let m1 = self.b.iconst(Ty::I8, -1);
                let neg = self.b.cmp(CmpOp::Eq, sg, m1);
                let up = self.fcompare(BinOp::Gt, Ev::F(addr), Ev::F(limit), next_loc);
                let down = self.fcompare(BinOp::Lt, Ev::F(addr), Ev::F(limit), next_loc);
                self.b.select(neg, down, up)
            }
        };
        self.ftemp_used = 0;
        self.b.cond_br(done, exit, vec![], bodyb, vec![]);
        self.b.switch_to(bodyb);
        self.loops.push((LoopKind::For, exit, inc));
        self.block(body);
        self.loops.pop();
        if !self.b.is_terminated() {
            self.b.br(inc, vec![]);
        }
        self.b.switch_to(inc);
        self.at(next_loc);
        self.b.stmt();
        let addr = self.var_addr(v);
        let stepv = self.readdr(stepv);
        self.call_rt("__zxc_fadd", vec![addr, addr, stepv]);
        self.b.br(head, vec![]);
        self.b.switch_to(exit);
    }

    /// Float demotion (`demote.rs`, release builds): may this FOR loop
    /// over the Float `v` run on an integer? Whole-number constant start,
    /// limit and step that the model of the ROM proves give the integer
    /// loop's values and tests, and a body that leaves the counter alone.
    /// The counter's range and the start, limit and step if so.
    fn demotable(&self, name: &str, v: &Var, from: &Expr, to: &Expr, step: Option<&Expr>, body: &[Stmt]) -> Option<(crate::demote::Counter, i64, i64, i64)> {
        let facts = self.cx.demote.as_ref()?;
        if v.is_array() || !matches!(v.store, Store::Global(_) | Store::Slot(_)) {
            return None;
        }
        if let Store::Global(g) = &v.store
            && self.cx.m.global(g).is_none_or(|g| g.volatile || g.external)
        {
            return None;
        }
        let tc = self.tc();
        // The values the Float loop stores (`float_bytes` of each).
        let whole = |e: Option<&Expr>| -> Option<i64> {
            let x = match e {
                None => 1.0,
                Some(e) => match tc.konst(e)? {
                    KVal::N(n) => n.f(),
                    KVal::S(_) => return None,
                },
            };
            (x.fract() == 0.0 && x.abs() <= 65536.0).then_some(x as i64)
        };
        let (a, b, s) = (whole(Some(from))?, whole(Some(to))?, whole(step)?);
        let c = crate::demote::simulate(a, b, s)?;
        let cx = &*self.cx;
        let routine = |n: &str| cx.funcs.get(&cx.key(n));
        let calls = crate::demote::Calls {
            is_routine: &|n| routine(n).is_some(),
            is_basic: &|n| routine(n).is_some_and(|f| f.defined && f.contract.is_none() && !f.asm_only),
            byref: &|n, i| routine(n).is_some_and(|f| f.params.get(i).is_some_and(|p| p.byref)),
        };
        let jumped = |l: &str| self.jumps.contains(&cx.key(l));
        let global = !matches!(v.store, Store::Slot(_));
        crate::demote::body_ok(body, &name.to_ascii_lowercase(), global, facts, &calls, &jumped).then_some((c, a, b, s))
    }

    /// FOR over a demoted Float counter: an integer (a slot, which
    /// mem2reg keeps in registers) runs the loop, and the counter's own
    /// 5 bytes are written as the Float loop writes them: the start as
    /// the same constant, then after every step `__zxc_ffromi` of the
    /// integer, which gives the bytes the ROM's addition gives
    /// (`demote::simulate` proved it for this loop). The counter is
    /// therefore right in memory at every statement (PRINT, routines,
    /// the debugger, the end of the program). Reads in the body give an
    /// `Ev::N` (integer uses need no conversion).
    fn for_demoted(&mut self, v: &Var, d: (crate::demote::Counter, i64, i64, i64), from: &Expr, body: &[Stmt], next_loc: Loc) {
        let (c, _, b, s) = d;
        let addr = self.var_addr(v);
        self.store_float(from, addr);
        self.free_temps();
        self.cx.tmp_k += 1;
        let slot = self.b.f.add_slot(2, 1, &format!("__dm{}", self.cx.tmp_k));
        let p = self.b.slot_addr(slot);
        let a0 = self.b.iconst(Ty::I16, d.1);
        self.b.store(p, a0, false);
        let head = self.b.new_block(&[]);
        let bodyb = self.b.new_block(&[]);
        let inc = self.b.new_block(&[]);
        let exit = self.b.new_block(&[]);
        self.b.br(head, vec![]);
        self.b.switch_to(head);
        let p = self.b.slot_addr(slot);
        let n = self.b.load(Ty::I16, p, false);
        let lim = self.b.iconst(Ty::I16, b);
        let op = match (s > 0, c.signed) {
            (true, true) => CmpOp::Sgt,
            (true, false) => CmpOp::Ugt,
            (false, true) => CmpOp::Slt,
            (false, false) => CmpOp::Ult,
        };
        let done = self.b.cmp(op, n, lim);
        self.b.cond_br(done, exit, vec![], bodyb, vec![]);
        self.b.switch_to(bodyb);
        self.loops.push((LoopKind::For, exit, inc));
        self.demoted.push(Demoted { store: v.store.clone(), slot, c });
        self.block(body);
        self.demoted.pop();
        self.loops.pop();
        if !self.b.is_terminated() {
            self.b.br(inc, vec![]);
        }
        self.b.switch_to(inc);
        self.at(next_loc);
        self.b.stmt();
        let p = self.b.slot_addr(slot);
        let n = self.b.load(Ty::I16, p, false);
        let k = self.b.iconst(Ty::I16, s);
        let n = self.b.bin(IBin::Add, n, k);
        self.b.store(p, n, false);
        let addr = self.var_addr(v);
        self.dn_write(n, if c.signed { T::I16 } else { T::U16 }, addr);
        self.b.br(head, vec![]);
        self.b.switch_to(exit);
    }

    fn dim_init(&mut self, d: &Dim, l: Loc) {
        let Some(init) = &d.init else { return };
        for dv in &d.vars {
            let Some(v) = self.var(&dv.name) else { continue };
            // Globals with constant values were initialised statically.
            if self.global && matches!(v.store, Store::Global(_)) {
                let konst = match init {
                    Init::Expr(e) => self.tc().konst(e).is_some_and(|k| matches!(k, KVal::N(_))),
                    Init::List(..) => true,
                };
                if konst && v.ty != T::Str {
                    continue;
                }
            }
            match init {
                Init::Expr(e) => {
                    let lv = LValue::new(dv.name.clone(), Vec::new(), dv.loc);
                    self.assign(&lv, e, l);
                }
                Init::List(..) => {
                    if v.ty == T::Str {
                        continue;
                    }
                    // A local array: copy from a constant table.
                    let Some(bytes) = static_init(self.cx, &self.scope, &v, init) else { continue };
                    self.cx.tmp_k += 1;
                    let n = format!("__init{}", self.cx.tmp_k);
                    let size = bytes.iter().map(|b| b.size()).sum::<u16>();
                    self.cx.m.globals.push(Global {
                        name: n.clone(),
                        symbol: format!("__zxc_init{}", self.cx.tmp_k),
                        size,
                        align: 1,
                        init: Some(bytes),
                        konst: true,
                        volatile: false,
                        internal: true,
                        dbg: None,
                        external: false,
                    });
                    let dst = self.var_addr(&v);
                    let src = self.b.addr(&n, 0);
                    let len = self.b.iconst(Ty::I16, size as i64);
                    self.b.intrinsic(Intr::MemCpy, vec![dst, src, len]);
                }
            }
        }
    }

    fn assign(&mut self, lv: &LValue, e: &Expr, l: Loc) {
        if !lv.path.is_empty() {
            self.assign_field(lv, e, l);
            return;
        }
        let Some(v) = self.var(&lv.name) else {
            if self.lookup_const(&lv.name).is_some() {
                self.cx.err(lv.loc, format!("{} is a constant", lv.name));
            } else if !self.cx.kit_name(&lv.name, lv.loc) {
                self.cx.err(lv.loc, format!("variable {} is not declared", lv.name));
            }
            return;
        };
        // A Kit variable only the Kit writes (not a local of the same name).
        let local = !self.global && self.scope.vars.contains_key(&self.cx.key(&lv.name));
        if !local && let Some(by) = self.cx.readonly(&lv.name) {
            self.cx.err(lv.loc, format!("{} is set by {by}; games read it", lv.name));
            return;
        }
        self.note_extern(&v, lv.loc);
        if let Some(r) = v.rec
            && !r.ptr
        {
            // A whole record: a copy of another of its TYPE.
            let Some((dst, _)) = self.rec_at(&lv.expr()) else { return };
            self.copy_record(dst, r.id, e, &lv.expr().text(), l);
            return;
        }
        if v.ty == T::Str && !v.is_array() && !lv.args.is_empty() {
            self.cx.err(l, "assigning to part of a string (a slice) is not supported yet");
            return;
        }
        let addr = if lv.args.is_empty() {
            if v.is_array() {
                self.cx.err(l, format!("{} is an array: give the element", lv.name));
                return;
            }
            self.var_addr(&v)
        } else {
            match self.elem_addr(&v, &lv.name, &lv.args, l) {
                Some(a) => a,
                None => return,
            }
        };
        if v.ty == T::Str {
            // a$ = a$ + x: append in place.
            if lv.args.is_empty()
                && let Expr::Binary(BinOp::Add, a, b, _) = e
                && matches!(&**a, Expr::Name(n, _) if self.cx.key(n) == self.cx.key(&lv.name))
                && !mentions(b, &self.cx.key(&lv.name), self.cx.opts.ignore_case)
            {
                let ev = self.expr(b);
                let (h, _) = self.str_of(ev, b.loc());
                self.call_rt("__zxc_str_append", vec![addr, h]);
                return;
            }
            let ev = self.expr(e);
            let (h, owned) = self.str_of(ev, e.loc());
            // In a$ = a$ the borrowed handle points at the string about to
            // be freed. Take ownership of the replacement while it is still valid.
            let new = self.own(h, owned);
            let old = self.b.load(Ty::Ptr, addr, false);
            self.call_rt("__zxc_free", vec![old]);
            self.b.store(addr, new, false);
            return;
        }
        if v.ty == T::Float {
            self.store_float(e, addr);
            return;
        }
        let ev = self.expr(e);
        let val = self.coerce_int(ev, v.ty, e.loc());
        self.b.store(addr, val, false);
    }

    /// Take ownership of a string: a temporary leaves the temp list, a
    /// borrowed one is copied.
    fn own(&mut self, h: Value, owned: bool) -> Value {
        if owned && let Some(i) = self.temps.iter().position(|t| *t == h) {
            self.temps.remove(i);
            return h;
        }
        self.call_rt("__zxc_str_dup", vec![h]).unwrap()
    }

    fn beep(&mut self, d: &Expr, p: &Expr, l: Loc) {
        let (kd, kp) = {
            let tc = self.tc();
            (tc.konst(d), tc.konst(p))
        };
        if let (Some(KVal::N(a)), Some(KVal::N(b))) = (&kd, &kp) {
            // Constant: the two ROM floats.
            let mut bytes = Vec::new();
            for x in [a.f(), b.f()] {
                match zx_romfp::from_f64(x) {
                    Ok(fp) => bytes.extend_from_slice(&fp),
                    Err(_) => {
                        self.cx.err(l, "BEEP value out of range");
                        return;
                    }
                }
            }
            // BEEPER's parameters, as the ROM's BEEP works them out (no
            // calculator at run time); out of the ROM's range: the ROM's
            // BEEP, which stops with its report.
            let mut d = [0; 5];
            let mut p = [0; 5];
            d.copy_from_slice(&bytes[..5]);
            p.copy_from_slice(&bytes[5..]);
            match zx_romfp::beep(d, p) {
                Ok(None) => return,
                Ok(Some((n, t))) => {
                    let n = self.b.iconst(Ty::I16, n as i64);
                    let t = self.b.iconst(Ty::I16, t as i64);
                    self.call_rt("__zxc_beeper", vec![n, t]);
                    return;
                }
                Err(_) => {}
            }
            self.cx.tmp_k += 1;
            let n = format!("__beep{}", self.cx.tmp_k);
            self.cx.m.globals.push(Global {
                name: n.clone(),
                symbol: format!("__zxc_beep{}", self.cx.tmp_k),
                size: 10,
                align: 1,
                init: Some(vec![IInit::Bytes(bytes)]),
                konst: true,
                volatile: false,
                internal: true,
                dbg: None,
                external: false,
            });
            let a = self.b.addr(&n, 0);
            self.call_rt("__zxc_beep_fp", vec![a]);
            return;
        }
        let dv = self.expr(d);
        let pv = self.expr(p);
        let frac = |s: &Self, e: &Ev| s.kind(e).is_some_and(|t| !t.is_int());
        if frac(self, &dv) || frac(self, &pv) {
            // A fraction: the ROM's BEEP with the two Floats.
            let t = self.ftemp();
            let _ = self.ftemp();
            let x = self.float_of(dv, d.loc());
            self.fcopy(t, x);
            let y = self.float_of(pv, p.loc());
            let five = self.b.iconst(Ty::I16, 5);
            let t2 = self.b.ptradd(t, five);
            self.fcopy(t2, y);
            self.call_rt("__zxc_beep_fp", vec![t]);
            return;
        }
        let dv = self.coerce_int(dv, T::I16, d.loc());
        let pv = self.coerce_int(pv, T::I16, p.loc());
        self.call_rt("__zxc_beep", vec![dv, pv]);
    }

    // ------------------------------------------------------------ graphics

    /// PLOT, DRAW, CIRCLE: the statement's colours (temporary, as the
    /// ROM's: only INK unless the statement sets more), then the Kit's
    /// pixels through bgfx; with --sinclair the ROM's lines, circles and
    /// arcs.
    fn graphics(&mut self, g: Graphic, attrs: &[(Attr, Expr)], args: &[Expr], l: Loc) {
        self.call_rt("__zxc_gbegin", vec![]);
        for (a, e) in attrs {
            if matches!(a, Attr::Bold | Attr::Italic) {
                continue;
            }
            self.pr_code(attr_code(*a));
            let v = self.expr(e);
            let v = self.coerce_int(v, T::U8, e.loc());
            self.call_rt("__zxc_pr_char", vec![v]);
        }
        let sinclair = self.cx.opts.sinclair;
        match (g, args.len()) {
            (Graphic::Plot, _) => {
                let x = self.coord(&args[0]);
                let y = self.coord(&args[1]);
                self.call_rt("__zxc_gplot", vec![x, y]);
            }
            (Graphic::Draw, 2) => {
                let x = self.coord(&args[0]);
                let y = self.coord(&args[1]);
                self.call_rt(if sinclair { "__zxc_gdraw_s" } else { "__zxc_gdraw" }, vec![x, y]);
            }
            (Graphic::Draw, _) if !sinclair => {
                let key = self.cx.key("zxcArc");
                if self.cx.funcs.contains_key(&key) {
                    let a: Vec<Arg> = args.iter().map(|e| Arg::E(e.clone())).collect();
                    self.call_fn(&key, &a, l);
                } else {
                    self.cx.err(l, "internal: zxc's arc routine is not linked");
                }
            }
            (Graphic::Circle, _) if !sinclair => {
                let ks: Vec<Value> = args.iter().map(|e| self.coord(e)).collect();
                self.call_rt("__zxc_gcircle", ks);
            }
            _ => {
                // The ROM's CIRCLE / DRAW with an angle: the numbers as
                // Floats.
                let v: Vec<Value> = args
                    .iter()
                    .map(|e| {
                        let ev = self.expr(e);
                        self.float_of(ev, e.loc())
                    })
                    .collect();
                self.call_rt(if g == Graphic::Circle { "__zxc_gcircle_s" } else { "__zxc_garc_s" }, v);
            }
        }
        self.free_temps();
    }

    /// A graphics coordinate as an Integer: numbers with a fraction
    /// rounded to the nearest (as the ROM's), values beyond an Integer
    /// kept beyond the screen.
    fn coord(&mut self, e: &Expr) -> Value {
        let l = e.loc();
        let ev = self.expr(e);
        match ev {
            Ev::K(n) => {
                let v = (n.f() + 0.5).floor().clamp(-32768.0, 32767.0) as i64;
                self.b.iconst(Ty::I16, v)
            }
            Ev::I(v, T::Fixed) => {
                let h = self.b.iconst(Ty::I32, 0x8000);
                let v = self.b.bin(IBin::Add, v, h);
                let k = self.b.iconst(Ty::I32, 16);
                let i = self.b.bin(IBin::AShr, v, k);
                self.clamp16(i)
            }
            Ev::I(v, T::I32 | T::U32) => self.clamp16(v),
            // A whole x below 2^31: x + 0.5 is exact, its floor x.
            Ev::N(d) if d.t == T::I16 => d.v,
            Ev::N(d) => {
                let v = self.b.resize(d.v, Ty::I32, d.t.signed());
                self.clamp16(v)
            }
            Ev::F(_) | Ev::Rnd => {
                let p = self.float_of(ev, l);
                let half = self.fconst(0.5, l);
                let d = self.ftemp();
                self.call_rt("__zxc_fadd", vec![d, p, half]);
                let i = self.coerce_int(Ev::F(d), T::I32, l);
                self.clamp16(i)
            }
            ev => self.coerce_int(ev, T::I16, l),
        }
    }

    /// A Long as an Integer, out-of-range values as 32767 (off the
    /// screen either way).
    fn clamp16(&mut self, v: Value) -> Value {
        let hi = self.b.iconst(Ty::I32, 32767);
        let lo = self.b.iconst(Ty::I32, -32768);
        let big = self.b.cmp(CmpOp::Sgt, v, hi);
        let small = self.b.cmp(CmpOp::Slt, v, lo);
        let out = self.b.bin(IBin::Or, big, small);
        let w = self.b.resize(v, Ty::I16, true);
        let k = self.b.iconst(Ty::I16, 32767);
        self.b.select(out, k, w)
    }

    // ------------------------------------------------------------ PRINT

    fn print(&mut self, items: &[PrintItem], _l: Loc) {
        self.call_rt("__zxc_pr_begin", vec![]);
        // Only a `;` or `,` at the end keeps the line: after AT, TAB or
        // a colour item it ends too (`PRINT AT 5, 0` leaves the print
        // position on row 6), as in zxbc and Sinclair BASIC.
        let mut newline = true;
        for it in items {
            match it {
                PrintItem::Semi => newline = false,
                PrintItem::Comma => {
                    self.pr_code(6);
                    newline = false;
                }
                PrintItem::At(r, c) => {
                    self.pr_code(22);
                    let rv = self.expr(r);
                    let rv = self.coerce_int(rv, T::U8, r.loc());
                    self.call_rt("__zxc_pr_char", vec![rv]);
                    let cv = self.expr(c);
                    let cv = self.coerce_int(cv, T::U8, c.loc());
                    self.call_rt("__zxc_pr_char", vec![cv]);
                    newline = true;
                }
                PrintItem::Tab(e) => {
                    self.pr_code(23);
                    let v = self.expr(e);
                    let v = self.coerce_int(v, T::U8, e.loc());
                    self.call_rt("__zxc_pr_char", vec![v]);
                    let z = self.b.iconst(Ty::I8, 0);
                    self.call_rt("__zxc_pr_char", vec![z]);
                    newline = true;
                }
                PrintItem::Attr(a, e) => {
                    if matches!(a, Attr::Bold | Attr::Italic) {
                        // Our own style bits (bstyle), not a control code.
                        let v = self.expr(e);
                        let v = self.coerce_int(v, T::U8, e.loc());
                        let code = self.b.iconst(Ty::I8, attr_code(*a));
                        self.call_rt("__zxc_pr_style", vec![code, v]);
                    } else {
                        self.pr_code(attr_code(*a));
                        let v = self.expr(e);
                        let v = self.coerce_int(v, T::U8, e.loc());
                        self.call_rt("__zxc_pr_char", vec![v]);
                    }
                    newline = true;
                }
                PrintItem::Expr(e) => {
                    self.print_expr(e);
                    newline = true;
                }
            }
            // Strings of an item are freed as it is printed.
            self.free_temps();
        }
        if newline {
            self.pr_code(13);
        }
    }

    fn pr_code(&mut self, c: i64) {
        let v = self.b.iconst(Ty::I8, c);
        self.call_rt("__zxc_pr_char", vec![v]);
    }

    fn print_expr(&mut self, e: &Expr) {
        // A concatenation prints its pieces.
        if let Expr::Binary(BinOp::Add, a, b, _) = e
            && self.tc().ty(e) == Some(T::Str)
            && self.tc().konst(e).is_none()
        {
            self.print_expr(a);
            self.print_expr(b);
            return;
        }
        let ev = self.expr(e);
        match ev {
            Ev::K(Num::I(v)) => self.pr_bytes(v.to_string().as_bytes()),
            Ev::K(n) => match const_type(n) {
                T::Float => match float_bytes(n.f()) {
                    Some(fp) => {
                        let s = zx_romfp::print_fp(fp);
                        self.pr_bytes(&s)
                    }
                    None => self.cx.err(e.loc(), "number too big for a Float (the largest is about 1.7E38)"),
                },
                T::Fixed => self.pr_bytes(fixed_text(fixed_bits(n.f())).as_bytes()),
                t => self.pr_bytes(t.wrap(n.floor()).to_string().as_bytes()),
            },
            Ev::KS(s) => self.pr_bytes(&s),
            Ev::F(p) => {
                self.call_rt("__zxc_pr_f", vec![p]);
            }
            Ev::I(v, T::Fixed) => {
                self.call_rt("__zxc_pr_fix", vec![v]);
            }
            Ev::S(h, _) => {
                self.call_rt("__zxc_pr_str", vec![h]);
            }
            Ev::I(v, t) => {
                let (name, to) = match t {
                    T::U8 | T::U16 => ("__zxc_pr_u16", Ty::I16),
                    T::I8 | T::I16 => ("__zxc_pr_i16", Ty::I16),
                    T::U32 => ("__zxc_pr_u32", Ty::I32),
                    _ => ("__zxc_pr_i32", Ty::I32),
                };
                let v = self.b.resize(v, to, t.signed());
                self.call_rt(name, vec![v]);
            }
            Ev::Rnd => {
                let p = self.frnd();
                self.call_rt("__zxc_pr_f", vec![p]);
            }
            // As a Float (the ROM's printing).
            Ev::N(_) => {
                let p = self.float_of(ev, e.loc());
                self.call_rt("__zxc_pr_f", vec![p]);
            }
            Ev::Bad => {}
        }
    }

    fn pr_bytes(&mut self, s: &[u8]) {
        match s.len() {
            0 => {}
            1 => self.pr_code(s[0] as i64),
            _ => {
                let g = self.cx.strlit(s);
                let h = self.b.addr(&g, 0);
                self.call_rt("__zxc_pr_str", vec![h]);
            }
        }
    }

    // ------------------------------------------------------------ calls

    fn call_stmt(&mut self, n: &str, args: &[Arg], l: Loc) {
        let key = self.cx.key(n);
        if self.cx.funcs.contains_key(&key) {
            self.call_fn(&key, args, l);
            return;
        }
        if self.var(n).is_some() {
            self.cx.err(l, format!("{n} is a variable: assign with ="));
            return;
        }
        let u = n.to_ascii_uppercase();
        if let Some(k) = crate::unsupported::function_key(&u) {
            self.cx.unsupported(l, k, Some(&u));
            return;
        }
        if self.cx.kit_name(n, l) {
            return;
        }
        if self.cx.missing_library() {
            self.cx.unsupported(l, "library", Some(&format!("SUB {n} (from a library include that is not provided yet)")));
            return;
        }
        let hint = self.cx.routine_hint(n);
        self.cx.err(l, format!("unknown SUB {n}{hint}"));
    }

    /// Call a SUB or FUNCTION; the result (if any).
    fn call_fn(&mut self, key: &str, args: &[Arg], l: Loc) -> Ev {
        let f = self.cx.funcs[key].clone();
        if let Some((k, what)) = &f.unsupported {
            self.cx.unsupported(l, k, Some(what));
            return Ev::Bad;
        }
        // Optional parameters left out: their defaults.
        let given = args.len();
        let full: Vec<Arg>;
        let args = if args.len() < f.params.len() && f.params[args.len()..].iter().all(|p| p.default.is_some()) {
            full = args.iter().cloned().chain(f.params[args.len()..].iter().map(|p| Arg::E(p.default.clone().unwrap()))).collect();
            &full[..]
        } else {
            args
        };
        // A contract routine's trailing extra outputs may be left out (a
        // zxc extension): they are not stored.
        let n_in = f.contract.as_ref().map_or(f.params.len(), |c| c.inputs.len());
        let omitted = if f.contract.is_some() && args.len() < f.params.len() && args.len() >= n_in { f.params.len() - args.len() } else { 0 };
        if omitted > 0 {
            self.cx.ext(l, "omitted out");
        }
        if args.len() + omitted != f.params.len() {
            // The count and the signature (optional parameters and a
            // contract's extra outputs in brackets).
            let optional = |i: usize, p: &PInfo| p.default.is_some() || (f.contract.is_some() && i >= n_in);
            let need = f.params.iter().enumerate().take_while(|(i, p)| !optional(*i, p)).count();
            let what = match (need, f.params.len()) {
                (1, 1) => "1 argument".to_string(),
                (a, b) if a == b => format!("{a} arguments"),
                (a, b) => format!("{a} to {b} arguments"),
            };
            let names: Vec<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
            let sig = match need {
                n if n == names.len() => names.join(", "),
                0 => format!("[{}]", names.join(", ")),
                n => format!("{}[, {}]", names[..n].join(", "), names[n..].join(", ")),
            };
            self.cx.err(l, format!("{} takes {what}, {given} given: {}({sig})", f.ir, f.ir));
            return Ev::Bad;
        }
        let borrowed = f.asm_only || f.contract.is_some();
        // A contract's `requires` that constant arguments break.
        if let Some(c) = &f.contract
            && !c.requires.is_empty()
        {
            let consts: HashMap<&str, i64> = c
                .inputs
                .iter()
                .zip(args.iter().zip(&f.params))
                .filter_map(|(cp, (a, p))| {
                    let Arg::E(e) = a else { return None };
                    let k = self.tc().konst_int(e)?;
                    Some((cp.name.as_str(), p.ty.filter(|t| t.is_int()).map_or(k, |t| t.wrap(k))))
                })
                .collect();
            for m in zxc_contract::broken_requires(c, &|n| consts.get(n).copied()) {
                self.cx.err(l, format!("{} {m}", f.ir));
            }
        }
        let mut vals = Vec::new();
        let mut extra_ptrs = Vec::new();
        for (i, (a, p)) in args.iter().zip(&f.params).enumerate() {
            let Arg::E(e) = a else {
                self.cx.err(l, "a range is not an argument");
                return Ev::Bad;
            };
            let t = p.ty.unwrap_or(T::I32);
            if p.array.is_some() {
                // An array: its descriptor's address.
                let v = match e {
                    Expr::Name(n, _) => self.var(n).filter(|v| v.is_array()),
                    _ => None,
                };
                let Some(v) = v else {
                    self.cx.err(e.loc(), format!("{}() is an array parameter: give an array's name, as in {}({})", p.name, f.ir, e.text()));
                    return Ev::Bad;
                };
                let rec_id = |r: Option<RecRef>| r.map(|r| r.id);
                if v.ty != t || rec_id(v.rec) != rec_id(p.rec) {
                    let name = |s: &Self, ty: T, r: Option<RecRef>| match r {
                        Some(r) => s.cx.recs[r.id].name.clone(),
                        None => ty.name().to_string(),
                    };
                    let (want, got) = (name(self, t, p.rec), name(self, v.ty, v.rec));
                    self.cx.err(e.loc(), format!("{}() takes an array of {want}, and {} is an array of {got}", p.name, e.text()));
                    return Ev::Bad;
                }
                let d = self.array_desc(&v);
                vals.push(d);
                continue;
            }
            if let Some(r) = p.rec
                && !r.ptr
            {
                // A record: its address.
                let Some((a, id)) = self.rec_at(e) else { return Ev::Bad };
                if id != r.id {
                    let (want, got) = (self.cx.recs[r.id].name.clone(), self.cx.recs[id].name.clone());
                    self.cx.err(e.loc(), format!("{} takes a {want}, not a {got}", p.name));
                }
                vals.push(a);
                continue;
            }
            // M10b: a record (not a PTR) for an address parameter (a TYPE
            // PTR, or a contract routine's `ptr` input): its address, as
            // `@rec` gives it.
            let ptr_param = matches!(p.rec, Some(r) if r.ptr)
                || matches!(&f.contract, Some(c) if i < c.inputs.len() && matches!(c.inputs[i].ty, zxc_contract::CType::Ptr(_)));
            if ptr_param
                && !p.byref
                && let Some(id) = self.rec_value(e)
            {
                if let Some(r) = p.rec
                    && r.id != id
                {
                    let (want, got) = (self.cx.recs[r.id].name.clone(), self.cx.recs[id].name.clone());
                    self.cx.err(e.loc(), format!("{}: {} takes a {want} PTR, and {} is a record of TYPE {got}", f.ir, p.name, e.text()));
                    return Ev::Bad;
                }
                let Some((a, _)) = self.rec_at(e) else { return Ev::Bad };
                let want = match &f.contract {
                    Some(c) if i < c.inputs.len() => contract_ty(&c.inputs[i].ty),
                    _ => t.ir(),
                };
                vals.push(self.b.resize(a, want, false));
                continue;
            }
            if p.byref {
                // A contract's extra output, which may be left out.
                let out = f.contract.is_some() && i >= n_in;
                let leave = if out { "; leave it out if you don't need it" } else { "" };
                // The address of a variable (or element).
                let addr = match e {
                    Expr::Name(n, _) => match self.var(n) {
                        Some(v) if !v.is_array() => {
                            if v.ty != t {
                                self.cx.err(e.loc(), format!("BYREF {}: {n} is {}, not {}{leave}", p.name, v.ty.name(), t.name()));
                            }
                            Some(self.var_addr(&v))
                        }
                        _ => None,
                    },
                    Expr::Index(n, a2, _) => match self.var(n) {
                        Some(v) if v.is_array() => {
                            if v.ty != t {
                                self.cx.err(e.loc(), format!("BYREF {}: {n} is {}, not {}{leave}", p.name, v.ty.name(), t.name()));
                            }
                            self.elem_addr(&v, n, a2, e.loc())
                        }
                        _ => None,
                    },
                    _ => None,
                };
                let Some(addr) = addr else {
                    if out {
                        self.cx.err(e.loc(), format!("{} is an output: leave it out, or give a {} variable", p.name, t.name()));
                    } else if i >= given {
                        // Left out: zxbc's rule, the default is passed by
                        // reference, so it must be a variable.
                        self.cx.err(
                            l,
                            format!(
                                "{} left out: BYREF {} = {} passes its default by reference, which needs a variable (give the argument, or make the default a variable)",
                                p.name,
                                p.name,
                                e.text()
                            ),
                        );
                    } else {
                        self.cx.err(e.loc(), format!("BYREF {} needs a variable", p.name));
                    }
                    return Ev::Bad;
                };
                if i >= n_in {
                    extra_ptrs.push(addr);
                } else {
                    vals.push(addr);
                }
                continue;
            }
            // A routine for a callback input (ERGONOMICS F15).
            if let Some(c) = &f.contract
                && i < c.inputs.len()
                && matches!(c.inputs[i].ty, zxc_contract::CType::Callback(_) | zxc_contract::CType::Fn)
                && !self.callback_arg(&f.ir, &p.name, &c.inputs[i].ty, e)
            {
                return Ev::Bad;
            }
            // A String for a contract routine's address input: the
            // address of its characters (a zxc extension). Only text
            // inputs (`ptr`, `ptr<char>`) take one.
            let text = match &f.contract {
                Some(c) if i < c.inputs.len() && matches!(c.inputs[i].ty, zxc_contract::CType::Ptr(_)) => {
                    t == T::Str || (t == T::U16 && self.tc().ty(e) == Some(T::Str))
                }
                _ => false,
            };
            if text
                && let Some(c) = &f.contract
                && let zxc_contract::CType::Ptr(Some(to)) = &c.inputs[i].ty
                && !matches!(to.strip_prefix("const ").unwrap_or(to).trim(), "char" | "u8")
            {
                self.cx.err(e.loc(), format!("{}: {} is an address, not text", f.ir, p.name));
                return Ev::Bad;
            }
            // An address input (ERGONOMICS F2): an array's name is its
            // first element's address; an 8-bit value is a mistake (the
            // first byte of the data, not where it is).
            let addr_in = matches!(&f.contract, Some(c) if i < c.inputs.len() && matches!(c.inputs[i].ty, zxc_contract::CType::Ptr(_)));
            if addr_in && !text {
                if let Expr::Name(n, _) = e
                    && let Some(v) = self.var(n)
                    && v.is_array()
                {
                    self.cx.ext(e.loc(), "array addr");
                    self.note_extern(&v, e.loc());
                    let a = self.array_data(&v);
                    vals.push(self.b.resize(a, Ty::Ptr, false));
                    continue;
                }
                let small = matches!(self.tc().ty(e), Some(T::U8 | T::I8)) && self.tc().konst_int(e).is_none();
                if small {
                    let tn = if self.tc().ty(e) == Some(T::U8) { "UByte" } else { "Byte" };
                    let fix = match e {
                        Expr::Name(n, _) => {
                            // Data declared from asm (DECLARE EXTERN): its first
                            // byte; a variable: its value.
                            let data = matches!(self.var(n).map(|v| v.store), Some(Store::Global(g)) if self.cx.m.global(&g).is_some_and(|g| g.external));
                            format!("{n} is a {tn} ({}); write @{n}", if data { "its first byte" } else { "its value" })
                        }
                        Expr::Index(n, _, _) if self.var(n).is_some_and(|v| v.is_array()) => {
                            format!("{} is a {tn} value; write {n} or @{}", e.text(), e.text())
                        }
                        _ => format!("{} is a {tn} value; give an address (@name, or a UInteger)", e.text()),
                    };
                    self.cx.err(e.loc(), format!("{}: {} is an address, and {fix}", f.ir, p.name));
                    return Ev::Bad;
                }
            }
            let ev = self.expr(e);
            if !text && t != T::Str && matches!(ev, Ev::S(..) | Ev::KS(_)) {
                let what = match p.rec {
                    Some(r) if r.ptr => format!("an address ({} PTR)", self.cx.recs[r.id].name),
                    _ => format!("a number ({})", t.name()),
                };
                self.cx.err(e.loc(), format!("{}: {} is {what}, not a String", f.ir, p.name));
                return Ev::Bad;
            }
            // A constant a contract routine's 8- or 16-bit input cannot hold
            // (zxbc: W120): what it becomes.
            if f.contract.is_some()
                && let Ev::K(Num::I(k)) = ev
                && matches!(t, T::U8 | T::I8 | T::U16 | T::I16)
                && t.wrap(k) != k
            {
                let (lo, hi) = (t.wrap(1i64 << (t.size() * 8 - 1)).min(0), if t.signed() { (1i64 << (t.size() * 8 - 1)) - 1 } else { (1i64 << (t.size() * 8)) - 1 });
                let range = if lo < 0 { format!("{lo} to {hi}") } else { format!("0-{hi}") };
                self.cx.warn(e.loc(), format!("{} does not fit {} ({}, {range}): it becomes {}", e.text(), p.name, t.name(), t.wrap(k)));
            }
            let v = if text {
                if t != T::Str {
                    self.cx.ext(e.loc(), "text arg");
                }
                if let Ev::KS(s) = &ev {
                    // Constant text (literals, CHR$ of constants, joined):
                    // 0-terminated static data, `ld hl,text`.
                    let g = self.cx.textlit(s);
                    self.b.addr(&g, 0)
                } else {
                    let (h, _) = self.str_of(ev, e.loc());
                    self.chars_of(h)
                }
            } else if t == T::Str {
                let (h, owned) = self.str_of(ev, e.loc());
                if borrowed { h } else { self.own(h, owned) }
            } else if t == T::Float {
                // Its address (the callee copies it).
                self.float_of(ev, e.loc())
            } else {
                let v = self.coerce_int(ev, t, e.loc());
                match &f.contract {
                    Some(c) if i < c.inputs.len() => {
                        let want = contract_ty(&c.inputs[i].ty);
                        self.b.resize(v, want, t.signed())
                    }
                    _ => v,
                }
            };
            vals.push(v);
        }
        for _ in 0..omitted {
            // 0: the output is not stored.
            extra_ptrs.push(self.b.iconst(Ty::Ptr, 0));
        }
        vals.extend(extra_ptrs);
        // A Float result: the address it goes to.
        let fdst = (f.ret == Some(T::Float) && f.contract.is_none()).then(|| self.ftemp());
        if let Some(d) = fdst {
            vals.push(d);
        }
        // The callee: a function of this program, or a contract routine.
        if let Some(c) = &f.contract
            && self.cx.m.extern_(&f.ir).is_none()
        {
            let params = c
                .inputs
                .iter()
                .map(|p| contract_ty(&p.ty))
                .chain(c.extra_outputs().iter().map(|_| Ty::Ptr))
                .collect();
            let ret = c.outputs.first().map(|p| contract_ty(&p.ty));
            let ret_bool = c.outputs.first().is_some_and(|p| p.ty == zxc_contract::CType::Bool);
            self.cx.m.externs.push(Extern {
                name: f.ir.clone(),
                symbol: c.name.clone(),
                params,
                ret,
                contract: Some(c.to_line()),
                ret_bool,
            });
        } else if f.contract.is_none() && !f.defined && self.cx.m.extern_(&f.ir).is_none() {
            // Declared, not defined here: another language's function
            // (default ABI).
            let params = f.params.iter().map(|p| if p.byref { Ty::Ptr } else { p.ty.map_or(Ty::I32, T::ir) }).collect();
            self.cx.m.externs.push(Extern {
                name: f.ir.clone(),
                symbol: format!("_{}", f.ir),
                params,
                ret: f.ret.map(T::ir),
                contract: None,
                ret_bool: false,
            });
        }
        let ret_ir = match &f.contract {
            Some(c) => c.outputs.first().map(|p| contract_ty(&p.ty)),
            None if fdst.is_some() => None,
            None => f.ret.map(T::ir),
        };
        let r = self.b.call(Callee::Direct(f.ir.clone()), vals, if f.is_function || ret_ir.is_some() { ret_ir } else { None });
        if let Some(d) = fdst {
            return Ev::F(d);
        }
        match (f.ret, r) {
            (Some(T::Str), Some(v)) => {
                self.temps.push(v);
                Ev::S(v, true)
            }
            (Some(t), Some(v)) => {
                let v = self.b.resize(v, t.ir(), t.signed());
                Ev::I(v, t)
            }
            _ => {
                if f.is_function {
                    Ev::Bad
                } else {
                    Ev::K(Num::I(0))
                }
            }
        }
    }

    /// Check the argument `e` of a callback input (`fn` or `fn<shape>`)
    /// of `callee` (ERGONOMICS F15): a routine's address, of the shape
    /// the bindings give (`#pragma zxc_callback`). False if reported.
    fn callback_arg(&mut self, callee: &str, pname: &str, ty: &zxc_contract::CType, e: &Expr) -> bool {
        let shape = match ty {
            zxc_contract::CType::Callback(n) => self.cx.hints.callbacks.get(n).and_then(|s| zxc_contract::parse_one(s).ok()),
            _ => None,
        };
        let kind = if shape.as_ref().is_some_and(|c| !c.outputs.is_empty()) { "FUNCTION" } else { "SUB" };
        let called_as = match &shape {
            Some(c) => format!("{callee}: {pname} is called as {}", shape_text(c)),
            None => format!("{callee}: {pname} is a routine's address"),
        };
        match e {
            Expr::Name(n, _) if self.var(n).is_none() => {
                // A routine named without `@` is called, not passed.
                let Some(g) = self.cx.funcs.get(&self.cx.key(n)).cloned() else { return true };
                let callable = g.is_function && g.params.iter().all(|p| p.default.is_some());
                if callable && g.ret == Some(T::U16) {
                    return true;
                }
                self.cx.err(e.loc(), format!("{callee}: {pname} wants the address of a {kind}: write @{n}"));
                false
            }
            Expr::AddrOf(inner, _) => {
                let Expr::Name(n, _) = &**inner else { return true };
                if self.var(n).is_some() {
                    return true;
                }
                let (Some(c), Some(g)) = (&shape, self.cx.funcs.get(&self.cx.key(n)).cloned()) else { return true };
                let fits = |p: &PInfo, cp: &zxc_contract::Param| match cp.ty {
                    zxc_contract::CType::Ptr(_) => (!p.byref && p.ty == Some(T::U16)) || (p.byref && p.rec.is_some_and(|r| !r.ptr)),
                    ref t => !p.byref && p.rec.is_none() && p.ty == Some(ctype_t(t)),
                };
                let why = if g.params.len() != c.inputs.len() || !g.params.iter().zip(&c.inputs).all(|(p, cp)| fits(p, cp)) {
                    let ps: Vec<String> = g
                        .params
                        .iter()
                        .map(|p| {
                            let ty = match p.rec {
                                Some(r) if r.ptr => format!("{} PTR", self.cx.recs[r.id].name),
                                Some(r) => self.cx.recs[r.id].name.clone(),
                                None => p.ty.unwrap_or(T::Float).name().to_string(),
                            };
                            format!("{}{} AS {ty}", if p.byref && p.array.is_none() { "BYREF " } else { "" }, p.name)
                        })
                        .collect();
                    if ps.is_empty() { format!("{n} takes no parameters") } else { format!("{n} takes ({})", ps.join(", ")) }
                } else if g.is_function && c.outputs.is_empty() {
                    format!("{n} is a FUNCTION: make it a SUB")
                } else if !g.is_function && !c.outputs.is_empty() {
                    format!("{n} is a SUB: make it a FUNCTION")
                } else if let Some(o) = c.outputs.first()
                    && g.ret != Some(ctype_t(&o.ty))
                {
                    format!("{n} returns {}", g.ret.unwrap_or(T::Float).name())
                } else {
                    return true;
                };
                self.cx.err(e.loc(), format!("{called_as}; {why}"));
                false
            }
            _ => match self.tc().konst_int(e) {
                Some(k) if k != 0 => {
                    self.cx.err(e.loc(), format!("{called_as}; {} is a number: give a {kind}'s address (@name)", e.text()));
                    false
                }
                _ => true,
            },
        }
    }
}

/// A contract type's BASIC type (records by address: UInteger).
fn ctype_t(t: &zxc_contract::CType) -> T {
    use zxc_contract::CType as C;
    match t {
        C::U8 | C::Bool | C::Char => T::U8,
        C::I8 => T::I8,
        C::I16 => T::I16,
        C::U32 => T::U32,
        C::I32 => T::I32,
        C::Fixed => T::Fixed,
        C::Float => T::Float,
        C::Array(t, _) => ctype_t(t),
        C::U16 | C::Ptr(_) | C::Fn | C::Callback(_) | C::Struct(_) => T::U16,
        // (Record fields only; its integer part.)
        C::Fixed8 { signed: true } => T::I16,
        C::Fixed8 { signed: false } => T::U16,
    }
}

/// A callback shape as BASIC declares it: `task_fn(elapsed AS UByte)`.
fn shape_text(c: &zxc_contract::Contract) -> String {
    let ps: Vec<String> = c.inputs.iter().map(|p| format!("{} AS {}", p.name, ctype_t(&p.ty).name())).collect();
    let ret = c.outputs.first().map_or(String::new(), |o| format!(" AS {}", ctype_t(&o.ty).name()));
    format!("{}({}){ret}", c.name, ps.join(", "))
}

// ---------------------------------------------------------------- dynamic arrays, tape, printer

impl Fx<'_, '_> {
    /// Is `name` a dynamic array of this scope (not an array parameter)?
    fn is_dynamic_here(&self, name: &str) -> bool {
        self.var(name).is_some_and(|v| v.desc.is_some_and(|n| n > 0) && !matches!(v.store, Store::Ref(_)))
    }

    /// The descriptor of array `v` (for an array parameter): a dynamic
    /// array's own; a constant one next to a global array; one built in
    /// the frame for a local.
    fn array_desc(&mut self, v: &Var) -> Value {
        if v.desc.is_some() {
            return self.var_addr(v);
        }
        let dims = v.dims.clone().unwrap_or_default();
        let mut tail = vec![dims.len() as u8];
        for (lo, hi) in &dims {
            tail.extend((*lo as i16).to_le_bytes());
            tail.extend(((hi - lo + 1) as u16).to_le_bytes());
        }
        let data = match &v.store {
            Store::Global(g) => Some(IInit::Addr(g.clone(), 0)),
            Store::GlobalOff(g, k) => Some(IInit::Addr(g.clone(), *k as i32)),
            Store::Addr(a) => Some(IInit::Bytes((*a as u16).to_le_bytes().to_vec())),
            Store::Slot(_) | Store::Ref(_) => None,
        };
        if let Some(data) = data {
            let key = format!("__desc.{data:?}.{tail:?}");
            let name = match self.cx.m.globals.iter().find(|g| g.dbg.is_none() && g.symbol.starts_with("__zxc_desc") && g.init.as_ref().is_some_and(|i| format!("__desc.{:?}.{:?}", i[0], match &i[1] { IInit::Bytes(b) => b.clone(), _ => vec![] }) == key)) {
                Some(g) => g.name.clone(),
                None => {
                    self.cx.tmp_k += 1;
                    let name = format!("__desc{}", self.cx.tmp_k);
                    self.cx.m.globals.push(Global {
                        name: name.clone(),
                        symbol: format!("__zxc_desc{}", self.cx.tmp_k),
                        size: 2 + tail.len() as u16,
                        align: 1,
                        init: Some(vec![data, IInit::Bytes(tail)]),
                        konst: true,
                        volatile: false,
                        internal: true,
                        dbg: None,
                        external: false,
                    });
                    name
                }
            };
            return self.b.addr(&name, 0);
        }
        // A local array: its descriptor in the frame.
        let slot = self.b.f.add_slot(2 + tail.len() as u16, 1, "__desc");
        let d = self.b.slot_addr(slot);
        let data = self.var_addr(v);
        self.b.store(d, data, false);
        let at = self.desc_at(d, 2);
        let n = self.b.iconst(Ty::I8, dims.len() as i64);
        self.b.store(at, n, false);
        for (k, (lo, hi)) in dims.iter().enumerate() {
            let at = self.desc_at(d, 3 + 4 * k as i64);
            let x = self.b.iconst(Ty::I16, *lo);
            self.b.store(at, x, false);
            let at = self.desc_at(d, 5 + 4 * k as i64);
            let x = self.b.iconst(Ty::I16, hi - lo + 1);
            self.b.store(at, x, false);
        }
        d
    }

    /// LBOUND/UBOUND from descriptor `d` (dimension `k`, 1 if not given;
    /// 0: the number of dimensions).
    fn desc_bound(&mut self, d: Value, k: Option<&Expr>, up: bool, l: Loc) -> Ev {
        let kv = match k {
            None => Ev::K(Num::I(1)),
            Some(e) => self.expr(e),
        };
        let at = match kv {
            Ev::K(n) if n.int() == 0 => {
                let at = self.desc_at(d, 2);
                let x = self.b.load(Ty::I8, at, false);
                let x = self.b.resize(x, Ty::I16, false);
                return Ev::I(x, T::I16);
            }
            Ev::K(n) => self.desc_at(d, 3 + 4 * (n.int() - 1)),
            ev => {
                // A dimension known at run time (1 or more).
                let k = self.coerce_int(ev, T::I16, l);
                let four = self.b.iconst(Ty::I16, 4);
                let o = self.b.bin(IBin::Mul, k, four);
                let m1 = self.b.iconst(Ty::I16, -1);
                let o = self.b.bin(IBin::Add, o, m1);
                self.b.ptradd(d, o)
            }
        };
        let lo = self.b.load(Ty::I16, at, false);
        if !up {
            return Ev::I(lo, T::I16);
        }
        let c_at = self.desc_at(at, 2);
        let c = self.b.load(Ty::I16, c_at, false);
        let s = self.b.bin(IBin::Add, lo, c);
        let one = self.b.iconst(Ty::I16, 1);
        let hi = self.b.bin(IBin::Sub, s, one);
        Ev::I(hi, T::I16)
    }

    /// The number of elements descriptor `d` describes (`n` dimensions).
    fn desc_total(&mut self, d: Value, n: u8) -> Value {
        let mut t: Option<Value> = None;
        for k in 0..n.max(1) {
            let at = self.desc_at(d, 5 + 4 * k as i64);
            let c = self.b.load(Ty::I16, at, false);
            t = Some(match t {
                None => c,
                Some(x) => self.b.bin(IBin::Mul, x, c),
            });
        }
        t.unwrap()
    }

    /// `if c { body }`.
    fn when(&mut self, c: Value, body: impl FnOnce(&mut Self)) {
        let yes = self.b.new_block(&[]);
        let done = self.b.new_block(&[]);
        self.b.cond_br(c, yes, vec![], done, vec![]);
        self.b.switch_to(yes);
        body(self);
        if !self.b.is_terminated() {
            self.b.br(done, vec![]);
        }
        self.b.switch_to(done);
    }

    /// ERASE: free a dynamic array's elements (and their strings); it is
    /// not allocated afterwards.
    fn erase(&mut self, v: &Var) {
        let d = self.var_addr(v);
        let data = self.b.load(Ty::Ptr, d, false);
        if v.ty == T::Str {
            let z = self.b.iconst(Ty::Ptr, 0);
            let some = self.b.cmp(CmpOp::Ne, data, z);
            let n = v.desc.unwrap_or(1);
            self.when(some, |s| {
                let total = s.desc_total(d, n);
                s.call_rt("__zxc_str_free_n", vec![data, total]);
            });
        }
        self.call_rt("__zxc_free", vec![data]);
        let z = self.b.iconst(Ty::Ptr, 0);
        self.b.store(d, z, false);
    }

    /// A dynamic array's DIM or REDIM [PRESERVE]: the new bounds, and the
    /// elements zeroed on the heap (PRESERVE: the old ones kept in their
    /// order in memory, as many as fit; new ones zeroed).
    fn redim_var(&mut self, v: &Var, name: &str, bounds: &[(Option<Expr>, Expr)], preserve: bool, l: Loc) {
        let n = v.desc.unwrap_or(0);
        if bounds.len() != n as usize {
            self.cx.err(l, format!("{name} has {n} dimensions, {} bounds given", bounds.len()));
            return;
        }
        // The bounds first (they may read the array).
        let mut los = Vec::new();
        let mut counts = Vec::new();
        for (lo, hi) in bounds {
            let lo_v = match lo {
                Some(e) => {
                    let ev = self.expr(e);
                    self.coerce_int(ev, T::I16, e.loc())
                }
                None => self.b.iconst(Ty::I16, self.cx.opts.array_base as i64),
            };
            let ev = self.expr(hi);
            let hi_v = self.coerce_int(ev, T::I16, hi.loc());
            let d = self.b.bin(IBin::Sub, hi_v, lo_v);
            let one = self.b.iconst(Ty::I16, 1);
            let c = self.b.bin(IBin::Add, d, one);
            los.push(lo_v);
            counts.push(c);
        }
        let mut total = counts[0];
        for c in &counts[1..] {
            total = self.b.bin(IBin::Mul, total, *c);
        }
        let es = self.cx.esize(v);
        let d = self.var_addr(v);
        if preserve {
            let data = self.b.load(Ty::Ptr, d, false);
            // The old number of elements (0 when not allocated).
            let z = self.b.iconst(Ty::Ptr, 0);
            let has = self.b.cmp(CmpOp::Ne, data, z);
            let yes = self.b.new_block(&[]);
            let join = self.b.new_block(&[Ty::I16]);
            let z16 = self.b.iconst(Ty::I16, 0);
            self.b.cond_br(has, yes, vec![], join, vec![z16]);
            self.b.switch_to(yes);
            let ot = self.desc_total(d, n);
            self.b.br(join, vec![ot]);
            self.b.switch_to(join);
            let old = self.b.params(join)[0];
            if v.ty == T::Str {
                // Fewer elements: the strings beyond the new end go.
                let shrink = self.b.cmp(CmpOp::Ugt, old, total);
                self.when(shrink, |s| {
                    let two = s.b.iconst(Ty::I16, 2);
                    let off = s.b.bin(IBin::Mul, total, two);
                    let p = s.b.ptradd(data, off);
                    let k = s.b.bin(IBin::Sub, old, total);
                    s.call_rt("__zxc_str_free_n", vec![p, k]);
                });
            }
            let esv = self.b.iconst(Ty::I16, es);
            let bytes = self.b.bin(IBin::Mul, total, esv);
            let q = self.call_rt("__zxc_realloc", vec![data, bytes]).unwrap();
            self.b.store(d, q, false);
            // More elements: the new ones start at zero.
            let old_bytes = self.b.bin(IBin::Mul, old, esv);
            let grow = self.b.cmp(CmpOp::Ugt, bytes, old_bytes);
            self.when(grow, |s| {
                let p = s.b.ptradd(q, old_bytes);
                let zero = s.b.iconst(Ty::I8, 0);
                let len = s.b.bin(IBin::Sub, bytes, old_bytes);
                s.b.intrinsic(Intr::MemSet, vec![p, zero, len]);
            });
        } else {
            self.erase(v);
            let esv = self.b.iconst(Ty::I16, es);
            let p = self.call_rt("__zxc_calloc", vec![total, esv]).unwrap();
            self.b.store(d, p, false);
        }
        let at = self.desc_at(d, 2);
        let nv = self.b.iconst(Ty::I8, n as i64);
        self.b.store(at, nv, false);
        for (k, (lo, c)) in los.iter().zip(&counts).enumerate() {
            let at = self.desc_at(d, 3 + 4 * k as i64);
            self.b.store(at, *lo, false);
            let at = self.desc_at(d, 5 + 4 * k as i64);
            self.b.store(at, *c, false);
        }
    }

    /// LOAD, SAVE or VERIFY through the ROM (the rom profile): CODE
    /// [start[, length]] or SCREEN$ (CODE 16384, 6912).
    fn tape(&mut self, op: TapeOp, name: &Expr, data: &TapeData, l: Loc) {
        let w = match op {
            TapeOp::Load => "LOAD",
            TapeOp::Save => "SAVE",
            TapeOp::Verify => "VERIFY",
        };
        if !self.cx.opts.rom {
            self.cx.err(
                l,
                format!("{w} goes through the ROM's tape routines, which a Kit game does not keep (the Kit owns the machine): build without a [kit] (the rom profile), or move the data with the Kit's own routines"),
            );
            return;
        }
        let nv = self.expr(name);
        let (h, _) = self.str_of(nv, name.loc());
        let (start, len) = match data {
            TapeData::Screen => (Some(self.b.iconst(Ty::I16, 16384)), Some(self.b.iconst(Ty::I16, 6912))),
            TapeData::Code(a, b) => {
                let mut v = |e: &Option<Expr>| {
                    e.as_ref().map(|e| {
                        let ev = self.expr(e);
                        self.coerce_int(ev, T::U16, e.loc())
                    })
                };
                (v(a), v(b))
            }
        };
        let start = start.unwrap_or_else(|| self.b.iconst(Ty::I16, 0));
        let len = len.unwrap_or_else(|| self.b.iconst(Ty::I16, 0));
        let code = self.b.iconst(
            Ty::I8,
            match op {
                TapeOp::Save => 0,
                TapeOp::Load => 1,
                TapeOp::Verify => 2,
            },
        );
        self.call_rt("__zxc_tape", vec![h, start, len, code]);
    }

    /// LPRINT, LLIST and COPY: the ZX Printer through the ROM (the rom
    /// profile).
    fn printer(&mut self, op: PrinterOp, items: &[PrintItem], l: Loc) {
        let w = match op {
            PrinterOp::Lprint => "LPRINT",
            PrinterOp::Llist => "LLIST",
            PrinterOp::Copy => "COPY",
        };
        self.cx.ext(l, "printer");
        if !self.cx.opts.rom {
            self.cx.err(l, format!("{w} goes through the ROM's printer routines, which a Kit game does not keep (the Kit owns the machine): build without a [kit] (the rom profile)"));
            return;
        }
        match op {
            PrinterOp::Copy => {
                self.call_rt("__zxc_lp_copy", vec![]);
            }
            PrinterOp::Llist => {
                self.call_rt("__zxc_lp_llist", vec![]);
            }
            PrinterOp::Lprint => {
                self.call_rt("__zxc_lp_begin", vec![]);
                let ch = |s: &mut Self, v: Value| {
                    s.call_rt("__zxc_lp_char", vec![v]);
                };
                for it in items {
                    match it {
                        PrintItem::Semi | PrintItem::Attr(..) => {}
                        PrintItem::Comma => {
                            let c = self.b.iconst(Ty::I8, 6);
                            ch(self, c);
                        }
                        PrintItem::At(r, c) => {
                            let k = self.b.iconst(Ty::I8, 22);
                            ch(self, k);
                            for e in [r, c] {
                                let ev = self.expr(e);
                                let v = self.coerce_int(ev, T::U8, e.loc());
                                ch(self, v);
                            }
                        }
                        PrintItem::Tab(e) => {
                            let k = self.b.iconst(Ty::I8, 23);
                            ch(self, k);
                            let ev = self.expr(e);
                            let v = self.coerce_int(ev, T::U16, e.loc());
                            let lo = self.b.resize(v, Ty::I8, false);
                            ch(self, lo);
                            let z = self.b.iconst(Ty::I8, 0);
                            ch(self, z);
                        }
                        PrintItem::Expr(e) => {
                            let is_str = self.tc().ty(e) == Some(T::Str);
                            let ev = if is_str { self.expr(e) } else { self.expr(&Expr::Index("STR".into(), vec![Arg::E(e.clone())], e.loc())) };
                            let (h, _) = self.str_of(ev, e.loc());
                            self.call_rt("__zxc_lp_str", vec![h]);
                        }
                    }
                }
                if !matches!(items.last(), Some(PrintItem::Semi | PrintItem::Comma)) {
                    let c = self.b.iconst(Ty::I8, 13);
                    ch(self, c);
                }
                self.call_rt("__zxc_lp_end", vec![]);
            }
        }
    }
}

fn attr_code(a: Attr) -> i64 {
    match a {
        Attr::Ink => 16,
        Attr::Paper => 17,
        Attr::Flash => 18,
        Attr::Bright => 19,
        Attr::Inverse => 20,
        Attr::Over => 21,
        // zxc's own codes (bstyle), not PRINT control codes.
        Attr::Bold => 24,
        Attr::Italic => 25,
    }
}

/// Is an expression already a truth value (0 or 1): a comparison or a
/// logical operation?
fn truth_valued(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Binary(BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or | BinOp::Xor, ..)
            | Expr::Unary(UnOp::Not, ..)
    )
}

/// The names among `cands` closest to `n`, for "did you mean": a
/// case-only difference, else an edit distance of at most 1 (names of 4-5
/// characters) or 2 (longer ones). Every name at the least distance, in
/// the order given (declaration order), at most three.
fn closest<'a>(n: &str, cands: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let max = match n.len() {
        0..=3 => 0,
        4..=5 => 1,
        _ => 2,
    };
    let lower = n.to_ascii_lowercase();
    let mut best: Vec<&str> = Vec::new();
    let mut best_d = usize::MAX;
    for c in cands {
        if c == n || c.len().abs_diff(n.len()) > max || best.contains(&c) {
            continue;
        }
        let d = edit_distance(lower.as_bytes(), c.to_ascii_lowercase().as_bytes());
        if d > max || d > best_d {
            continue;
        }
        if d < best_d {
            best.clear();
            best_d = d;
        }
        best.push(c);
    }
    best.truncate(3);
    best
}

/// "a", "a or b", "a, b or c".
fn one_of(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [a] => a.to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// Levenshtein distance (with adjacent swaps counting 1).
fn edit_distance(a: &[u8], b: &[u8]) -> usize {
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, x) in d[0].iter_mut().enumerate() {
        *x = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = (a[i - 1] != b[j - 1]) as usize;
            let mut v = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    d[a.len()][b.len()]
}

/// Does an expression name a variable?
fn mentions(e: &Expr, key: &str, ic: bool) -> bool {
    let k = |n: &str| if ic { n.to_ascii_lowercase() == key } else { n == key };
    match e {
        Expr::Name(n, _) => k(n),
        Expr::Index(n, args, _) => {
            k(n) || args.iter().any(|a| match a {
                Arg::E(x) => mentions(x, key, ic),
                Arg::Range(a, b) => a.as_ref().is_some_and(|x| mentions(x, key, ic)) || b.as_ref().is_some_and(|x| mentions(x, key, ic)),
            })
        }
        Expr::Slice(a, b, c, _) => {
            mentions(a, key, ic) || b.as_ref().is_some_and(|x| mentions(x, key, ic)) || c.as_ref().is_some_and(|x| mentions(x, key, ic))
        }
        Expr::Unary(_, a, _) | Expr::AddrOf(a, _) | Expr::Cast(_, a, _) | Expr::Peek(_, a, _) => mentions(a, key, ic),
        Expr::Binary(_, a, b, _) => mentions(a, key, ic) || mentions(b, key, ic),
        _ => false,
    }
}

// ---------------------------------------------------------------- expressions

impl Fx<'_, '_> {
    fn var(&self, name: &str) -> Option<Var> {
        let k = self.cx.key(name);
        if !self.global
            && let Some(v) = self.scope.vars.get(&k)
        {
            return Some(v.clone());
        }
        self.cx.globals.get(&k).cloned()
    }

    fn lookup_const(&self, name: &str) -> Option<KVal> {
        self.tc().konst_of_name(name)
    }

    /// A use of a variable of assembler code (DECLARE EXTERN): a zxc
    /// extension for `check --compat`.
    fn note_extern(&mut self, v: &Var, l: Loc) {
        if let Store::Global(g) = &v.store
            && self.cx.m.global(g).is_some_and(|g| g.external)
        {
            self.cx.ext(l, "extern use");
        }
    }

    fn var_addr(&mut self, v: &Var) -> Value {
        match &v.store {
            Store::Global(g) => self.b.addr(g, 0),
            Store::GlobalOff(g, k) => self.b.addr(g, *k),
            Store::Slot(s) => self.b.slot_addr(*s),
            Store::Addr(a) => {
                let c = self.b.iconst(Ty::I16, *a);
                self.b.resize(c, Ty::Ptr, false)
            }
            Store::Ref(s) => {
                let p = self.b.slot_addr(*s);
                self.b.load(Ty::Ptr, p, false)
            }
        }
    }

    /// Address of an array element.
    fn elem_addr(&mut self, v: &Var, name: &str, args: &[Arg], l: Loc) -> Option<Value> {
        if let Some(n) = v.desc {
            if n != 0 && args.len() != n as usize {
                self.cx.err(l, format!("{name} has {n} dimensions, {} indexes given", args.len()));
                return None;
            }
            let d = self.var_addr(v);
            let es = self.cx.esize(v);
            return self.desc_index(d, es, args, l);
        }
        let Some(dims) = v.dims.clone() else {
            self.cx.err(l, format!("{name} is not an array"));
            return None;
        };
        if args.len() != dims.len() {
            self.cx.err(l, format!("{name} has {} dimensions, {} indexes given", dims.len(), args.len()));
            return None;
        }
        let base = self.var_addr(v);
        let es = self.cx.esize(v);
        self.index_addr(base, &dims, es, args, l)
    }

    /// A variable's address; for a dynamic array or an array parameter,
    /// its elements' (0 when not allocated).
    fn array_data(&mut self, v: &Var) -> Value {
        let a = self.var_addr(v);
        if v.desc.is_some() { self.b.load(Ty::Ptr, a, false) } else { a }
    }

    /// The address of descriptor `d`'s byte `off`.
    fn desc_at(&mut self, d: Value, off: i64) -> Value {
        if off == 0 {
            return d;
        }
        let o = self.b.iconst(Ty::I16, off);
        self.b.ptradd(d, o)
    }

    /// Address of element `args` of the array described at `d` (`es`
    /// bytes an element): data + ((i0 - lo0) * count1 + (i1 - lo1)) ... * es.
    fn desc_index(&mut self, d: Value, es: i64, args: &[Arg], l: Loc) -> Option<Value> {
        let mut off: Option<Value> = None;
        for (k, a) in args.iter().enumerate() {
            let Arg::E(e) = a else {
                self.cx.err(l, "a range is not an array index");
                return None;
            };
            let ev = self.expr(e);
            let i = self.coerce_int(ev, T::I16, e.loc());
            let lo_at = self.desc_at(d, 3 + 4 * k as i64);
            let lo = self.b.load(Ty::I16, lo_at, false);
            let i = self.b.bin(IBin::Sub, i, lo);
            off = Some(match off {
                None => i,
                Some(o) => {
                    let c_at = self.desc_at(d, 5 + 4 * k as i64);
                    let c = self.b.load(Ty::I16, c_at, false);
                    let m = self.b.bin(IBin::Mul, o, c);
                    self.b.bin(IBin::Add, m, i)
                }
            });
        }
        let mut off = off.unwrap_or_else(|| self.b.iconst(Ty::I16, 0));
        if es != 1 {
            let s = self.b.iconst(Ty::I16, es);
            off = self.b.bin(IBin::Mul, off, s);
        }
        let data = self.b.load(Ty::Ptr, d, false);
        Some(self.b.ptradd(data, off))
    }

    /// Address of element `args` of the array at `base` (bounds `dims`,
    /// `es` bytes an element).
    fn index_addr(&mut self, base: Value, dims: &[(i64, i64)], es: i64, args: &[Arg], l: Loc) -> Option<Value> {
        let mut off: Option<Value> = None;
        let mut konst_off = 0i64;
        let mut stride = es;
        let mut strides = vec![0i64; dims.len()];
        for k in (0..dims.len()).rev() {
            strides[k] = stride;
            stride *= dims[k].1 - dims[k].0 + 1;
        }
        for (k, a) in args.iter().enumerate() {
            let Arg::E(e) = a else {
                self.cx.err(l, "a range is not an array index");
                return None;
            };
            let ev = self.expr(e);
            match ev {
                Ev::K(n) => konst_off += (n.int() - dims[k].0) * strides[k],
                ev => {
                    let i = self.coerce_int(ev, T::U16, e.loc());
                    let i = if strides[k] == 1 {
                        i
                    } else {
                        let s = self.b.iconst(Ty::I16, strides[k]);
                        self.b.bin(IBin::Mul, i, s)
                    };
                    konst_off -= dims[k].0 * strides[k];
                    off = Some(match off {
                        Some(o) => self.b.bin(IBin::Add, o, i),
                        None => i,
                    });
                }
            }
        }
        let total = match off {
            Some(o) if konst_off != 0 => {
                let c = self.b.iconst(Ty::I16, konst_off);
                self.b.bin(IBin::Add, o, c)
            }
            Some(o) => o,
            None => self.b.iconst(Ty::I16, konst_off),
        };
        Some(self.b.ptradd(base, total))
    }

    /// The address of a string's characters (of a zero byte for "").
    fn chars_of(&mut self, h: Value) -> Value {
        self.call_rt("__zxc_str_text", vec![h]).unwrap()
    }

    /// The TYPE of `e` when it is a record itself, not a PTR to one: a
    /// record variable, an element of an array of records, a record field.
    fn rec_value(&self, e: &Expr) -> Option<usize> {
        match e {
            Expr::Name(n, _) => self.var(n).filter(|v| !v.is_array()).and_then(|v| v.rec).filter(|r| !r.ptr).map(|r| r.id),
            Expr::Index(n, _, _) => self.var(n).filter(|v| v.is_array()).and_then(|v| v.rec).filter(|r| !r.ptr).map(|r| r.id),
            Expr::Field(..) => match self.tc().field_ft(e)? {
                FT::Rec(i) => Some(i),
                _ => None,
            },
            _ => None,
        }
    }

    fn not_a_value(&mut self, n: &str, v: &Var, l: Loc) -> Ev {
        let t = self.cx.recs[v.rec.unwrap().id].name.clone();
        self.cx.err(l, format!("{n} is a record (TYPE {t}), not a value: use one of its fields ({n}.field) or its address (@{n})"));
        Ev::Bad
    }

    /// The record `e` is: its address and TYPE (`r`, `a(i)`, a PTR `p`, a
    /// FUNCTION returning a PTR, `x.field`).
    fn rec_at(&mut self, e: &Expr) -> Option<(Value, usize)> {
        match e {
            Expr::Name(n, l) | Expr::Index(n, _, l) => {
                let args: &[Arg] = if let Expr::Index(_, a, _) = e { a } else { &[] };
                if let Some(v) = self.var(n) {
                    let Some(r) = v.rec else {
                        self.cx.err(*l, format!("{n} is not a record: {n}.field needs {n} declared AS a TYPE or a TYPE PTR"));
                        return None;
                    };
                    self.note_extern(&v, *l);
                    let a = if args.is_empty() {
                        if v.is_array() {
                            self.cx.err(*l, format!("{n} is an array: give the element ({n}(i).field)"));
                            return None;
                        }
                        self.var_addr(&v)
                    } else {
                        self.elem_addr(&v, n, args, *l)?
                    };
                    self.rec_via_ptr = r.ptr;
                    if r.ptr {
                        let p = self.b.load(Ty::I16, a, false);
                        return Some((self.b.resize(p, Ty::Ptr, false), r.id));
                    }
                    return Some((a, r.id));
                }
                let key = self.cx.key(n);
                if let Some(f) = self.cx.funcs.get(&key).cloned() {
                    let Some(r) = f.ret_rec else {
                        self.cx.err(*l, format!("{n} does not give a record: .field needs a FUNCTION declared AS a TYPE PTR"));
                        return None;
                    };
                    let Ev::I(v, _) = self.call_fn(&key, args, *l) else { return None };
                    let v = self.b.resize(v, Ty::Ptr, false);
                    self.rec_via_ptr = true;
                    return Some((v, r.id));
                }
                if !self.cx.kit_name(n, *l) {
                    let hint = self.var_hint(n).map_or(String::new(), |c| format!(": did you mean {c}?"));
                    self.cx.err(*l, format!("{n} is not declared{hint}"));
                }
                None
            }
            Expr::Field(_, f, _, l) => {
                let (a, ft, _) = self.field_at(e)?;
                self.rec_via_ptr = matches!(ft, FT::Ptr(_));
                match ft {
                    FT::Rec(id) => Some((a, id)),
                    FT::Ptr(id) => {
                        let p = self.b.load(Ty::I16, a, false);
                        Some((self.b.resize(p, Ty::Ptr, false), id))
                    }
                    FT::S(_) => {
                        self.cx.err(*l, format!("field {f} is not a record (only a TYPE or TYPE PTR field has fields)"));
                        None
                    }
                }
            }
            _ => {
                self.cx.err(e.loc(), "only a record has fields (a TYPE variable or element, a TYPE PTR, or a FUNCTION giving one)");
                None
            }
        }
    }

    /// The address and type of field expression `e`; `true` when it is a
    /// whole array field (no index given).
    fn field_at(&mut self, e: &Expr) -> Option<(Value, FT, bool)> {
        let Expr::Field(base, f, args, l) = e else { unreachable!() };
        let (a, id) = self.rec_at(base)?;
        let fk = self.cx.key(f);
        let Some(fd) = self.cx.recs[id].fields.iter().find(|x| self.cx.key(&x.name) == fk).cloned() else {
            let r = &self.cx.recs[id];
            let names: Vec<&str> = r.fields.iter().map(|x| x.name.as_str()).filter(|n| !n.starts_with("_pad")).collect();
            let msg = format!("TYPE {} has no field {f} (its fields: {})", r.name, names.join(", "));
            self.cx.err(*l, msg);
            return None;
        };
        self.field_rec = id;
        self.cx.ext(*l, "record");
        let p = if fd.off == 0 {
            a
        } else {
            let o = self.b.iconst(Ty::I16, fd.off as i64);
            self.b.ptradd(a, o)
        };
        let es = match fd.ty {
            FT::S(t) => t.size() as i64,
            FT::Rec(i) => self.cx.recs[i].size as i64,
            FT::Ptr(_) => 2,
        };
        match (&fd.dims, args.is_empty()) {
            (Some(d), false) => Some((self.index_addr(p, d, es, args, *l)?, fd.ty, false)),
            (None, false) => {
                self.cx.err(*l, format!("field {f} is not an array: no index after it"));
                None
            }
            (Some(_), true) => Some((p, fd.ty, true)),
            (None, true) => Some((p, fd.ty, false)),
        }
    }

    /// A field's value.
    fn field_value(&mut self, e: &Expr) -> Ev {
        let Some((p, ft, whole)) = self.field_at(e) else { return Ev::Bad };
        let Expr::Field(_, f, _, l) = e else { unreachable!() };
        if whole {
            self.cx.err(*l, format!("field {f} is an array: give the element ({f}(i)), or take its address (@x.{f})"));
            return Ev::Bad;
        }
        match ft {
            FT::S(T::Float) => Ev::F(p),
            FT::S(t) => {
                let x = self.b.load(t.ir(), p, false);
                Ev::I(x, t)
            }
            FT::Ptr(_) => {
                let x = self.b.load(Ty::I16, p, false);
                Ev::I(x, T::U16)
            }
            FT::Rec(i) => {
                let t = self.cx.recs[i].name.clone();
                self.cx.err(*l, format!("field {f} is a record (TYPE {t}), not a value: use its fields ({f}.x) or its address (@...{f})"));
                Ev::Bad
            }
        }
    }

    /// READ into a variable, element or field.
    fn read_into(&mut self, lv: &LValue, l: Loc) {
        let (addr, t) = if !lv.path.is_empty() {
            let Some((p, ft, whole)) = self.field_at(&lv.expr()) else { return };
            match ft {
                FT::S(t) if !whole => (p, t),
                FT::Ptr(_) if !whole => (p, T::U16),
                _ => {
                    self.cx.err(l, "READ reads into a number or a String (a variable, an element or a field)");
                    return;
                }
            }
        } else {
            let Some(v) = self.var(&lv.name) else {
                self.cx.err(lv.loc, format!("READ {}: the variable is not declared (DIM it first)", lv.name));
                return;
            };
            if v.rec.is_some_and(|r| !r.ptr) {
                self.cx.err(lv.loc, format!("READ {}: a record is read field by field (READ {}.x)", lv.name, lv.name));
                return;
            }
            let a = if lv.args.is_empty() {
                if v.is_array() {
                    self.cx.err(lv.loc, format!("READ {}: an array is read element by element (READ {}(i))", lv.name, lv.name));
                    return;
                }
                self.var_addr(&v)
            } else {
                match self.elem_addr(&v, &lv.name, &lv.args, l) {
                    Some(a) => a,
                    None => return,
                }
            };
            (a, v.ty)
        };
        let kind = self.b.iconst(Ty::I8, if t == T::Str { 2 } else { 1 });
        let item = self.call_rt("__zxc_read", vec![kind]).unwrap();
        match t {
            T::Str => {
                let new = self.call_rt("__zxc_str_dup", vec![item]).unwrap();
                let old = self.b.load(Ty::Ptr, addr, false);
                self.call_rt("__zxc_free", vec![old]);
                self.b.store(addr, new, false);
            }
            T::Float => self.fcopy(addr, item),
            t => {
                // A number READ into an integer or Fixed is truncated
                // (zxbc's rule, unlike LET's floor): sign * floor(|x|).
                let m = self.ftemp();
                self.call_rt("__zxc_fabs", vec![m, item]);
                let conv = if t == T::Fixed { "__zxc_ftofix" } else { "__zxc_ftoi" };
                let v = self.call_rt(conv, vec![m]).unwrap();
                let sg = self.call_rt("__zxc_fsgn", vec![item]).unwrap();
                let m1 = self.b.iconst(Ty::I8, -1);
                let neg = self.b.cmp(CmpOp::Eq, sg, m1);
                let z = self.b.iconst(Ty::I32, 0);
                let nv = self.b.bin(IBin::Sub, z, v);
                let v = self.b.select(neg, nv, v);
                let v = if t == T::Fixed { v } else { self.coerce_int(Ev::I(v, T::I32), t, l) };
                self.b.store(addr, v, false);
            }
        }
    }

    /// `x.field = e`.
    fn assign_field(&mut self, lv: &LValue, e: &Expr, l: Loc) {
        let target = lv.expr();
        let Some((p, ft, whole)) = self.field_at(&target) else { return };
        // A field only the Kit writes (`#pragma zxc_readonly`, `record.field`).
        let f = &lv.path.last().unwrap().0;
        if let Some(by) = self.cx.readonly(&format!("{}.{f}", self.cx.recs[self.field_rec].name)) {
            self.cx.err(l, format!("{f} is set by {by}; games read it"));
            return;
        }
        if whole {
            self.cx.err(l, format!("field {f} is an array: assign its elements ({f}(i) = ...)"));
            return;
        }
        match ft {
            FT::S(T::Float) => self.store_float(e, p),
            FT::S(t) => {
                let ev = self.expr(e);
                let v = self.coerce_int(ev, t, e.loc());
                self.b.store(p, v, false);
            }
            FT::Ptr(_) => {
                let ev = self.expr(e);
                let v = self.coerce_int(ev, T::U16, e.loc());
                self.b.store(p, v, false);
            }
            FT::Rec(id) => self.copy_record(p, id, e, &lv.expr().text(), l),
        }
    }

    /// Copy record `e` (TYPE `id`) to `dst`.
    fn copy_record(&mut self, dst: Value, id: usize, e: &Expr, to: &str, l: Loc) {
        let Some((src, sid)) = self.rec_at(e) else { return };
        if self.rec_via_ptr {
            // `s = kit_spr_slot(i)`: a copy, which would silently leave
            // the record itself unchanged (ERGONOMICS F8).
            let t = self.cx.recs[id].name.clone();
            self.cx.err(
                l,
                format!(
                    "{to} = {} would copy the {t} record it points to, and changes to {to} would not reach it: declare {to} AS {t} PTR to use the record itself, or pass it to a SUB with BYREF {to} AS {t}",
                    e.text()
                ),
            );
            return;
        }
        if sid != id {
            let (a, b) = (self.cx.recs[id].name.clone(), self.cx.recs[sid].name.clone());
            self.cx.err(l, format!("a {a} cannot be given a {b} (records copy only within one TYPE)"));
            return;
        }
        let n = self.b.iconst(Ty::I16, self.cx.recs[id].size as i64);
        self.call_rt("__zxc_memcpy", vec![dst, src, n]);
    }

    /// A condition as `i1`.
    fn cond(&mut self, e: &Expr) -> Value {
        self.bit_warn(e);
        // Comparisons branch on the flag directly.
        if let Expr::Binary(op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), a, b, _) = e
            && self.tc().zero_vs_wide_eq(*op, a, b).is_none()
        {
            let av = self.expr(a);
            let bv = self.expr(b);
            if let Some(c) = self.compare(*op, av, bv, e.loc()) {
                self.free_temps();
                return c;
            }
        }
        let ev = self.expr(e);
        let c = self.truth(ev, e.loc());
        self.free_temps();
        c
    }

    /// ERGONOMICS F3: a logical AND/OR/NOT on a constant bit (a power of
    /// two from 2 up) in a condition is almost always a bit test written
    /// with the wrong operator: `IF k AND KIT_IN_RIGHT` is true for any k
    /// but 0. Warn and name bAND / bOR / bNOT, unless the other operand is
    /// already a truth value (a comparison, a logical operation, 0 or 1).
    fn bit_warn(&mut self, e: &Expr) {
        let bit = |me: &Self, x: &Expr| -> Option<i64> {
            let v = me.tc().konst_int(x)?;
            // A bit constant of the bindings (`#pragma zxc_flags`) is one
            // even when it is 1 (KIT_IN_RIGHT).
            if v >= 1 && matches!(x, Expr::Name(n, _) if me.cx.is_flag(n)) {
                return Some(v);
            }
            (v >= 2 && v & (v - 1) == 0 && !truth_valued(x)).then_some(v)
        };
        match e {
            Expr::Binary(op @ (BinOp::And | BinOp::Or), a, b, l) => {
                for (k, other) in [(a, b), (b, a)] {
                    let Some(v) = bit(self, k) else { continue };
                    if truth_valued(other) || self.tc().konst_int(other).is_some_and(|c| c == 0 || c == 1) {
                        continue;
                    }
                    let (what, fix) = if *op == BinOp::And {
                        (format!("true whenever {} is not 0", other.text()), "bAND")
                    } else {
                        ("always true".to_string(), "bOR")
                    };
                    let k_t = if matches!(**k, Expr::Int(..)) { k.text() } else { format!("{} ({v})", k.text()) };
                    let bits = if v & (v - 1) == 0 { "a single bit" } else { "a set of bits" };
                    let msg = format!(
                        "{} is logical in BASIC: {} is {what}, as {k_t} is {bits}. For the bit, write ({} {fix} {})",
                        op.text(),
                        e.text(),
                        other.text(),
                        k.text()
                    );
                    self.cx.warn(*l, msg);
                    break;
                }
                self.bit_warn(a);
                self.bit_warn(b);
            }
            Expr::Unary(UnOp::Not, x, l) => {
                if let Some(v) = bit(self, x) {
                    let msg = format!("NOT is logical in BASIC: NOT {} is 0, as {v} is not 0. For the other bits, write bNOT {}", x.text(), x.text());
                    self.cx.warn(*l, msg);
                }
                self.bit_warn(x);
            }
            _ => {}
        }
    }

    /// Non-zero as `i1`.
    fn truth(&mut self, ev: Ev, l: Loc) -> Value {
        match ev {
            Ev::K(n) => {
                let one = self.b.iconst(Ty::I8, n.truthy() as i64);
                let z = self.b.iconst(Ty::I8, 0);
                self.b.cmp(CmpOp::Ne, one, z)
            }
            Ev::I(v, t) | Ev::N(Dn { v, t, .. }) => {
                let z = self.b.iconst(t.ir(), 0);
                self.b.cmp(CmpOp::Ne, v, z)
            }
            Ev::F(_) | Ev::Rnd => {
                let p = self.float_of(ev, l);
                let sg = self.call_rt("__zxc_fsgn", vec![p]).unwrap();
                let z = self.b.iconst(Ty::I8, 0);
                self.b.cmp(CmpOp::Ne, sg, z)
            }
            _ => {
                if !matches!(ev, Ev::Bad) {
                    self.cx.err(l, "a condition must be a number");
                }
                let z = self.b.iconst(Ty::I8, 0);
                self.b.cmp(CmpOp::Ne, z, z)
            }
        }
    }

    /// Convert to an integer type or Fixed (a fraction rounds down, as
    /// zxbc converts Float and Fixed values and constants).
    fn coerce_int(&mut self, ev: Ev, t: T, l: Loc) -> Value {
        if t == T::Fixed {
            return self.fixed_of(ev, l);
        }
        if t == T::Float {
            self.cx.err(l, "internal: a Float where an integer is expected");
            return self.b.iconst(Ty::Ptr, 0);
        }
        match ev {
            Ev::K(n) => self.b.iconst(t.ir(), t.wrap(n.floor())),
            Ev::I(v, T::Fixed) => {
                let k = self.b.iconst(Ty::I32, 16);
                let i = self.b.bin(IBin::AShr, v, k);
                self.b.resize(i, t.ir(), true)
            }
            Ev::I(v, from) => self.b.resize(v, t.ir(), from.signed()),
            // floor(x) modulo 2^32, then the low bytes: x itself.
            Ev::N(d) => self.b.resize(d.v, t.ir(), d.t.signed()),
            Ev::F(p) => {
                let i = self.call_rt("__zxc_ftoi", vec![p]).unwrap();
                self.b.resize(i, t.ir(), true)
            }
            Ev::Rnd => {
                let p = self.frnd();
                let i = self.call_rt("__zxc_ftoi", vec![p]).unwrap();
                self.b.resize(i, t.ir(), true)
            }
            Ev::S(..) | Ev::KS(_) => {
                self.cx.err(l, format!("a String where a number ({}) is expected", t.name()));
                self.b.iconst(t.ir(), 0)
            }
            Ev::Bad => self.b.iconst(t.ir(), 0),
        }
    }

    /// A runtime integer and its type (constants take their smallest
    /// type; Float and Fixed values become Long, rounded down).
    fn int_of(&mut self, ev: Ev, l: Loc) -> Option<(Value, T)> {
        match ev {
            Ev::K(Num::I(v)) => {
                let t = smallest(v);
                Some((self.b.iconst(t.ir(), t.wrap(v)), t))
            }
            Ev::K(n) => {
                let t = match const_type(Num::F(n.floor() as f64)) {
                    t if t.is_int() => t,
                    _ => T::I32,
                };
                Some((self.b.iconst(t.ir(), t.wrap(n.floor())), t))
            }
            Ev::I(v, T::Fixed) => Some((self.coerce_int(Ev::I(v, T::Fixed), T::I32, l), T::I32)),
            Ev::I(v, t) => Some((v, t)),
            Ev::F(_) | Ev::Rnd | Ev::N(_) => Some((self.coerce_int(ev, T::I32, l), T::I32)),
            Ev::S(..) | Ev::KS(_) => {
                self.cx.err(l, "a String where a number is expected");
                None
            }
            Ev::Bad => None,
        }
    }

    /// A string handle and whether it is a temporary.
    fn str_of(&mut self, ev: Ev, l: Loc) -> (Value, bool) {
        match ev {
            Ev::S(h, o) => (h, o),
            Ev::KS(s) => (self.lit(&s), false),
            Ev::Bad => (self.b.iconst(Ty::Ptr, 0), false),
            _ => {
                self.cx.err(l, "a number where a String is expected (use STR)");
                (self.b.iconst(Ty::Ptr, 0), false)
            }
        }
    }

    fn lit(&mut self, s: &[u8]) -> Value {
        if s.is_empty() {
            return self.b.iconst(Ty::Ptr, 0);
        }
        let g = self.cx.strlit(s);
        self.b.addr(&g, 0)
    }

    fn temp(&mut self, v: Option<Value>) -> Ev {
        match v {
            Some(v) => {
                self.temps.push(v);
                Ev::S(v, true)
            }
            None => Ev::Bad,
        }
    }

    fn expr(&mut self, e: &Expr) -> Ev {
        if let Some(k) = self.tc().konst(e) {
            // INT of a constant is a Long constant (zxbc), not a number
            // typed by its value: `SGN(f) - INT(44688)` is -44689.
            if let (KVal::N(n), Expr::Index(f, args, _)) = (&k, e)
                && f.eq_ignore_ascii_case("INT")
                && args.len() == 1
            {
                return Ev::I(self.b.iconst(Ty::I32, T::I32.wrap(n.int())), T::I32);
            }
            return match k {
                KVal::N(n) => Ev::K(n),
                KVal::S(s) => Ev::KS(s),
            };
        }
        let l = e.loc();
        match e {
            Expr::Int(v, _) => Ev::K(Num::I(*v)),
            Expr::Float(v, _) => Ev::K(Num::F(*v)),
            Expr::Str(s, _) => Ev::KS(s.clone()),
            Expr::Name(n, _) => self.name(n, l),
            Expr::Index(n, args, _) => self.index(n, args, l),
            Expr::Field(..) => self.field_value(e),
            Expr::Slice(s, a, b, _) => {
                let sv = self.expr(s);
                self.slice(sv, a.as_deref(), b.as_deref(), l)
            }
            Expr::Unary(op, a, _) => {
                let av = self.expr(a);
                self.unary(*op, av, l)
            }
            Expr::Binary(op, a, b, _) => {
                if let Some(r) = self.tc().regroup(e) {
                    return self.expr(&r);
                }
                if *op == BinOp::Mul && (is_rnd(a) || is_rnd(b)) {
                    return self.rnd_scaled(if is_rnd(a) { b } else { a }, l);
                }
                if let Some((neg, c)) = self.tc().zero_vs_wide_eq(*op, a, b) {
                    let cv = self.expr(c);
                    return if neg { self.unary(UnOp::Not, cv, l) } else { cv };
                }
                let av = self.expr(a);
                let bv = self.expr(b);
                self.binary(*op, av, bv, l)
            }
            Expr::AddrOf(inner, _) => self.addr_of(inner, l),
            Expr::Cast(t, a, _) => {
                let av = self.expr(a);
                match of_typename(*t) {
                    Some(T::Str) => match av {
                        Ev::S(..) | Ev::KS(_) => av,
                        _ => {
                            self.cx.err(l, "CAST to String: use STR");
                            Ev::Bad
                        }
                    },
                    Some(T::Float) => {
                        let p = self.float_of(av, l);
                        Ev::F(p)
                    }
                    Some(t) => {
                        let v = self.coerce_int(av, t, l);
                        Ev::I(v, t)
                    }
                    None => Ev::Bad,
                }
            }
            Expr::Peek(t, a, _) => {
                let t = t.and_then(of_typename).unwrap_or(T::U8);
                let av = self.expr(a);
                let a = self.coerce_int(av, T::U16, l);
                let p = self.b.resize(a, Ty::Ptr, false);
                self.peek(t, p, l)
            }
        }
    }

    fn name(&mut self, n: &str, l: Loc) -> Ev {
        if let Some(k) = n.strip_prefix('\u{1}') {
            let key: &'static str = crate::unsupported::FEATURES.iter().find(|f| f.key == k).map_or("float", |f| f.key);
            self.cx.unsupported(l, key, None);
            return Ev::Bad;
        }
        if let Some(v) = self.var(n) {
            if v.is_array() {
                self.cx.err(l, format!("{n} is an array: give the element"));
                return Ev::Bad;
            }
            if v.rec.is_some_and(|r| !r.ptr) {
                return self.not_a_value(n, &v, l);
            }
            self.note_extern(&v, l);
            let a = self.var_addr(&v);
            if v.ty == T::Float {
                // A demoted FOR counter: its integer (its bytes at home).
                if let Some(d) = self.demoted.iter().rev().find(|d| d.store == v.store) {
                    let (slot, c) = (d.slot, d.c);
                    let p = self.b.slot_addr(slot);
                    let x = self.b.load(Ty::I16, p, false);
                    let t = if c.signed { T::I16 } else { T::U16 };
                    return Ev::N(Dn { v: x, t, lo: c.lo, hi: c.hi, home: Some(a) });
                }
                return Ev::F(a);
            }
            let x = self.b.load(v.ty.ir(), a, false);
            return if v.ty == T::Str { Ev::S(x, false) } else { Ev::I(x, v.ty) };
        }
        let key = self.cx.key(n);
        if self.cx.funcs.contains_key(&key) {
            return self.call_fn(&key, &[], l);
        }
        let u = n.to_ascii_uppercase();
        match u.as_str() {
            "INKEY" => {
                let r = self.call_rt("__zxc_inkey", vec![]);
                return self.temp(r);
            }
            "RND" => return Ev::Rnd,
            _ => {}
        }
        if let Some(k) = crate::unsupported::function_key(&u) {
            self.cx.unsupported(l, k, Some(&u));
            return Ev::Bad;
        }
        if self.cx.kit_name(n, l) {
            return Ev::Bad;
        }
        if self.cx.missing_library() {
            self.cx.unsupported(l, "library", Some(&format!("{n} (from a library include that is not provided yet)")));
            return Ev::Bad;
        }
        // An undeclared variable read before any assignment: a misspelt
        // name (of a variable or constant), or one to DIM (never for a Kit
        // name: a fresh variable named like the Kit's would be wrong).
        let kit = || n.len() > 4 && n.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("kit_")) && self.cx.funcs.values().any(|f| f.contract.is_some() && f.ir.starts_with("kit_"));
        let msg = match self.var_hint(n) {
            Some(c) => format!("variable {n} is not declared: did you mean {c}?"),
            None if kit() => format!("variable {n} is not declared, and the Kit has no {n}"),
            None => format!("variable {n} is not declared (declare it with DIM, or assign it first)"),
        };
        self.cx.err(l, msg);
        Ev::Bad
    }

    /// The variables or constants closest to an unknown name `n` ("a or
    /// b"): locals, then globals in declaration order, then constants.
    fn var_hint(&self, n: &str) -> Option<String> {
        let mut names: Vec<&str> = Vec::new();
        if !self.global {
            names.extend(self.scope.order.iter().map(|(x, _)| x.as_str()));
        }
        let at = |v: &Var| match &v.store {
            Store::Global(g) | Store::GlobalOff(g, _) => self.cx.m.globals.iter().position(|x| &x.name == g).unwrap_or(usize::MAX),
            _ => usize::MAX,
        };
        let mut gs: Vec<(&String, &Var)> = self.cx.globals.iter().collect();
        gs.sort_by_key(|(k, v)| (at(v), *k));
        names.extend(gs.iter().map(|(k, _)| k.as_str()));
        let mut ks: Vec<&str> = self.scope.consts.keys().chain(self.cx.consts.keys()).map(String::as_str).collect();
        ks.sort();
        names.extend(ks);
        names.retain(|x| !x.starts_with("__"));
        let near = closest(n, names.into_iter());
        (!near.is_empty()).then(|| one_of(&near))
    }

    fn index(&mut self, n: &str, args: &[Arg], l: Loc) -> Ev {
        if let Some(v) = self.var(n) {
            if v.rec.is_some_and(|r| !r.ptr) {
                return self.not_a_value(n, &v, l);
            }
            if v.is_array() {
                self.note_extern(&v, l);
                let Some(a) = self.elem_addr(&v, n, args, l) else { return Ev::Bad };
                if v.ty == T::Float {
                    return Ev::F(a);
                }
                let x = self.b.load(v.ty.ir(), a, false);
                return if v.ty == T::Str { Ev::S(x, false) } else { Ev::I(x, v.ty) };
            }
            if v.ty == T::Str {
                // s$(i) or s$(a TO b).
                let a = self.var_addr(&v);
                let h = self.b.load(Ty::Ptr, a, false);
                return match args {
                    [Arg::E(i)] => self.slice(Ev::S(h, false), Some(i), Some(i), l),
                    [Arg::Range(a, b)] => self.slice(Ev::S(h, false), a.as_ref(), b.as_ref(), l),
                    _ => {
                        self.cx.err(l, "a string takes one index or range");
                        Ev::Bad
                    }
                };
            }
            self.cx.err(l, format!("{n} is not an array"));
            return Ev::Bad;
        }
        let key = self.cx.key(n);
        if self.cx.funcs.contains_key(&key) {
            return self.call_fn(&key, args, l);
        }
        let es: Vec<&Expr> = args.iter().filter_map(|a| if let Arg::E(e) = a { Some(e) } else { None }).collect();
        if es.len() != args.len() {
            self.cx.err(l, format!("{n}: a range is not an argument"));
            return Ev::Bad;
        }
        let u = n.to_ascii_uppercase();
        let one = |s: &mut Self| -> Option<Ev> {
            if es.len() != 1 {
                s.cx.err(l, format!("{u} takes one argument"));
                return None;
            }
            Some(s.expr(es[0]))
        };
        match u.as_str() {
            "POINT" | "ATTR" | "SCREEN" => {
                let (lib, what) = match u.as_str() {
                    "POINT" => ("point", "POINT(x, y)"),
                    "ATTR" => ("attr", "ATTR(row, column)"),
                    _ => ("screen", "SCREEN$(row, column)"),
                };
                if !self.cx.opts.sinclair && !self.cx.libs.contains(lib) {
                    self.cx.err(l, format!("{what} needs #include <{lib}.bas> first (zxbc keeps it in a library), or --sinclair"));
                    return Ev::Bad;
                }
                if es.len() != 2 {
                    self.cx.err(l, format!("{what} takes two numbers, {} given", es.len()));
                    return Ev::Bad;
                }
                let a = self.coord(es[0]);
                let b = self.coord(es[1]);
                return match u.as_str() {
                    "POINT" => Ev::I(self.call_rt("__zxc_gpoint", vec![a, b]).unwrap(), T::U8),
                    "ATTR" => Ev::I(self.call_rt("__zxc_gattr", vec![a, b]).unwrap(), T::U8),
                    _ => {
                        let r = self.call_rt("__zxc_gscreen", vec![a, b]);
                        self.temp(r)
                    }
                };
            }
            "LBOUND" | "UBOUND" => {
                // A dynamic array or an array parameter: from its
                // descriptor.
                if let Some(Expr::Name(a, _)) = es.first()
                    && let Some(v) = self.var(a)
                    && v.desc.is_some()
                    && es.len() <= 2
                {
                    let d = self.var_addr(&v);
                    return self.desc_bound(d, es.get(1).copied(), u == "UBOUND", l);
                }
                self.cx.err(l, format!("{u} takes an array's name and a dimension number from 0 (the number of dimensions) to the array's dimensions, as in {u}(a, 1)"));
                return Ev::Bad;
            }
            "LEN" => {
                let Some(v) = one(self) else { return Ev::Bad };
                let (h, _) = self.str_of(v, l);
                let r = self.call_rt("__zxc_str_len", vec![h]).unwrap();
                Ev::I(r, T::U16)
            }
            "CODE" => {
                let Some(v) = one(self) else { return Ev::Bad };
                let (h, _) = self.str_of(v, l);
                let r = self.call_rt("__zxc_str_code", vec![h]).unwrap();
                Ev::I(r, T::U8)
            }
            "CHR" => {
                let mut acc: Option<Ev> = None;
                for e in &es {
                    let v = self.expr(e);
                    let c = self.coerce_int(v, T::U8, e.loc());
                    let r = self.call_rt("__zxc_str_chr", vec![c]);
                    let s = self.temp(r);
                    acc = Some(match acc {
                        None => s,
                        Some(a) => self.binary(BinOp::Add, a, s, l),
                    });
                }
                acc.unwrap_or(Ev::KS(Vec::new()))
            }
            "STR" => {
                let Some(v) = one(self) else { return Ev::Bad };
                if self.kind(&v).is_some_and(|t| !t.is_int()) {
                    // A Float (a Fixed through a Float): the ROM's format.
                    let p = self.float_of(v, l);
                    let r = self.call_rt("__zxc_fstr", vec![p]);
                    return self.temp(r);
                }
                let Some((v, t)) = self.int_of(v, l) else { return Ev::Bad };
                // STR$ takes a Float: 32-bit values beyond 99999999 come
                // out in the ROM's number format (oracle: `str_of_long`).
                let (name, to) = match t {
                    T::U32 => ("__zxc_str_fu32", Ty::I32),
                    T::I32 => ("__zxc_str_fi32", Ty::I32),
                    _ if !t.signed() => ("__zxc_str_u32", Ty::I32),
                    _ => ("__zxc_str_i32", Ty::I32),
                };
                let v = self.b.resize(v, to, t.signed());
                let r = self.call_rt(name, vec![v]);
                self.temp(r)
            }
            "PEEK" => {
                let (t, e) = match es.as_slice() {
                    [Expr::Name(tn, _), e] if tn.starts_with('\u{0}') => {
                        let t = crate::parse::type_from_str(&tn[1..]).and_then(of_typename);
                        match t {
                            Some(T::Str) | None => {
                                self.cx.err(l, "PEEK of a String is not supported: PEEK a UInteger (the string's address) instead");
                                return Ev::Bad;
                            }
                            Some(t) => (t, *e),
                        }
                    }
                    [e] => (T::U8, *e),
                    _ => {
                        self.cx.err(l, "PEEK takes an address (and a type)");
                        return Ev::Bad;
                    }
                };
                let av = self.expr(e);
                let a = self.coerce_int(av, T::U16, l);
                let p = self.b.resize(a, Ty::Ptr, false);
                self.peek(t, p, l)
            }
            "IN" => {
                let Some(v) = one(self) else { return Ev::Bad };
                let p = self.coerce_int(v, T::U16, l);
                let r = self.b.intrinsic(Intr::In, vec![p]).unwrap();
                Ev::I(r, T::U8)
            }
            "USR" => {
                let Some(v) = one(self) else { return Ev::Bad };
                let a = self.coerce_int(v, T::U16, l);
                let p = self.b.resize(a, Ty::Ptr, false);
                let r = self.call_rt("__zxc_usr", vec![p]).unwrap();
                Ev::I(r, T::U16)
            }
            "CAST" => {
                let [Expr::Name(tn, _), e] = es.as_slice() else {
                    self.cx.err(l, "CAST needs a type and a value: CAST(type, value)");
                    return Ev::Bad;
                };
                let Some(tn) = tn.strip_prefix('\u{0}') else {
                    self.cx.err(l, "CAST needs a type and a value: CAST(type, value)");
                    return Ev::Bad;
                };
                let Some(t) = crate::parse::type_from_str(tn).and_then(of_typename).filter(|t| *t != T::Str) else {
                    self.cx.err(l, format!("CAST to {tn}: use STR to make a String"));
                    return Ev::Bad;
                };
                // The value converted (wrapped) to the type, which the
                // result has (also for constants).
                let v = self.expr(e);
                if t == T::Float {
                    return Ev::F(self.float_of(v, l));
                }
                let r = self.coerce_int(v, t, l);
                Ev::I(r, t)
            }
            "INT" if es.len() == 1 => {
                if is_rnd_scaled(es[0]) {
                    return self.expr(es[0]);
                }
                let v = self.expr(es[0]);
                match v {
                    // A Long, as zxbc makes it, also of a constant
                    // (`SGN(f) - INT(44688)` is -44689) and of an integer
                    // (widened). Constant contexts fold it in `konst`.
                    Ev::K(n) => Ev::I(self.b.iconst(Ty::I32, T::I32.wrap(n.f().floor() as i64)), T::I32),
                    Ev::I(_, T::I32) => v,
                    Ev::I(..) | Ev::F(_) | Ev::Rnd | Ev::N(_) => {
                        let r = self.coerce_int(v, T::I32, l);
                        Ev::I(r, T::I32)
                    }
                    _ => {
                        self.cx.err(l, "INT needs a number");
                        Ev::Bad
                    }
                }
            }
            "ABS" if es.len() == 1 => {
                let v = self.expr(es[0]);
                match v {
                    Ev::I(x, t) if t.signed() => {
                        let z = self.b.iconst(t.ir(), 0);
                        let neg = self.b.cmp(CmpOp::Slt, x, z);
                        let n = self.b.un(zxc_ir::UnOp::Neg, x);
                        Ev::I(self.b.select(neg, n, x), t)
                    }
                    Ev::I(..) => v,
                    Ev::F(_) | Ev::Rnd | Ev::N(_) => {
                        let p = self.float_of(v, l);
                        let d = self.ftemp();
                        self.call_rt("__zxc_fabs", vec![d, p]);
                        Ev::F(d)
                    }
                    // A new number, as in `konst` (zxbc).
                    Ev::K(n) => Ev::K(match n {
                        Num::I(v) => Num::I(v.wrapping_abs()),
                        Num::F(v) | Num::P(v) => Num::F(v.abs()),
                    }),
                    _ => {
                        self.cx.err(l, "ABS needs a number");
                        Ev::Bad
                    }
                }
            }
            "SGN" if es.len() == 1 => {
                let v = self.expr(es[0]);
                // A demoted Float: its integer's sign (the same Byte).
                let v = if let Ev::N(d) = v { Ev::I(d.v, d.t) } else { v };
                match v {
                    Ev::I(x, t) => {
                        let z = self.b.iconst(t.ir(), 0);
                        let pos = if t.signed() { self.b.cmp(CmpOp::Sgt, x, z) } else { self.b.cmp(CmpOp::Ne, x, z) };
                        let one = self.b.iconst(Ty::I8, 1);
                        let zero8 = self.b.iconst(Ty::I8, 0);
                        let p = self.b.select(pos, one, zero8);
                        if t.signed() {
                            let neg = self.b.cmp(CmpOp::Slt, x, z);
                            let m = self.b.iconst(Ty::I8, -1);
                            Ev::I(self.b.select(neg, m, p), T::I8)
                        } else {
                            Ev::I(p, T::I8)
                        }
                    }
                    Ev::F(_) | Ev::Rnd => {
                        let p = self.float_of(v, l);
                        let r = self.call_rt("__zxc_fsgn", vec![p]).unwrap();
                        Ev::I(r, T::I8)
                    }
                    Ev::K(n) => Ev::K(Num::I(if n.f() > 0.0 { 1 } else if n.f() < 0.0 { -1 } else { 0 })),
                    _ => {
                        self.cx.err(l, "SGN needs a number");
                        Ev::Bad
                    }
                }
            }
            "VAL" if es.len() == 1 => {
                let v = self.expr(es[0]);
                let (h, _) = self.str_of(v, l);
                let d = self.ftemp();
                self.call_rt("__zxc_fval", vec![h, d]);
                Ev::F(d)
            }
            n if calc_literal(n).is_some() && es.len() == 1 => {
                let v = self.expr(es[0]);
                let p = self.float_of(v, l);
                self.fcalc1(calc_literal(n).unwrap(), p, None)
            }
            _ => {
                if let Some(k) = crate::unsupported::function_key(&u) {
                    self.cx.unsupported(l, k, Some(&u));
                    return Ev::Bad;
                }
                if self.cx.kit_name(n, l) {
                    return Ev::Bad;
                }
                if self.cx.missing_library() {
                    self.cx.unsupported(l, "library", Some(&format!("{n} (from a library include that is not provided yet)")));
                    return Ev::Bad;
                }
                let hint = self.cx.routine_hint(n);
                let hint = if hint.is_empty() { self.var_hint(n).map_or(String::new(), |c| format!(": did you mean {c}?")) } else { hint };
                self.cx.err(l, format!("{n} is not an array, a FUNCTION or a built-in function{hint}"));
                Ev::Bad
            }
        }
    }

    /// `RND * n` as an integer: (16-bit random fraction * n) >> 16.
    fn rnd_scaled(&mut self, n: &Expr, l: Loc) -> Ev {
        let nv = self.expr(n);
        let Some((nv, t)) = self.int_of(nv, l) else { return Ev::Bad };
        let r = self.call_rt("__zxc_rnd", vec![]).unwrap();
        let r32 = self.b.resize(r, Ty::I32, false);
        let n32 = self.b.resize(nv, Ty::I32, t.signed());
        let p = self.b.bin(IBin::Mul, r32, n32);
        let s = self.b.iconst(Ty::I32, 16);
        let q = self.b.bin(if t.signed() { IBin::AShr } else { IBin::LShr }, p, s);
        let rt = T::of_size(t.size().max(2), t.signed());
        let q = self.b.resize(q, rt.ir(), t.signed());
        Ev::I(q, rt)
    }

    fn addr_of(&mut self, inner: &Expr, l: Loc) -> Ev {
        let p = match inner {
            Expr::Name(n, _) => {
                if let Some(v) = self.var(n) {
                    // An array: its first element (a dynamic one's
                    // elements are where its descriptor points).
                    self.array_data(&v)
                } else if let Some(f) = self.cx.funcs.get(&self.cx.key(n)).cloned() {
                    if f.contract.is_some() {
                        self.cx.err(l, format!("@{n}: the address of a contract routine (use its label in ASM)"));
                        return Ev::Bad;
                    }
                    self.b.addr(&f.ir, 0)
                } else if self.cx.kit_name(n, l) {
                    return Ev::Bad;
                } else {
                    // A label (checked when the function is done): its
                    // address through an assembler label at it.
                    let key = self.cx.key(n);
                    let owner = self.b.f.name.clone();
                    let g = format!("__lbl.{owner}.{key}");
                    if self.cx.m.global(&g).is_none() {
                        self.cx.m.globals.push(Global {
                            name: g.clone(),
                            symbol: label_symbol(&owner, &key),
                            size: 0,
                            align: 1,
                            init: None,
                            konst: true,
                            volatile: false,
                            internal: false,
                            dbg: None,
                            external: true,
                        });
                    }
                    self.addr_labels.push((key, n.clone(), l));
                    self.b.addr(&g, 0)
                }
            }
            Expr::Field(..) => match self.field_at(inner) {
                Some((p, _, _)) => p,
                None => return Ev::Bad,
            },
            Expr::Index(n, args, _) => match self.var(n) {
                Some(v) if v.is_array() => match self.elem_addr(&v, n, args, l) {
                    Some(p) => p,
                    None => return Ev::Bad,
                },
                _ => {
                    self.cx.err(l, format!("@{n}(...): not an array"));
                    return Ev::Bad;
                }
            },
            _ => {
                self.cx.err(l, "@ needs a variable, array element or SUB");
                return Ev::Bad;
            }
        };
        let v = self.b.resize(p, Ty::I16, false);
        Ev::I(v, T::U16)
    }

    fn slice(&mut self, s: Ev, a: Option<&Expr>, b: Option<&Expr>, l: Loc) -> Ev {
        let (h, _) = self.str_of(s, l);
        let base = self.cx.opts.string_base as i64;
        let from = match a {
            Some(e) => {
                let v = self.expr(e);
                let v = self.coerce_int(v, T::U16, e.loc());
                if base == 0 {
                    v
                } else {
                    let k = self.b.iconst(Ty::I16, base);
                    self.b.bin(IBin::Sub, v, k)
                }
            }
            None => self.b.iconst(Ty::I16, 0),
        };
        let to = match b {
            Some(e) => {
                let v = self.expr(e);
                let v = self.coerce_int(v, T::U16, e.loc());
                if base == 0 {
                    v
                } else {
                    let k = self.b.iconst(Ty::I16, base);
                    self.b.bin(IBin::Sub, v, k)
                }
            }
            None => self.b.iconst(Ty::I16, 0xFFFF),
        };
        let r = self.call_rt("__zxc_str_slice", vec![h, from, to]);
        self.temp(r)
    }

    /// PEEK of a type (a Float is copied out).
    fn peek(&mut self, t: T, p: Value, _l: Loc) -> Ev {
        if t == T::Float {
            let d = self.ftemp();
            self.fcopy(d, p);
            return Ev::F(d);
        }
        let v = self.b.load(t.ir(), p, true);
        Ev::I(v, t)
    }

    fn unary(&mut self, op: UnOp, a: Ev, l: Loc) -> Ev {
        if let Ev::K(n) = a {
            return match op {
                UnOp::Neg => Ev::K(match n {
                    Num::I(v) => Num::I(v.wrapping_neg()),
                    // A new number (see `fold`).
                    Num::F(v) | Num::P(v) => Num::F(-v),
                }),
                UnOp::Plus => Ev::K(n),
                UnOp::Not => Ev::K(Num::I((!n.truthy()) as i64)),
                UnOp::BNot => Ev::K(Num::I(!n.int())),
            };
        }
        if op == UnOp::Plus {
            return a;
        }
        // A demoted Float: the ROM's negation of a whole number is exact.
        if op == UnOp::Neg
            && let Some(r) = self.dn_binary(BinOp::Sub, &Ev::K(Num::I(0)), &a)
        {
            return r;
        }
        match (op, self.kind(&a)) {
            (UnOp::Neg, Some(T::Float)) => {
                let p = self.float_of(a, l);
                let d = self.ftemp();
                self.call_rt("__zxc_fneg", vec![d, p]);
                return Ev::F(d);
            }
            (UnOp::Neg, Some(T::Fixed)) => {
                let v = self.fixed_of(a, l);
                return Ev::I(self.b.un(zxc_ir::UnOp::Neg, v), T::Fixed);
            }
            (UnOp::Not, Some(T::Float | T::Fixed)) => {
                let c = self.truth(a, l);
                let one = self.b.iconst(Ty::I8, 1);
                let c8 = self.b.resize(c, Ty::I8, false);
                return Ev::I(self.b.bin(IBin::Xor, c8, one), T::U8);
            }
            _ => {}
        }
        let Some((v, t)) = self.int_of(a, l) else { return Ev::Bad };
        match op {
            UnOp::Neg => Ev::I(self.b.un(zxc_ir::UnOp::Neg, v), T::of_size(t.size(), true)),
            UnOp::BNot => Ev::I(self.b.un(zxc_ir::UnOp::Not, v), t),
            UnOp::Not => {
                let z = self.b.iconst(t.ir(), 0);
                let c = self.b.cmp(CmpOp::Eq, v, z);
                Ev::I(self.b.resize(c, Ty::I8, false), T::U8)
            }
            UnOp::Plus => unreachable!(),
        }
    }

    /// A comparison as `i1` (`None`: not comparable).
    fn compare(&mut self, op: BinOp, a: Ev, b: Ev, l: Loc) -> Option<Value> {
        let is_str = |e: &Ev| matches!(e, Ev::S(..) | Ev::KS(_));
        if is_str(&a) || is_str(&b) {
            if !(is_str(&a) && is_str(&b)) {
                self.cx.err(l, "comparing a String with a number");
                return None;
            }
            let (x, _) = self.str_of(a, l);
            let (y, _) = self.str_of(b, l);
            let r = self.call_rt("__zxc_str_cmp", vec![x, y]).unwrap();
            let z = self.b.iconst(Ty::I8, 0);
            return Some(self.b.cmp(cmp_op(op, true), r, z));
        }
        if matches!(a, Ev::Bad) || matches!(b, Ev::Bad) {
            return None;
        }
        match common(self.kind(&a)?, self.kind(&b)?) {
            T::Float => return Some(self.fcompare(op, a, b, l)),
            T::Fixed => {
                let x = self.fixed_of(a, l);
                let y = self.fixed_of(b, l);
                return Some(self.b.cmp(cmp_op(op, true), x, y));
            }
            _ => {}
        }
        let (x, ta) = self.int_of(a, l)?;
        let (y, tb) = self.int_of(b, l)?;
        let ct = common(ta, tb);
        let x = self.b.resize(x, ct.ir(), ta.signed());
        let y = self.b.resize(y, ct.ir(), tb.signed());
        Some(self.b.cmp(cmp_op(op, ct.signed()), x, y))
    }

    fn binary(&mut self, op: BinOp, a: Ev, b: Ev, l: Loc) -> Ev {
        if let (Ev::K(x), Ev::K(y)) = (&a, &b) {
            return match fold(op, *x, *y) {
                Ok(n) => Ev::K(n),
                Err(m) => {
                    self.cx.err(l, m);
                    Ev::Bad
                }
            };
        }
        if matches!(a, Ev::Bad) || matches!(b, Ev::Bad) {
            return Ev::Bad;
        }
        match op {
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let Some(c) = self.compare(op, a, b, l) else { return Ev::Bad };
                return Ev::I(self.b.resize(c, Ty::I8, false), T::U8);
            }
            BinOp::And | BinOp::Or | BinOp::Xor => {
                let x = self.truth(a, l);
                let y = self.truth(b, l);
                let x = self.b.resize(x, Ty::I8, false);
                let y = self.b.resize(y, Ty::I8, false);
                let ir = match op {
                    BinOp::And => IBin::And,
                    BinOp::Or => IBin::Or,
                    _ => IBin::Xor,
                };
                return Ev::I(self.b.bin(ir, x, y), T::U8);
            }
            _ => {}
        }
        let is_str = |e: &Ev| matches!(e, Ev::S(..) | Ev::KS(_));
        if is_str(&a) || is_str(&b) {
            if op != BinOp::Add || !(is_str(&a) && is_str(&b)) {
                self.cx.err(l, "only + (concatenation) and comparisons work on Strings");
                return Ev::Bad;
            }
            let (x, _) = self.str_of(a, l);
            let (y, _) = self.str_of(b, l);
            let r = self.call_rt("__zxc_str_concat", vec![x, y]);
            return self.temp(r);
        }
        let (ka, kb2) = (self.kind(&a), self.kind(&b));
        let (Some(ka), Some(kb2)) = (ka, kb2) else {
            self.cx.err(l, "a number is expected here");
            return Ev::Bad;
        };
        let arith = matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod | BinOp::Pow);
        if op == BinOp::Pow || (arith && common(ka, kb2) == T::Float) {
            return self.fbinary(op, a, b, l, None);
        }
        if arith && common(ka, kb2) == T::Fixed {
            return self.fixed_binary(op, a, b, l);
        }
        let kb = if let Ev::K(n) = b { Some(n.int()) } else { None };
        let Some((x, ta)) = self.int_of(a, l) else { return Ev::Bad };
        let Some((y, tb)) = self.int_of(b, l) else { return Ev::Bad };
        if matches!(op, BinOp::Shl | BinOp::Shr) {
            let cnt = self.b.resize(y, ta.ir(), false);
            let ir = match op {
                BinOp::Shl => IBin::Shl,
                // zxbc: Integer SHR by the constant 1 is a logical shift.
                _ if ta == T::I16 && kb == Some(1) => IBin::LShr,
                _ if ta.signed() => IBin::AShr,
                _ => IBin::LShr,
            };
            return Ev::I(self.b.bin(ir, x, cnt), ta);
        }
        let ct = common(ta, tb);
        let x = self.b.resize(x, ct.ir(), ta.signed());
        let y = self.b.resize(y, ct.ir(), tb.signed());
        let ty = ct.ir();
        let nonzero = kb.is_some_and(|k| ct.wrap(k) != 0);
        // zxbc on 8- and 16-bit signed values (found by experiment,
        // tests/basic_oracle.rs): MOD by a constant power of two is a mask
        // (-201 MOD 4 = 3), division by the constant 2 an arithmetic shift
        // (-3 / 2 = -2). Long and other divisors are unaffected.
        let small_signed = ct.signed() && matches!(ct, T::I8 | T::I16);
        let v = match op {
            BinOp::Mod if small_signed && kb.is_some_and(|k| k > 0 && (k as u64).is_power_of_two() && k <= 32768) => {
                let m = self.b.iconst(ty, kb.unwrap() - 1);
                self.b.bin(IBin::And, x, m)
            }
            BinOp::Div if small_signed && kb == Some(2) => {
                let one = self.b.iconst(ty, 1);
                self.b.bin(IBin::AShr, x, one)
            }
            BinOp::Add => self.b.bin(IBin::Add, x, y),
            BinOp::Sub => self.b.bin(IBin::Sub, x, y),
            BinOp::Mul => self.b.bin(IBin::Mul, x, y),
            BinOp::BAnd => self.b.bin(IBin::And, x, y),
            BinOp::BOr => self.b.bin(IBin::Or, x, y),
            BinOp::BXor => self.b.bin(IBin::Xor, x, y),
            BinOp::Div if !ct.signed() => {
                let q = self.b.bin(IBin::UDiv, x, y);
                if nonzero {
                    q
                } else {
                    let z = self.b.iconst(ty, 0);
                    let isz = self.b.cmp(CmpOp::Eq, y, z);
                    let ones = self.b.iconst(ty, -1);
                    self.b.select(isz, ones, q)
                }
            }
            BinOp::Mod if !ct.signed() => {
                let r = self.b.bin(IBin::URem, x, y);
                if nonzero {
                    r
                } else {
                    let z = self.b.iconst(ty, 0);
                    let isz = self.b.cmp(CmpOp::Eq, y, z);
                    self.b.select(isz, x, r)
                }
            }
            BinOp::Div if ct == T::I8 => {
                // zxbc's 8-bit signed division: |a| / |b| with the sign
                // of the divisor.
                let ax = self.abs(x, ty);
                let ay = self.abs(y, ty);
                let q = self.b.bin(IBin::UDiv, ax, ay);
                let z = self.b.iconst(ty, 0);
                let bneg = self.b.cmp(CmpOp::Slt, y, z);
                let nq = self.b.un(zxc_ir::UnOp::Neg, q);
                let r = self.b.select(bneg, nq, q);
                if nonzero {
                    r
                } else {
                    // By zero: -1, but 1 for -128 (zxbc 1.19; basic_oracle
                    // `byte_division_by_zero`, M7's fuzz seeds 2687, 2835).
                    let isz = self.b.cmp(CmpOp::Eq, y, z);
                    let m1 = self.b.iconst(ty, -1);
                    let min = self.b.iconst(ty, -128);
                    let ismin = self.b.cmp(CmpOp::Eq, x, min);
                    let one = self.b.iconst(ty, 1);
                    let zq = self.b.select(ismin, one, m1);
                    self.b.select(isz, zq, r)
                }
            }
            BinOp::Div => {
                let q = self.b.bin(IBin::SDiv, x, y);
                if nonzero {
                    q
                } else {
                    let z = self.b.iconst(ty, 0);
                    let isz = self.b.cmp(CmpOp::Eq, y, z);
                    let aneg = self.b.cmp(CmpOp::Slt, x, z);
                    let one = self.b.iconst(ty, 1);
                    let m1 = self.b.iconst(ty, -1);
                    let zq = self.b.select(aneg, one, m1);
                    self.b.select(isz, zq, q)
                }
            }
            BinOp::Mod => {
                let ax = self.abs(x, ty);
                let ay = self.abs(y, ty);
                let r = self.b.bin(IBin::URem, ax, ay);
                if nonzero {
                    r
                } else {
                    let z = self.b.iconst(ty, 0);
                    let isz = self.b.cmp(CmpOp::Eq, y, z);
                    self.b.select(isz, ax, r)
                }
            }
            _ => unreachable!(),
        };
        Ev::I(v, ct)
    }

    fn abs(&mut self, x: Value, ty: Ty) -> Value {
        if let Some(k) = self.b.f.const_of(x) {
            let t = T::of_size(ty.bytes(), true);
            return self.b.iconst(ty, t.wrap(t.wrap(k).abs()));
        }
        let z = self.b.iconst(ty, 0);
        let neg = self.b.cmp(CmpOp::Slt, x, z);
        let n = self.b.un(zxc_ir::UnOp::Neg, x);
        self.b.select(neg, n, x)
    }
}


// ---------------------------------------------------------------- Float and Fixed

impl Fx<'_, '_> {
    /// A Float temporary of this statement: its address.
    fn ftemp(&mut self) -> Value {
        let k = self.ftemp_used;
        self.ftemp_used += 1;
        if k == self.ftemps.len() {
            let t = if self.global {
                let n = format!("__ft{k}");
                if self.cx.m.global(&n).is_none() {
                    self.cx.m.globals.push(Global {
                        name: n.clone(),
                        symbol: format!("__zxc_ft{k}"),
                        size: 5,
                        align: 1,
                        init: None,
                        konst: false,
                        volatile: false,
                        internal: true,
                        dbg: None,
                        external: false,
                    });
                }
                FTemp::Global(n)
            } else {
                FTemp::Slot(self.b.f.add_slot(5, 1, &format!("__ft{k}")))
            };
            self.ftemps.push(t);
        }
        match self.ftemps[k].clone() {
            FTemp::Global(n) => self.b.addr(&n, 0),
            FTemp::Slot(s) => self.b.slot_addr(s),
        }
    }

    /// The address of a Float constant.
    fn fconst(&mut self, x: f64, l: Loc) -> Value {
        let b = float_bytes(x).unwrap_or_else(|| {
            self.cx.err(l, format!("{x} is too big for a Float (the largest is about 1.7E38)"));
            [0; 5]
        });
        let g = self.cx.fconst(b);
        self.b.addr(&g, 0)
    }

    /// Copy a Float.
    fn fcopy(&mut self, dst: Value, src: Value) {
        if dst == src {
            return;
        }
        for (off, ty) in [(0, Ty::I16), (2, Ty::I16), (4, Ty::I8)] {
            let k = self.b.iconst(Ty::I16, off);
            let s = self.b.ptradd(src, k);
            let v = self.b.load(ty, s, false);
            let k = self.b.iconst(Ty::I16, off);
            let d = self.b.ptradd(dst, k);
            self.b.store(d, v, false);
        }
    }

    /// RND as a Float: the 16-bit random fraction.
    fn frnd(&mut self) -> Value {
        let r = self.call_rt("__zxc_rnd", vec![]).unwrap();
        let r32 = self.b.resize(r, Ty::I32, false);
        let d = self.ftemp();
        self.call_rt("__zxc_ffromfix", vec![r32, d]);
        d
    }

    /// Any number as a Float (its address).
    fn float_of(&mut self, ev: Ev, l: Loc) -> Value {
        match ev {
            Ev::F(p) => p,
            Ev::N(d) => match d.home {
                Some(p) => p,
                None => {
                    let t = self.ftemp();
                    self.dn_store(d, t);
                    t
                }
            },
            Ev::K(n) => self.fconst(n.f(), l),
            Ev::I(v, T::Fixed) => {
                let d = self.ftemp();
                self.call_rt("__zxc_ffromfix", vec![v, d]);
                d
            }
            Ev::I(v, t) => {
                let v32 = self.b.resize(v, Ty::I32, t.signed());
                let d = self.ftemp();
                self.call_rt(if t.signed() { "__zxc_ffromi" } else { "__zxc_ffromu" }, vec![v32, d]);
                d
            }
            Ev::Rnd => self.frnd(),
            Ev::S(..) | Ev::KS(_) => {
                self.cx.err(l, "a String where a number is expected (use VAL to read a number from a String)");
                self.fconst(0.0, l)
            }
            Ev::Bad => self.fconst(0.0, l),
        }
    }

    /// Any number as Fixed (a Long holding value * 65536).
    fn fixed_of(&mut self, ev: Ev, l: Loc) -> Value {
        match ev {
            Ev::I(v, T::Fixed) => v,
            Ev::I(v, t) => {
                let v32 = self.b.resize(v, Ty::I32, t.signed());
                let k = self.b.iconst(Ty::I32, 16);
                self.b.bin(IBin::Shl, v32, k)
            }
            Ev::K(n) => self.b.iconst(Ty::I32, fixed_bits(n.f())),
            // floor(x * 65536) modulo 2^32 of a whole x.
            Ev::N(d) => {
                let v32 = self.b.resize(d.v, Ty::I32, d.t.signed());
                let k = self.b.iconst(Ty::I32, 16);
                self.b.bin(IBin::Shl, v32, k)
            }
            Ev::F(p) => self.call_rt("__zxc_ftofix", vec![p]).unwrap(),
            Ev::Rnd => {
                let r = self.call_rt("__zxc_rnd", vec![]).unwrap();
                self.b.resize(r, Ty::I32, false)
            }
            Ev::S(..) | Ev::KS(_) => {
                self.cx.err(l, "a String where a number is expected (use VAL to read a number from a String)");
                self.b.iconst(Ty::I32, 0)
            }
            Ev::Bad => self.b.iconst(Ty::I32, 0),
        }
    }

    /// The numeric kind of a value: what a binary operator works in.
    fn kind(&self, ev: &Ev) -> Option<T> {
        Some(match ev {
            Ev::F(_) | Ev::Rnd | Ev::N(_) => T::Float,
            Ev::I(_, t) => *t,
            Ev::K(n) => const_type(*n),
            _ => return None,
        })
    }

    /// A Float operation of the calculator into `dst` (a temporary if
    /// `None`): `name` is the runtime routine (`__zxc_fadd`...).
    fn fop2(&mut self, name: &str, a: Value, b: Value, dst: Option<Value>) -> Ev {
        let d = dst.unwrap_or_else(|| self.ftemp());
        self.call_rt(name, vec![d, a, b]);
        Ev::F(d)
    }

    /// A one-argument maths function of the ROM's calculator.
    fn fcalc1(&mut self, lit: i64, a: Value, dst: Option<Value>) -> Ev {
        let d = dst.unwrap_or_else(|| self.ftemp());
        let k = self.b.iconst(Ty::I8, lit);
        self.call_rt("__zxc_fcalc1", vec![d, a, k]);
        Ev::F(d)
    }

    /// A Float binary operator (arithmetic; `dst`: where the result goes).
    fn fbinary(&mut self, op: BinOp, a: Ev, b: Ev, l: Loc, dst: Option<Value>) -> Ev {
        if let Some(r) = self.dn_binary(op, &a, &b) {
            return match (dst, r) {
                (Some(d), Ev::N(n)) => {
                    self.dn_store(n, d);
                    Ev::F(d)
                }
                (_, r) => r,
            };
        }
        let x = self.float_of(a, l);
        let y = self.float_of(b, l);
        match op {
            BinOp::Add => self.fop2("__zxc_fadd", x, y, dst),
            BinOp::Sub => self.fop2("__zxc_fsub", x, y, dst),
            BinOp::Mul => self.fop2("__zxc_fmul", x, y, dst),
            BinOp::Div => self.fop2("__zxc_fdiv", x, y, dst),
            BinOp::Pow => self.fop2("__zxc_fpow", x, y, dst),
            BinOp::Mod => {
                // a - b * INT(a / b)
                let q = self.fop2("__zxc_fdiv", x, y, None);
                let Ev::F(q) = q else { unreachable!() };
                let i = self.fcalc1(0x27, q, Some(q));
                let Ev::F(i) = i else { unreachable!() };
                let p = self.fop2("__zxc_fmul", y, i, Some(i));
                let Ev::F(p) = p else { unreachable!() };
                self.fop2("__zxc_fsub", x, p, dst)
            }
            _ => unreachable!(),
        }
    }

    /// A Fixed binary operator (arithmetic).
    fn fixed_binary(&mut self, op: BinOp, a: Ev, b: Ev, l: Loc) -> Ev {
        let x = self.fixed_of(a, l);
        let y = self.fixed_of(b, l);
        let v = match op {
            BinOp::Add => self.b.bin(IBin::Add, x, y),
            BinOp::Sub => self.b.bin(IBin::Sub, x, y),
            BinOp::Mul | BinOp::Div => {
                // The second operand through memory (the routines take
                // 64 bits of input).
                let t = self.ftemp();
                self.b.store(t, y, false);
                let name = if op == BinOp::Mul { "__zxc_fixmul" } else { "__zxc_fixdiv" };
                self.call_rt(name, vec![x, t]).unwrap()
            }
            BinOp::Mod => {
                let ax = self.abs(x, Ty::I32);
                let ay = self.abs(y, Ty::I32);
                self.b.bin(IBin::URem, ax, ay)
            }
            _ => unreachable!(),
        };
        Ev::I(v, T::Fixed)
    }

    /// Compare Floats as the ROM does (the sign of a subtraction).
    fn fcompare(&mut self, op: BinOp, a: Ev, b: Ev, l: Loc) -> Value {
        if let Some(c) = self.dn_compare(op, &a, &b) {
            return c;
        }
        let x = self.float_of(a, l);
        let y = self.float_of(b, l);
        // (operands swapped?, the sign class compared, equal?)
        let (swap, k, eq) = match op {
            BinOp::Gt => (false, 1, true),
            BinOp::Lt => (true, 1, true),
            BinOp::Eq => (false, 0, true),
            BinOp::Ne => (false, 0, false),
            BinOp::Le => (false, 1, false),
            _ => (true, 1, false),
        };
        let (p, q) = if swap { (y, x) } else { (x, y) };
        let r = self.call_rt("__zxc_fcmp", vec![p, q]).unwrap();
        let kv = self.b.iconst(Ty::I8, k);
        self.b.cmp(if eq { CmpOp::Eq } else { CmpOp::Ne }, r, kv)
    }

    /// Store a number into a Float at `dst` (computing straight into it
    /// where the last operation allows).
    fn store_float(&mut self, e: &Expr, dst: Value) {
        if let Some(ev) = self.expr_into(e, dst) {
            if let Ev::F(p) = ev {
                self.fcopy(dst, p);
            } else if let Ev::N(d) = ev {
                self.dn_store(d, dst);
            } else {
                let p = self.float_of(ev, e.loc());
                self.fcopy(dst, p);
            }
        }
    }

    /// Evaluate a Float expression whose last operation can write to
    /// `dst` (then `None`); else the value.
    fn expr_into(&mut self, e: &Expr, dst: Value) -> Option<Ev> {
        if self.tc().konst(e).is_some() {
            return Some(self.expr(e));
        }
        if let Some(r) = self.tc().regroup(e) {
            return self.expr_into(&r, dst);
        }
        let l = e.loc();
        match e {
            Expr::Binary(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Pow), a, b, _)
                if self.tc().ty(e) == Some(T::Float) && !(is_rnd(a) || is_rnd(b)) =>
            {
                let av = self.expr(a);
                let bv = self.expr(b);
                if matches!(av, Ev::Bad) || matches!(bv, Ev::Bad) {
                    return None;
                }
                self.fbinary(*op, av, bv, l, Some(dst));
                None
            }
            Expr::Unary(UnOp::Neg, a, _) if self.tc().ty(a) == Some(T::Float) => {
                let av = self.expr(a);
                let x = self.float_of(av, l);
                self.call_rt("__zxc_fneg", vec![dst, x]);
                None
            }
            Expr::Index(n, _, _)
                if self.var(n).is_none()
                    && !self.cx.funcs.contains_key(&self.cx.key(n))
                    && calc_literal(&n.to_ascii_uppercase()).is_some()
                    && args_of(e).len() == 1 =>
            {
                let lit = calc_literal(&n.to_ascii_uppercase()).unwrap();
                let Arg::E(a) = &args_of(e)[0] else { return Some(self.expr(e)) };
                let av = self.expr(a);
                let x = self.float_of(av, l);
                self.fcalc1(lit, x, Some(dst));
                None
            }
            _ => Some(self.expr(e)),
        }
    }
}

// ---------------------------------------------------------------- Float demotion

/// The integer type holding `lo..=hi` (a demoted Float): unsigned when
/// it can be (cheaper compares).
fn dn_type(lo: i64, hi: i64) -> T {
    if lo >= 0 && hi <= 65535 {
        T::U16
    } else if lo >= -32768 && hi <= 32767 {
        T::I16
    } else {
        T::I32
    }
}

impl Fx<'_, '_> {
    /// The range of a number that can stand for a whole Float exactly in
    /// demoted arithmetic: a demoted value, a whole constant, an 8- or
    /// 16-bit integer (which a Float operation would convert exactly).
    fn dn_range(&self, ev: &Ev) -> Option<(i64, i64)> {
        let e = crate::demote::EXACT;
        match ev {
            Ev::N(d) => Some((d.lo, d.hi)),
            Ev::K(n) => {
                let x = n.f();
                (x.fract() == 0.0 && x.abs() <= e as f64).then_some((x as i64, x as i64))
            }
            Ev::I(_, T::U8) => Some((0, 255)),
            Ev::I(_, T::I8) => Some((-128, 127)),
            Ev::I(_, T::U16) => Some((0, 65535)),
            Ev::I(_, T::I16) => Some((-32768, 32767)),
            _ => None,
        }
    }

    /// Such a number as an integer of IR type `ty` (its value modulo
    /// 2^bits: exact when the range fits).
    fn dn_value(&mut self, ev: &Ev, ty: Ty) -> Value {
        match ev {
            Ev::N(d) => self.b.resize(d.v, ty, d.t.signed()),
            Ev::K(n) => self.b.iconst(ty, n.f() as i64),
            Ev::I(v, t) => self.b.resize(*v, ty, t.signed()),
            _ => unreachable!("not a demoted number"),
        }
    }

    /// `a + b`, `a - b`, `a * b` of Floats, one of them demoted, as an
    /// integer: the ROM computes them exactly (normalised whole numbers
    /// whose results stay below 2^31: `demote` tests), so the result is
    /// the whole number whose normalised bytes `__zxc_ffromi` writes.
    fn dn_binary(&mut self, op: BinOp, a: &Ev, b: &Ev) -> Option<Ev> {
        if !matches!(a, Ev::N(_)) && !matches!(b, Ev::N(_)) {
            return None;
        }
        let ((al, ah), (bl, bh)) = (self.dn_range(a)?, self.dn_range(b)?);
        let (lo, hi, ir) = match op {
            BinOp::Add => (al + bl, ah + bh, IBin::Add),
            BinOp::Sub => (al - bh, ah - bl, IBin::Sub),
            BinOp::Mul => {
                let p = [al * bl, al * bh, ah * bl, ah * bh];
                (*p.iter().min().unwrap(), *p.iter().max().unwrap(), IBin::Mul)
            }
            _ => return None,
        };
        let e = crate::demote::EXACT;
        if lo < -e || hi > e {
            return None;
        }
        let t = dn_type(lo, hi);
        let x = self.dn_value(a, t.ir());
        let y = self.dn_value(b, t.ir());
        let v = self.b.bin(ir, x, y);
        Some(Ev::N(Dn { v, t, lo, hi, home: None }))
    }

    /// A comparison of Floats, one of them demoted, as an integer one
    /// (the ROM's subtraction of whole numbers below 2^31 is exact).
    fn dn_compare(&mut self, op: BinOp, a: &Ev, b: &Ev) -> Option<Value> {
        if !matches!(a, Ev::N(_)) && !matches!(b, Ev::N(_)) {
            return None;
        }
        let ((al, ah), (bl, bh)) = (self.dn_range(a)?, self.dn_range(b)?);
        let (lo, hi) = (al.min(bl), ah.max(bh));
        let t = dn_type(lo, hi);
        let x = self.dn_value(a, t.ir());
        let y = self.dn_value(b, t.ir());
        Some(self.b.cmp(cmp_op(op, t.signed()), x, y))
    }

    /// Write a demoted Float's 5 bytes at `dst`.
    fn dn_store(&mut self, d: Dn, dst: Value) {
        match d.home {
            Some(p) => self.fcopy(dst, p),
            None => self.dn_write(d.v, d.t, dst),
        }
    }

    /// The normalised Float of the integer `v` (of type `t`) at `dst`:
    /// what `__zxc_ffromi` writes (`__zxc_ffromu16`, `__zxc_ffromi16`:
    /// the same bytes from 16 bits, faster).
    fn dn_write(&mut self, v: Value, t: T, dst: Value) {
        match t {
            T::U16 => self.call_rt("__zxc_ffromu16", vec![v, dst]),
            T::I16 => self.call_rt("__zxc_ffromi16", vec![v, dst]),
            _ => {
                let v32 = self.b.resize(v, Ty::I32, t.signed());
                self.call_rt("__zxc_ffromi", vec![v32, dst])
            }
        };
    }
}

fn args_of(e: &Expr) -> &[Arg] {
    match e {
        Expr::Index(_, a, _) => a,
        _ => &[],
    }
}

fn cmp_op(op: BinOp, signed: bool) -> CmpOp {
    match (op, signed) {
        (BinOp::Eq, _) => CmpOp::Eq,
        (BinOp::Ne, _) => CmpOp::Ne,
        (BinOp::Lt, true) => CmpOp::Slt,
        (BinOp::Le, true) => CmpOp::Sle,
        (BinOp::Gt, true) => CmpOp::Sgt,
        (BinOp::Ge, true) => CmpOp::Sge,
        (BinOp::Lt, false) => CmpOp::Ult,
        (BinOp::Le, false) => CmpOp::Ule,
        (BinOp::Gt, false) => CmpOp::Ugt,
        _ => CmpOp::Uge,
    }
}
