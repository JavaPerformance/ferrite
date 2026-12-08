//! A csmith-style random program generator and a line-based reducer, for
//! differential testing against a host C compiler.
//!
//! Generated programs are portable between 16-bit-int zxc and a 32-bit-int
//! host compiled with `-fwrapv -funsigned-char`: every value is of a
//! fixed-width type and every operation is cast back to its type, so the
//! different promotions give the same low bits; comparisons cast both
//! operands to one type first; division and remainder are guarded
//! (helpers for variable divisors, non-zero constants otherwise); shift
//! counts are masked below the promoted width; array indexes are masked.
//! Expressions have no side effects (calls only as whole statements), so
//! evaluation order never matters. `main` returns `checksum()`, a 16-bit
//! hash of every global.

use std::fmt::Write;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03 | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len() as u64) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum T {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
}

const TYPES: [T; 6] = [T::I8, T::U8, T::I16, T::U16, T::I32, T::U32];

impl T {
    fn name(self) -> &'static str {
        match self {
            T::I8 => "int8_t",
            T::U8 => "uint8_t",
            T::I16 => "int16_t",
            T::U16 => "uint16_t",
            T::I32 => "int32_t",
            T::U32 => "uint32_t",
        }
    }
    fn short(self) -> &'static str {
        match self {
            T::I8 => "i8",
            T::U8 => "u8",
            T::I16 => "i16",
            T::U16 => "u16",
            T::I32 => "i32",
            T::U32 => "u32",
        }
    }
    fn bits(self) -> u32 {
        match self {
            T::I8 | T::U8 => 8,
            T::I16 | T::U16 => 16,
            T::I32 | T::U32 => 32,
        }
    }
    fn signed(self) -> bool {
        matches!(self, T::I8 | T::I16 | T::I32)
    }
    /// Shift-count mask: below the promoted width on both targets.
    fn shift_mask(self) -> u32 {
        if self.bits() == 32 { 31 } else { 15 }
    }
    /// An interesting constant of this type, as a C expression.
    fn constant(self, r: &mut Rng) -> String {
        let bits = self.bits();
        let raw: u64 = match r.below(6) {
            0 => r.below(4),
            1 => r.below(256),
            2 => (1u64 << (bits - 1)).wrapping_sub(r.below(3)),
            3 => u64::MAX - r.below(3),
            4 => 1u64 << r.below(bits as u64),
            _ => r.next(),
        };
        let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
        let u = raw & mask;
        let v: i64 = if self.signed() && u >> (bits - 1) & 1 == 1 { u as i64 - (1i64 << bits) } else { u as i64 };
        if v < 0 {
            // `-2147483648` is not a constant of 32-bit types: write MIN as -MAX-1.
            format!("(({})({} - 1))", self.name(), v + 1)
        } else {
            format!("(({}){}{})", self.name(), v, if v > 0x7FFF_FFFF { "u" } else { "" })
        }
    }
}

#[derive(Clone)]
struct Var {
    name: String,
    ty: T,
    /// Array length (power of two) for arrays.
    len: Option<u32>,
    vol: bool,
}

struct Func {
    name: String,
    ret: T,
    params: Vec<T>,
}

struct Gen {
    r: Rng,
    out: String,
    globals: Vec<Var>,
    funcs: Vec<Func>,
    /// In the current function: locals and params (writable), loop
    /// counters (read-only).
    locals: Vec<Var>,
    counters: Vec<String>,
    loop_depth: u32,
    stmts_left: i32,
    nlocal: u32,
    /// Instances of `struct S` (globals s0, s1), and its field types.
    struct_insts: u32,
    struct_fields: Vec<T>,
    /// Type of smix's second parameter.
    smix_ty: T,
    /// M6 features: bit-fields in `struct S`, designated initialisers.
    m6: bool,
    /// The bit-fields (`s0.f1`): no `*&` of them.
    bitfields: Vec<String>,
}

/// A random, deterministic, host-portable C program for `seed`.
pub fn generate(seed: u64) -> String {
    generate_with(seed, false)
}

/// [`generate`] with the M6 features: bit-fields in the struct (widths
/// whose promotions agree with a 32-bit host: 8- and 16-bit types any
/// width, int32_t 17-32 bits, uint32_t 32) and designated initialisers
/// (struct members and array elements in random order, some left out).
/// The same seed gives a different program than [`generate`].
pub fn generate_m6(seed: u64) -> String {
    generate_with(seed, true)
}

fn generate_with(seed: u64, m6: bool) -> String {
    let mut g = Gen {
        r: Rng::new(seed),
        out: String::new(),
        globals: Vec::new(),
        funcs: Vec::new(),
        locals: Vec::new(),
        counters: Vec::new(),
        loop_depth: 0,
        stmts_left: 0,
        nlocal: 0,
        struct_insts: 0,
        struct_fields: Vec::new(),
        smix_ty: T::U8,
        m6,
        bitfields: Vec::new(),
    };
    g.program(seed);
    g.out
}

impl Gen {
    fn line(&mut self, indent: u32, s: &str) {
        for _ in 0..indent {
            self.out.push_str("    ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn program(&mut self, seed: u64) {
        let _ = writeln!(self.out, "/* zxc_c::fuzz::generate{}({seed}) */", if self.m6 { "_m6" } else { "" });
        self.out.push_str("#include <stdint.h>\n\n");
        // Guarded division helpers.
        for t in TYPES {
            let (n, s) = (t.name(), t.short());
            let guard = if t == T::I32 { " || (a == INT32_MIN && b == -1)" } else { "" };
            let _ = writeln!(self.out, "static {n} safe_div_{s}({n} a, {n} b) {{ return (b == 0{guard}) ? a : ({n})(a / b); }}");
            let _ = writeln!(self.out, "static {n} safe_mod_{s}({n} a, {n} b) {{ return (b == 0{guard}) ? a : ({n})(a % b); }}");
        }
        self.out.push('\n');
        // Globals.
        let n = 3 + self.r.below(8);
        for i in 0..n {
            let ty = *self.r.pick(&TYPES);
            let name = format!("g{i}");
            if self.r.chance(25) {
                let len = 1u32 << (1 + self.r.below(3));
                let mut vals: Vec<String> = (0..len).map(|_| ty.constant(&mut self.r)).collect();
                if self.m6 && self.r.chance(50) {
                    vals = self.designated(vals.into_iter().enumerate().map(|(i, v)| (format!("[{i}]"), v)).collect());
                }
                let vol = self.r.chance(10);
                let v = if vol { "volatile " } else { "" };
                let _ = writeln!(self.out, "static {v}{} {name}[{len}] = {{ {} }};", ty.name(), vals.join(", "));
                self.globals.push(Var { name, ty, len: Some(len), vol });
            } else {
                let init = if self.r.chance(80) { format!(" = {}", ty.constant(&mut self.r)) } else { String::new() };
                let vol = self.r.chance(10);
                let v = if vol { "volatile " } else { "" };
                let _ = writeln!(self.out, "{v}{} {name}{init};", ty.name());
                self.globals.push(Var { name, ty, len: None, vol });
            }
        }
        // A struct type with one or two instances (copied whole, passed and
        // returned by value).
        if self.r.chance(50) {
            let nf = 2 + self.r.below(3);
            self.struct_fields = (0..nf).map(|_| *self.r.pick(&TYPES)).collect();
            let widths: Vec<Option<u64>> = if self.m6 {
                let fts = self.struct_fields.clone();
                fts.iter().map(|&t| self.bitfield_width(t)).collect()
            } else {
                vec![None; nf as usize]
            };
            let fields: Vec<String> = self
                .struct_fields
                .iter()
                .zip(&widths)
                .enumerate()
                .map(|(j, (t, w))| match w {
                    Some(w) => format!("{} f{j}:{w};", t.name()),
                    None => format!("{} f{j};", t.name()),
                })
                .collect();
            let _ = writeln!(self.out, "struct S {{ {} }};", fields.join(" "));
            self.struct_insts = 1 + self.r.below(2) as u32;
            for k in 0..self.struct_insts {
                let fts = self.struct_fields.clone();
                let mut inits: Vec<String> = fts.iter().map(|t| t.constant(&mut self.r)).collect();
                if self.m6 && self.r.chance(60) {
                    inits = self.designated(inits.into_iter().enumerate().map(|(j, v)| (format!(".f{j}"), v)).collect());
                }
                let _ = writeln!(self.out, "struct S s{k} = {{ {} }};", inits.join(", "));
                for (j, &t) in fts.iter().enumerate() {
                    self.globals.push(Var { name: format!("s{k}.f{j}"), ty: t, len: None, vol: false });
                    if widths[j].is_some() {
                        self.bitfields.push(format!("s{k}.f{j}"));
                    }
                }
            }
            let j = self.r.below(nf) as usize;
            let t = self.struct_fields[j];
            let _ = writeln!(
                self.out,
                "static struct S smix(struct S a, {n} k) {{ a.f{j} = ({n})(a.f{j} + k); return a; }}",
                n = t.name()
            );
            self.smix_ty = t;
        }
        self.out.push('\n');
        // Functions; each may call the ones before it.
        let nf = 1 + self.r.below(4);
        for i in 0..nf {
            self.function(i as usize);
        }
        // Checksum over every global.
        self.out.push_str("uint16_t checksum(void)\n{\n    uint16_t h = 0;\n    int16_t i;\n");
        let globals = self.globals.clone();
        for v in &globals {
            let mix = |e: &str, t: T| -> String {
                if t.bits() == 32 { format!("(uint16_t)({e} ^ ({e} >> 16))") } else { format!("(uint16_t){e}") }
            };
            match v.len {
                Some(len) => {
                    let e = format!("{}[i]", v.name);
                    let _ = writeln!(self.out, "    for (i = 0; i < {len}; i++)\n        h = (uint16_t)(h * 31u + {});", mix(&e, v.ty));
                }
                None => {
                    let _ = writeln!(self.out, "    h = (uint16_t)(h * 31u + {});", mix(&v.name, v.ty));
                }
            }
        }
        self.out.push_str("    return h;\n}\n\n");
        // main calls every function.
        self.out.push_str("int main(void)\n{\n");
        let calls: Vec<(String, Vec<T>, T)> = self.funcs.iter().map(|f| (f.name.clone(), f.params.clone(), f.ret)).collect();
        self.locals.clear();
        self.counters.clear();
        for (name, params, _) in calls {
            let reps = 1 + self.r.below(2);
            for _ in 0..reps {
                let args: Vec<String> = params.iter().map(|&t| self.expr(t, 2)).collect();
                let call = format!("{name}({})", args.join(", "));
                if self.r.chance(50) {
                    let lhs = self.call_target();
                    self.line(1, &format!("{lhs} = {call};"));
                } else {
                    self.line(1, &format!("{call};"));
                }
            }
        }
        self.out.push_str("    return checksum();\n}\n");
    }

    fn function(&mut self, idx: usize) {
        let ret = *self.r.pick(&TYPES);
        let np = self.r.below(5) as usize;
        let params: Vec<T> = (0..np).map(|_| *self.r.pick(&TYPES)).collect();
        let name = format!("f{idx}");
        let plist: Vec<String> = params.iter().enumerate().map(|(i, t)| format!("{} p{i}", t.name())).collect();
        let plist = if plist.is_empty() { "void".to_string() } else { plist.join(", ") };
        let st = if self.r.chance(50) { "static " } else { "" };
        let _ = writeln!(self.out, "{st}{} {name}({plist})\n{{", ret.name());
        self.locals = params.iter().enumerate().map(|(i, &t)| Var { name: format!("p{i}"), ty: t, len: None, vol: false }).collect();
        self.counters.clear();
        self.nlocal = 0;
        self.loop_depth = 0;
        let _ = writeln!(self.out, "    int16_t i0 = 0, i1 = 0;");
        let nl = 1 + self.r.below(3);
        for _ in 0..nl {
            let t = *self.r.pick(&TYPES);
            let e = self.expr(t, 2);
            let n = format!("l{}", self.nlocal);
            self.nlocal += 1;
            self.line(1, &format!("{} {n} = {e};", t.name()));
            self.locals.push(Var { name: n, ty: t, len: None, vol: false });
        }
        if self.r.chance(40) {
            // A pointer to a global scalar or array element.
            let cands: Vec<Var> = self.globals.iter().filter(|v| !v.vol && !self.bitfields.contains(&v.name)).cloned().collect();
            if !cands.is_empty() {
                let v = self.r.pick(&cands).clone();
                let place = match v.len {
                    Some(len) => format!("{}[{}]", v.name, self.r.below(len as u64)),
                    None => v.name.clone(),
                };
                let n = format!("q{}", self.nlocal);
                self.nlocal += 1;
                self.line(1, &format!("{} *{n} = &{place};", v.ty.name()));
                self.locals.push(Var { name: format!("(*{n})"), ty: v.ty, len: None, vol: false });
            }
        }
        if self.r.chance(30) {
            let t = *self.r.pick(&TYPES);
            let len = 1u32 << (1 + self.r.below(2));
            let n = format!("l{}", self.nlocal);
            self.nlocal += 1;
            let vals: Vec<String> = (0..len).map(|_| self.expr(t, 1)).collect();
            self.line(1, &format!("{} {n}[{len}] = {{ {} }};", t.name(), vals.join(", ")));
            self.locals.push(Var { name: n, ty: t, len: Some(len), vol: false });
        }
        self.stmts_left = 12 + self.r.below(14) as i32;
        // Top level: calls allowed.
        while self.stmts_left > 0 {
            self.stmt(1, idx, true);
        }
        let e = self.expr(ret, 3);
        self.line(1, &format!("return {e};"));
        self.out.push_str("}\n\n");
        self.funcs.push(Func { name, ret, params });
    }

    /// A writable place: (lvalue text, type).
    fn target(&mut self) -> (String, T) {
        let use_local = !self.locals.is_empty() && self.r.chance(50);
        let v = if use_local { self.r.pick(&self.locals).clone() } else { self.r.pick(&self.globals).clone() };
        (self.lvalue_of(&v), v.ty)
    }

    /// A place whose address does not depend on what a call changes
    /// (constant array index): the left side of `x = f(...)`.
    fn call_target(&mut self) -> String {
        let use_local = !self.locals.is_empty() && self.r.chance(50);
        let v = if use_local { self.r.pick(&self.locals).clone() } else { self.r.pick(&self.globals).clone() };
        match v.len {
            Some(len) => format!("{}[{}]", v.name, self.r.below(len as u64)),
            None => v.name,
        }
    }

    fn lvalue_of(&mut self, v: &Var) -> String {
        match v.len {
            Some(len) => {
                let i = self.index(len);
                format!("{}[{i}]", v.name)
            }
            None => v.name.clone(),
        }
    }

    fn index(&mut self, len: u32) -> String {
        if self.r.chance(40) {
            return self.r.below(len as u64).to_string();
        }
        let t = *self.r.pick(&TYPES);
        let e = self.leaf(t);
        format!("(uint16_t){e} & {}", len - 1)
    }

    fn stmt(&mut self, ind: u32, fidx: usize, top: bool) {
        self.stmts_left -= 1;
        let k = self.r.below(100);
        match k {
            0..=34 => {
                let (lhs, t) = self.target();
                let et = if self.r.chance(75) { t } else { *self.r.pick(&TYPES) };
                let e = self.expr(et, 3);
                self.line(ind, &format!("{lhs} = {e};"));
            }
            35..=49 => {
                let (lhs, t) = self.target();
                let op = *self.r.pick(&["+=", "-=", "*=", "&=", "|=", "^="]);
                let e = self.expr(t, 2);
                self.line(ind, &format!("{lhs} {op} {e};"));
            }
            50..=54 => {
                let (lhs, _) = self.target();
                let op = *self.r.pick(&["++", "--"]);
                if self.r.chance(50) {
                    self.line(ind, &format!("{lhs}{op};"));
                } else {
                    self.line(ind, &format!("{op}{lhs};"));
                }
            }
            55..=66 if ind < 4 => {
                let t = *self.r.pick(&TYPES);
                let c = self.expr(t, 2);
                self.line(ind, &format!("if ({c}) {{"));
                self.block(ind + 1, fidx);
                if self.r.chance(50) {
                    self.line(ind, "} else {");
                    self.block(ind + 1, fidx);
                }
                self.line(ind, "}");
            }
            67..=76 if self.loop_depth < 2 && ind < 4 => {
                let c = format!("i{}", self.loop_depth);
                let n = 1 + self.r.below(5);
                self.loop_depth += 1;
                self.counters.push(c.clone());
                if self.r.chance(70) {
                    self.line(ind, &format!("for ({c} = 0; {c} < {n}; {c}++) {{"));
                    self.block(ind + 1, fidx);
                    if self.r.chance(20) {
                        let t = *self.r.pick(&TYPES);
                        let e = self.expr(t, 1);
                        let kw = if self.r.chance(50) { "break" } else { "continue" };
                        self.line(ind + 1, &format!("if ({e}) {kw};"));
                    }
                    self.line(ind, "}");
                } else {
                    self.line(ind, &format!("{c} = 0;"));
                    self.line(ind, "do {");
                    self.block(ind + 1, fidx);
                    self.line(ind, &format!("}} while (++{c} < {n});"));
                }
                self.counters.pop();
                self.loop_depth -= 1;
            }
            77..=84 if ind < 4 => {
                let t = *self.r.pick(&TYPES);
                let e = self.expr(t, 2);
                self.line(ind, &format!("switch ((uint8_t){e} & 7) {{"));
                let ncases = 1 + self.r.below(4);
                let mut used = Vec::new();
                for _ in 0..ncases {
                    let v = self.r.below(8);
                    if used.contains(&v) {
                        continue;
                    }
                    used.push(v);
                    self.line(ind, &format!("case {v}:"));
                    self.block(ind + 1, fidx);
                    if self.r.chance(70) {
                        self.line(ind + 1, "break;");
                    }
                }
                if self.r.chance(60) {
                    self.line(ind, "default:");
                    self.block(ind + 1, fidx);
                }
                self.line(ind, "}");
            }
            85..=94 if top && fidx > 0 => {
                let callee = self.r.below(fidx as u64) as usize;
                let params = self.funcs[callee].params.clone();
                let name = self.funcs[callee].name.clone();
                let args: Vec<String> = params.iter().map(|&t| self.expr(t, 2)).collect();
                let call = format!("{name}({})", args.join(", "));
                if self.r.chance(70) {
                    let lhs = self.call_target();
                    self.line(ind, &format!("{lhs} = {call};"));
                } else {
                    self.line(ind, &format!("{call};"));
                }
            }
            95..=99 if self.struct_insts > 0 => {
                let a = self.r.below(self.struct_insts as u64);
                let b = self.r.below(self.struct_insts as u64);
                let t = self.smix_ty;
                match self.r.below(3) {
                    0 => self.line(ind, &format!("s{a} = s{b};")),
                    1 => {
                        let k = self.expr(t, 2);
                        self.line(ind, &format!("s{a} = smix(s{b}, {k});"));
                    }
                    _ => {
                        let k = self.expr(t, 2);
                        let j = self.r.below(self.struct_fields.len() as u64);
                        let lhs = self.call_target();
                        self.line(ind, &format!("{lhs} = smix(s{b}, {k}).f{j};"));
                    }
                }
            }
            _ => {
                // Through a pointer.
                let (lhs, t) = self.target();
                let e = self.expr(t, 2);
                if self.bitfields.contains(&lhs) {
                    self.line(ind, &format!("{lhs} = {e};"));
                } else {
                    self.line(ind, &format!("*&{lhs} = {e};"));
                }
            }
        }
    }

    /// A bit-field width for a field of type `t` (M6), or none.
    fn bitfield_width(&mut self, t: T) -> Option<u64> {
        if !self.r.chance(60) {
            return None;
        }
        match t {
            T::I8 | T::U8 => Some(1 + self.r.below(8)),
            T::I16 | T::U16 => Some(1 + self.r.below(16)),
            T::I32 => Some(17 + self.r.below(16)),
            T::U32 => Some(32),
        }
    }

    /// Designated initialiser items (designator, value) in a random
    /// order, some left out (zero), some written positionally after
    /// the item before them.
    fn designated(&mut self, items: Vec<(String, String)>) -> Vec<String> {
        let n = items.len();
        let mut order: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = self.r.below(i as u64 + 1) as usize;
            order.swap(i, j);
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i < n {
            let k = order[i];
            if self.r.chance(20) {
                i += 1;
                continue;
            }
            out.push(format!("{} = {}", items[k].0, items[k].1));
            // The next element positionally (overriding a designated one
            // when it comes later is also fine: the last one wins).
            if k + 1 < n && self.r.chance(30) {
                out.push(items[k + 1].1.clone());
            }
            i += 1;
        }
        if out.is_empty() {
            out.push(format!("{} = {}", items[0].0, items[0].1));
        }
        out
    }

    fn block(&mut self, ind: u32, fidx: usize) {
        let n = 1 + self.r.below(3);
        for _ in 0..n {
            self.stmt(ind, fidx, false);
        }
    }

    fn leaf(&mut self, t: T) -> String {
        let k = self.r.below(10);
        if k < 3 {
            return t.constant(&mut self.r);
        }
        if k < 4 && !self.counters.is_empty() {
            let c = self.r.pick(&self.counters).clone();
            return format!("(({}){c})", t.name());
        }
        let use_local = !self.locals.is_empty() && self.r.chance(50);
        let v = if use_local { self.r.pick(&self.locals).clone() } else { self.r.pick(&self.globals).clone() };
        let lv = match v.len {
            Some(len) => {
                let i = if self.r.chance(50) { self.r.below(len as u64).to_string() } else { format!("(uint16_t){} & {}", self.leaf_simple(), len - 1) };
                format!("{}[{i}]", v.name)
            }
            None => v.name.clone(),
        };
        if v.ty == t { lv } else { format!("(({}){lv})", t.name()) }
    }

    /// A scalar variable or constant (for array indexes inside leaves).
    fn leaf_simple(&mut self) -> String {
        let scalars: Vec<Var> = self.locals.iter().chain(self.globals.iter()).filter(|v| v.len.is_none()).cloned().collect();
        if scalars.is_empty() || self.r.chance(30) {
            return self.r.below(16).to_string();
        }
        self.r.pick(&scalars).name.clone()
    }

    /// An expression whose value has type `t` (always cast back to `t`).
    fn expr(&mut self, t: T, depth: u32) -> String {
        if depth == 0 || self.r.chance(25) {
            return self.leaf(t);
        }
        let n = t.name();
        let d = depth - 1;
        match self.r.below(20) {
            0..=1 => {
                let op = *self.r.pick(&["-", "~", "!"]);
                let a = self.expr(t, d);
                format!("(({n})({op}{a}))")
            }
            2..=8 => {
                let op = *self.r.pick(&["+", "-", "*", "&", "|", "^", "+", "-"]);
                let a = self.expr(t, d);
                let b = self.expr(t, d);
                format!("(({n})({a} {op} {b}))")
            }
            9..=10 => {
                let a = self.expr(t, d);
                let b = self.expr(t, d);
                let f = if self.r.chance(50) { "div" } else { "mod" };
                format!("safe_{f}_{}({a}, {b})", t.short())
            }
            11 => {
                let a = self.expr(t, d);
                let c = 1 + self.r.below(9);
                let op = *self.r.pick(&["/", "%"]);
                format!("(({n})({a} {op} ({n}){c}))")
            }
            12..=13 => {
                let a = self.expr(t, d);
                let st = *self.r.pick(&TYPES);
                let b = self.expr(st, d);
                let op = *self.r.pick(&["<<", ">>"]);
                format!("(({n})({a} {op} ({b} & {})))", t.shift_mask())
            }
            14..=16 => {
                let ct = *self.r.pick(&TYPES);
                let c = ct.name();
                let a = self.expr(ct, d);
                let b = self.expr(ct, d);
                let op = *self.r.pick(&["<", "<=", ">", ">=", "==", "!="]);
                format!("(({n})(({c}){a} {op} ({c}){b}))")
            }
            17 => {
                let ta = *self.r.pick(&TYPES);
                let tb = *self.r.pick(&TYPES);
                let a = self.expr(ta, d);
                let b = self.expr(tb, d);
                let op = *self.r.pick(&["&&", "||"]);
                format!("(({n})({a} {op} {b}))")
            }
            18 => {
                let tc = *self.r.pick(&TYPES);
                let c = self.expr(tc, d);
                let a = self.expr(t, d);
                let b = self.expr(t, d);
                format!("(({n})({c} ? {a} : {b}))")
            }
            _ => {
                // A conversion from another type.
                let s = *self.r.pick(&TYPES);
                let a = self.expr(s, d);
                format!("(({n}){a})")
            }
        }
    }
}

/// Shrink `src` while `still_fails` holds: delta debugging over lines,
/// then simplification of expressions on the remaining lines. The result
/// still fails (or is `src` itself if it never did).
pub fn reduce(src: &str, still_fails: &mut dyn FnMut(&str) -> bool) -> String {
    let mut lines: Vec<String> = src.lines().map(|s| s.to_string()).collect();
    let join = |l: &[String]| l.join("\n") + "\n";
    if !still_fails(&join(&lines)) {
        return src.to_string();
    }
    // ddmin over lines.
    let mut chunk = lines.len().div_ceil(2).max(1);
    loop {
        let mut i = 0;
        let mut progress = false;
        while i < lines.len() {
            let end = (i + chunk).min(lines.len());
            let mut cand = lines.clone();
            cand.drain(i..end);
            if !cand.is_empty() && still_fails(&join(&cand)) {
                lines = cand;
                progress = true;
            } else {
                i += chunk;
            }
        }
        if chunk == 1 && !progress {
            break;
        }
        if !progress {
            chunk = chunk.div_ceil(2);
        }
    }
    // Simplify: replace parenthesised subexpressions by 0 or by one operand.
    let mut changed = true;
    while changed {
        changed = false;
        for li in 0..lines.len() {
            let mut k = 0;
            while k < lines[li].len() {
                let line = lines[li].clone();
                if line.as_bytes()[k] != b'(' {
                    k += 1;
                    continue;
                }
                let Some(close) = matching(&line, k) else {
                    k += 1;
                    continue;
                };
                let mut done = false;
                for rep in ["0", "1"] {
                    let cand_line = format!("{}{rep}{}", &line[..k], &line[close + 1..]);
                    let mut cand = lines.clone();
                    cand[li] = cand_line;
                    if cand[li] != line && still_fails(&join(&cand)) {
                        lines = cand;
                        changed = true;
                        done = true;
                        break;
                    }
                }
                if !done {
                    k += 1;
                }
            }
        }
    }
    join(&lines)
}

fn matching(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s.bytes().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_varied() {
        assert_eq!(generate(7), generate(7));
        assert_ne!(generate(7), generate(8));
        assert!(generate(1).contains("uint16_t checksum(void)"));
    }

    #[test]
    fn reducer_keeps_the_failure() {
        let src = "a\nb\nKEEP (x + (y * 2))\nc\nd\n";
        let r = reduce(src, &mut |s| s.contains("KEEP"));
        assert_eq!(r, "KEEP 0\n");
    }
}
