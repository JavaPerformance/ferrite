//! A generator of typed BASIC programs for differential testing against
//! zxbc (integers and strings; [`program_float`]: Float and Fixed). Every program is
//! valid B1, terminates quickly, prints some values and leaves its
//! results in global variables `v0`..`vN` (compared by the harness).

/// A small deterministic random number generator (xorshift64*).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }
    pub fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

const TYPES: &[(&str, i64, i64)] = &[
    ("UByte", 0, 255),
    ("Byte", -128, 127),
    ("UInteger", 0, 65535),
    ("Integer", -32768, 32767),
    ("ULong", 0, 4_294_967_295),
    ("Long", -2_147_483_648, 2_147_483_647),
];

struct Gen {
    r: Rng,
    vars: Vec<(String, usize)>,
    strs: Vec<String>,
    out: String,
    /// Generating a shift count: no `x OR <constant>` (zxbc 1.19.0
    /// shifts an expression by such a count to 0; basic_oracle
    /// `shift_by_a_true_or_count`).
    in_count: bool,
}

impl Gen {
    fn konst(&mut self, ty: usize) -> i64 {
        let (_, lo, hi) = TYPES[ty];
        match self.r.below(4) {
            0 => lo,
            1 => hi,
            2 => (self.r.below(21) as i64) - 10,
            _ => lo + (self.r.next_u64() % ((hi - lo) as u64 + 1)) as i64,
        }
        .clamp(lo, hi)
    }

    fn lit(&mut self) -> String {
        let v = match self.r.below(3) {
            0 => self.r.below(10) as i64,
            1 => self.r.below(256) as i64,
            _ => self.r.below(70000) as i64,
        };
        v.to_string()
    }

    /// An integer expression with at least one variable.
    fn expr(&mut self, depth: u32) -> String {
        if depth == 0 || self.r.chance(30) {
            let (n, _) = self.vars[self.r.below(self.vars.len() as u64) as usize].clone();
            return n;
        }
        match self.r.below(12) {
            // zxbc's grammar takes NOT and bNOT only at their own level
            // (`1 + bNOT a` is a syntax error), so prefix operators are
            // parenthesised.
            0 => format!("(-({}))", self.expr(depth - 1)),
            1 => format!("(NOT ({}))", self.expr(depth - 1)),
            // zxbc 1.19.0 fails internally on bNOT of a truth value
            // (`KeyError: 'bnotbool'`), so the operand is a sum.
            2 => {
                let (v, _) = self.vars[self.r.below(self.vars.len() as u64) as usize].clone();
                format!("(bNOT ({v} + {}))", self.expr(depth - 1))
            }
            3 => {
                // A shift by a small count. Not a constant 0: zxbc 1.19.0
                // miscompiles a 16-bit shift by a constant 0 (basic_oracle.rs,
                // `shift_by_constant_zero`).
                let op = if self.r.chance(50) { "SHL" } else { "SHR" };
                let n = if self.r.chance(50) {
                    (1 + self.r.below(11)).to_string()
                } else {
                    let was = std::mem::replace(&mut self.in_count, true);
                    let c = self.expr(depth - 1);
                    self.in_count = was;
                    format!("(({c}) bAND 15)")
                };
                format!("(({}) {op} {n})", self.expr(depth - 1))
            }
            4 if !self.strs.is_empty() => {
                let s = self.strs[self.r.below(self.strs.len() as u64) as usize].clone();
                match self.r.below(3) {
                    0 => format!("LEN({s})"),
                    1 => format!("CODE({s})"),
                    _ => format!("({s} < \"m\")"),
                }
            }
            _ => {
                const OPS: &[&str] =
                    &["+", "-", "*", "/", "MOD", "=", "<>", "<", ">", "<=", ">=", "AND", "OR", "XOR", "bAND", "bOR", "bXOR"];
                let op = OPS[self.r.below(OPS.len() as u64) as usize];
                let a = self.expr(depth - 1);
                let b = if self.r.chance(30) && !(op == "OR" && self.in_count) { self.lit() } else { self.expr(depth - 1) };
                if self.r.chance(50) { format!("({a} {op} {b})") } else { format!("({b} {op} {a})") }
            }
        }
    }

    fn line(&mut self, s: &str, indent: usize) {
        for _ in 0..indent {
            self.out.push_str("    ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn stmt(&mut self, depth: u32, indent: usize) {
        let (v, _) = self.vars[self.r.below(self.vars.len() as u64) as usize].clone();
        match self.r.below(10) {
            0 if depth > 0 => {
                let c = self.expr(2);
                self.line(&format!("IF {c} THEN"), indent);
                self.stmt(depth - 1, indent + 1);
                if self.r.chance(50) {
                    self.line("ELSE", indent);
                    self.stmt(depth - 1, indent + 1);
                }
                self.line("END IF", indent);
            }
            1 if depth > 0 => {
                // One loop variable per nesting level.
                let n = self.r.below(5) + 1;
                self.line(&format!("FOR i{depth} = 1 TO {n}"), indent);
                self.stmt(depth - 1, indent + 1);
                self.line(&format!("NEXT i{depth}"), indent);
            }
            2 => {
                let e = self.expr(2);
                self.line(&format!("PRINT {e}; \" \";"), indent);
            }
            3 if !self.strs.is_empty() => {
                let s = self.strs[self.r.below(self.strs.len() as u64) as usize].clone();
                let e = self.expr(1);
                let rhs = match self.r.below(4) {
                    0 => format!("{s} + CHR$(65 + (({e}) bAND 15))"),
                    1 => format!("STR$({e})"),
                    2 => format!("{s}(1 TO 3) + \"x\""),
                    _ => format!("\"q\" + {s}"),
                };
                self.line(&format!("{s} = {rhs}"), indent);
            }
            _ => {
                let e = self.expr(3);
                self.line(&format!("{v} = {e}"), indent);
            }
        }
    }
}

/// A random program from `seed`.
pub fn program(seed: u64) -> String {
    let mut g = Gen { r: Rng::new(seed), vars: Vec::new(), strs: Vec::new(), out: String::new(), in_count: false };
    g.out.push_str(&format!("' generated program, seed {seed}\n"));
    g.out.push_str("DIM i1 AS UByte\nDIM i2 AS UByte\n");
    let n = 3 + g.r.below(4) as usize;
    for k in 0..n {
        let ty = g.r.below(TYPES.len() as u64) as usize;
        let v = g.konst(ty);
        g.out.push_str(&format!("DIM v{k} AS {} = {v}\n", TYPES[ty].0));
        g.vars.push((format!("v{k}"), ty));
    }
    if g.r.chance(60) {
        g.out.push_str("DIM s0 AS String = \"hello\"\n");
        g.strs.push("s0".into());
    }
    let m = 4 + g.r.below(8);
    for _ in 0..m {
        g.stmt(2, 0);
    }
    g.out.push_str("PRINT\n");
    for (v, _) in g.vars.clone() {
        g.out.push_str(&format!("PRINT {v}; \" \";\n"));
    }
    g.out
}

/// Float and Fixed (M6): a random program from `seed` mixing Float,
/// Fixed and integer variables: arithmetic, the maths functions,
/// conversions both ways, comparisons, PRINT of each. Divisors are kept
/// away from zero, SQR and LN get positive operands, and Fixed is never
/// divided (zxbc 1.19 divides through an imprecise reciprocal, which zxc
/// does not copy: DESIGN.md "M6 decisions"; a decimal literal is Fixed in
/// both, so `n / (ABS(0.3) + 0.5)` is a Fixed division). [`program`] is
/// unchanged.
pub fn program_float(seed: u64) -> String {
    let mut g = FGen { r: Rng::new(seed ^ 0xF10A7), out: String::new(), floats: 0, fixeds: 0, ints: Vec::new() };
    g.out.push_str(&format!("' generated Float program, seed {seed}\n"));
    g.out.push_str("DIM i1 AS UByte\nDIM i2 AS UByte\n");
    g.floats = 2 + g.r.below(3) as usize;
    for k in 0..g.floats {
        let v = g.flit();
        g.out.push_str(&format!("DIM f{k} AS Float = {v}\n"));
    }
    g.fixeds = g.r.below(3) as usize;
    for k in 0..g.fixeds {
        let v = (g.r.below(2001) as i64 - 1000) as f64 / 8.0;
        g.out.push_str(&format!("DIM x{k} AS Fixed = {v}\n"));
    }
    for k in 0..2 + g.r.below(2) as usize {
        let (t, v) = match g.r.below(3) {
            0 => ("Integer", g.r.below(2001) as i64 - 1000),
            1 => ("Long", g.r.below(200001) as i64 - 100000),
            _ => ("UByte", g.r.below(256) as i64),
        };
        g.out.push_str(&format!("DIM n{k} AS {t} = {v}\n"));
        g.ints.push((format!("n{k}"), t));
    }
    for _ in 0..4 + g.r.below(8) {
        g.stmt(2, 0);
    }
    g.out.push_str("PRINT\n");
    for k in 0..g.floats {
        g.out.push_str(&format!("PRINT f{k}\n"));
    }
    for k in 0..g.fixeds {
        g.out.push_str(&format!("PRINT x{k}\n"));
    }
    for (n, _) in g.ints.clone() {
        g.out.push_str(&format!("PRINT {n}\n"));
    }
    g.out
}

struct FGen {
    r: Rng,
    out: String,
    floats: usize,
    fixeds: usize,
    ints: Vec<(String, &'static str)>,
}

impl FGen {
    fn flit(&mut self) -> String {
        match self.r.below(6) {
            0 => format!("{}", self.r.below(10)),
            1 => format!("{}.{}", self.r.below(100), self.r.below(1000)),
            2 => format!("-{}.{}", self.r.below(50), 1 + self.r.below(99)),
            3 => format!("0.{}", 1 + self.r.below(999)),
            4 => format!("{}e{}", 1 + self.r.below(9), self.r.below(7) as i64 - 3),
            _ => format!("{}", self.r.below(70000)),
        }
    }

    fn fvar(&mut self) -> String {
        format!("f{}", self.r.below(self.floats as u64))
    }

    /// A Float expression; constants only when `k`. zxbc's optimiser
    /// regroups the constants of a `+`/`*` chain (`(n * PI) * (m * PI)` is
    /// computed as `n * m * PI²`, another last bit), which zxc does not
    /// copy (DESIGN.md "M6 decisions"), so a chain has at most one
    /// operand with constants.
    fn fexpr(&mut self, depth: u32, k: bool) -> String {
        if depth == 0 || self.r.chance(25) {
            return match self.r.below(6) {
                0 if k => self.flit(),
                1 if self.fixeds > 0 => format!("x{}", self.r.below(self.fixeds as u64)),
                2 if !self.ints.is_empty() => self.ints[self.r.below(self.ints.len() as u64) as usize].0.clone(),
                _ => self.fvar(),
            };
        }
        let a = self.fexpr(depth - 1, k);
        match self.r.below(13) {
            0 => format!("SIN({a})"),
            1 => format!("COS({a})"),
            2 => format!("ABS({a})"),
            3 => format!("INT({a})"),
            4 => format!("SGN({a})"),
            5 => format!("SQR(ABS({a}))"),
            6 => format!("ATN({a})"),
            7 => format!("LN(ABS({a}) + 1)"),
            // A literal-only divisor is Fixed in both compilers (see above):
            // the CAST keeps the division a Float one.
            8 => format!("(({a}) / CAST(Float, ABS({}) + 0.5))", self.fexpr(depth - 1, false)),
            9 => format!("(-({a}))"),
            _ => {
                let op = ["+", "-", "*"][self.r.below(3) as usize];
                let b = self.fexpr(depth - 1, false);
                if self.r.chance(50) { format!("(({a}) {op} ({b}))") } else { format!("(({b}) {op} ({a}))") }
            }
        }
    }

    /// A Fixed expression (no division).
    fn xexpr(&mut self, depth: u32) -> String {
        let leaf = |g: &mut FGen| match g.r.below(3) {
            0 => format!("{}", (g.r.below(801) as i64 - 400) as f64 / 16.0),
            _ => format!("x{}", g.r.below(g.fixeds as u64)),
        };
        if depth == 0 || self.r.chance(30) {
            return leaf(self);
        }
        let op = ["+", "-", "*"][self.r.below(3) as usize];
        let (a, b) = (self.xexpr(depth - 1), self.xexpr(depth - 1));
        format!("(({a}) {op} ({b}))")
    }

    fn line(&mut self, s: &str, indent: usize) {
        for _ in 0..indent {
            self.out.push_str("    ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn stmt(&mut self, depth: u32, indent: usize) {
        match self.r.below(9) {
            0 if depth > 0 => {
                let (a, b) = (self.fexpr(1, true), self.fexpr(1, true));
                let op = ["<", ">", "<=", ">=", "=", "<>"][self.r.below(6) as usize];
                self.line(&format!("IF ({a}) {op} ({b}) THEN"), indent);
                self.stmt(depth - 1, indent + 1);
                if self.r.chance(50) {
                    self.line("ELSE", indent);
                    self.stmt(depth - 1, indent + 1);
                }
                self.line("END IF", indent);
            }
            1 if depth > 0 => {
                let n = self.r.below(4) + 1;
                self.line(&format!("FOR i{depth} = 1 TO {n}"), indent);
                self.stmt(depth - 1, indent + 1);
                self.line(&format!("NEXT i{depth}"), indent);
            }
            2 => {
                let e = self.fexpr(2, true);
                self.line(&format!("PRINT {e}"), indent);
            }
            3 if self.fixeds > 0 => {
                let k = self.r.below(self.fixeds as u64);
                let e = self.xexpr(2);
                self.line(&format!("x{k} = {e}"), indent);
            }
            4 if !self.ints.is_empty() => {
                // Float to an integer: kept in range (zxbc's rule for
                // out-of-range values is not a goal here).
                let (n, t) = self.ints[self.r.below(self.ints.len() as u64) as usize].clone();
                let e = self.fexpr(2, true);
                let m = if t == "UByte" { "200" } else { "1000" };
                self.line(&format!("{n} = INT(SIN({e}) * {m})"), indent);
                if t == "UByte" {
                    self.line(&format!("IF {n} > 200 THEN {n} = 0"), indent);
                }
            }
            _ => {
                // Bounded so that loops do not overflow the Float range.
                let v = self.fvar();
                let e = self.fexpr(3, true);
                let w = match self.r.below(3) {
                    0 => format!("ATN({e}) * 100"),
                    1 => format!("SIN({e}) * 1000"),
                    _ => e,
                };
                self.line(&format!("{v} = {w}"), indent);
                self.line(&format!("IF ABS({v}) > 1e6 THEN {v} = {v} / 1e6"), indent);
            }
        }
    }
}

/// Float demotion (M7, `demote.rs`): a random program from `seed` whose
/// FOR loops count with Float variables, over constant ranges that the
/// demotion takes (up, down, across zero, at the ends of 16 bits) and
/// ranges it must refuse (a fraction, a value past 16 bits, a counter
/// assigned or addressed in the body). The bodies use the counters as
/// Floats (sums, products, a SUB's Float parameter, PRINT) and as
/// integers (array indexes, POKE, comparisons, conversions to Long),
/// leave loops with EXIT FOR and GOTO, and the program prints every
/// variable at the end. [`program`] and [`program_float`] are unchanged.
pub fn program_demote(seed: u64) -> String {
    let mut g = DGen { r: Rng::new(seed ^ 0xDE40_7E), out: String::new(), active: Vec::new(), prints: 0, labels: 0, ended: false, dead: 0 };
    g.out.push_str(&format!("' generated Float-loop program, seed {seed}\n"));
    g.out.push_str("DIM c1, c2, c3 AS Float\nDIM s AS Float = 0\nDIM l AS Long = 0\nDIM a(40) AS UByte\n");
    let sub = g.r.chance(30);
    if sub {
        g.out.push_str("SUB addto(x AS Float)\n    s = s + x * 2\nEND SUB\n");
        g.out.push_str("SUB local(n AS UByte)\n    DIM q AS Float\n    FOR q = 1 TO 5\n        l = l + q * n\n    NEXT q\n    s = s + q\nEND SUB\n");
    }
    for _ in 0..2 + g.r.below(3) {
        if g.ended {
            break;
        }
        g.stmt(2, 0, sub);
    }
    g.out.push_str("PRINT\nPRINT c1; \" \"; c2; \" \"; c3\nPRINT s; \" \"; l\nPRINT a(0); \" \"; a(1); \" \"; a(40)\n");
    g.out
}

struct DGen {
    r: Rng,
    out: String,
    /// The counters of the loops around: (name, lowest, highest value
    /// in the body).
    active: Vec<(String, i64, i64)>,
    /// Numbers printed so far (the screen must not scroll).
    prints: u32,
    labels: u32,
    /// An END was written at the top level.
    ended: bool,
    /// Loops around that never run.
    dead: u32,
}

impl DGen {
    fn line(&mut self, s: &str, indent: usize) {
        for _ in 0..indent {
            self.out.push_str("    ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    /// A Float expression of the counter `c` (and maybe another); its
    /// magnitude stays below 2^19 (sums in a Long do not overflow).
    fn fexpr(&mut self, c: &str) -> String {
        let other = self.active.iter().map(|x| x.0.clone()).find(|n| n != c);
        let small = self.active.iter().find(|x| x.0 == c).is_some_and(|x| x.1 >= -500 && x.2 <= 500);
        match self.r.below(11) {
            0 => c.to_string(),
            1 => format!("{c} * {}", self.r.below(5) + 1),
            2 => format!("{c} - {}", self.r.below(100)),
            3 => format!("-{c}"),
            4 => format!("({c} + {}) * 0.5", self.r.below(3)),
            5 => format!("ABS({c})"),
            6 => format!("INT({c} / 3)"),
            7 => format!("SGN({c} - {})", self.r.below(10)),
            8 if other.is_some() => format!("({c} + {}) * 2", other.unwrap()),
            9 if small => format!("{c} * {c} - {c}"),
            _ => format!("{c} + 1"),
        }
    }

    fn stmt(&mut self, depth: u32, indent: usize, sub: bool) {
        let in_loop = !self.active.is_empty();
        let k = if in_loop { self.r.below(12) } else { 0 };
        if k == 0 || (depth > 0 && k == 1 && self.active.len() < 3) {
            if depth > 0 || !in_loop {
                self.for_loop(depth, indent, sub);
                return;
            }
        }
        let (c, lo, hi) = self.active[self.r.below(self.active.len() as u64) as usize].clone();
        match k {
            2 => {
                let e = self.fexpr(&c);
                self.line(&format!("s = s + {e}"), indent);
            }
            3 => {
                let e = self.fexpr(&c);
                self.line(&format!("l = l + {e}"), indent);
            }
            4 if lo >= 0 && hi <= 40 => {
                let v = if self.r.chance(50) { c.clone() } else { format!("{c} * 6") };
                self.line(&format!("a({c}) = {v}"), indent);
            }
            5 if lo >= 0 && hi <= 255 => {
                let v = self.r.below(256);
                self.line(&format!("POKE 23296 + {c}, {v}"), indent)
            }
            6 => {
                let e = self.fexpr(&c);
                let op = ["<", ">", "=", "<>", "<=", ">="][self.r.below(6) as usize];
                let v = lo + (self.r.below((hi - lo + 1) as u64)) as i64;
                self.line(&format!("IF {e} {op} {v} THEN l = l + 1"), indent);
            }
            7 => {
                let v = lo + (self.r.below((hi - lo + 1) as u64)) as i64;
                self.line(&format!("IF {c} = {v} THEN EXIT FOR"), indent);
            }
            8 if sub => self.line(&format!("addto({c})"), indent),
            8 => self.line(&format!("s = s + CAST(Long, {c}) * 3"), indent),
            9 if self.prints < 40 && self.trips() <= 8 => {
                self.prints += self.trips() as u32;
                self.line(&format!("PRINT {c}; \" \";"), indent);
            }
            10 if sub && self.trips() <= 20 => self.line("local(3)", indent),
            _ => {
                let e = self.fexpr(&c);
                self.line(&format!("l = l + CAST(Long, {e})"), indent);
            }
        }
    }

    /// The number of times a statement of the innermost body runs (at most).
    fn trips(&self) -> i64 {
        self.active.iter().map(|(_, lo, hi)| hi - lo + 1).product()
    }

    fn for_loop(&mut self, depth: u32, indent: usize, sub: bool) {
        let name = ["c1", "c2", "c3"].into_iter().find(|n| !self.active.iter().any(|x| x.0 == *n));
        let Some(name) = name else { return };
        // Start, limit, step.
        let (a, b, s): (i64, i64, String) = match self.r.below(10) {
            0 | 1 => {
                let a = self.r.below(16) as i64 - 5;
                let s = 1 + self.r.below(4) as i64;
                (a, a + self.r.below(30) as i64, if s == 1 && self.r.chance(50) { String::new() } else { s.to_string() })
            }
            2 | 3 => {
                let a = self.r.below(41) as i64;
                (a, a - self.r.below(30) as i64, format!("-{}", 1 + self.r.below(3)))
            }
            4 => {
                let b = 65535 - self.r.below(3) as i64;
                (b - self.r.below(25) as i64, b, String::new())
            }
            5 => {
                let a = -32768 + self.r.below(10) as i64;
                (a, a + self.r.below(20) as i64, String::new())
            }
            6 => {
                let a = 32767 - self.r.below(10) as i64;
                (a, a - self.r.below(20) as i64, if self.r.chance(50) { "-1".into() } else { "-5".into() })
            }
            7 => (0, 1 + self.r.below(3) as i64, "0.5".into()),
            8 => (0, 40000 + self.r.below(30000) as i64, (5000 + self.r.below(9000)).to_string()),
            _ => {
                let a = self.r.below(10) as i64;
                (a, a - 1 - self.r.below(3) as i64, String::new())
            }
        };
        let step: f64 = if s.is_empty() { 1.0 } else { s.parse().unwrap() };
        let trips = if (step > 0.0 && a > b) || (step < 0.0 && a < b) { 0 } else { ((b - a) as f64 / step).floor() as i64 + 1 };
        // Bounded work: at most ~600 runs of the innermost body.
        if trips * self.trips() > 600 {
            return;
        }
        let st = if s.is_empty() { String::new() } else { format!(" STEP {s}") };
        self.line(&format!("FOR {name} = {a} TO {b}{st}"), indent);
        let (lo, hi) = (a.min(b), a.max(b));
        self.active.push((name.to_string(), lo, hi.max(lo)));
        self.dead += (trips == 0) as u32;
        // A GOTO out of the loop. Not in a loop that never runs: zxbc
        // 1.19.0 keeps such a loop's start assignment when its body holds
        // a GOTO or GOSUB (and drops it otherwise); zxc always drops it.
        let label = (self.dead == 0 && self.r.chance(15)).then(|| {
            self.labels += 1;
            format!("out{}", self.labels)
        });
        if self.r.chance(10) {
            // Not demotable: the body writes the counter (or takes its
            // address).
            let w = if step >= 0.0 { format!("{name} = {name} + 1") } else { format!("{name} = {name} - 1") };
            let w = if self.r.chance(30) { format!("l = l + PEEK(@{name})") } else { w };
            self.line(&w, indent + 1);
            // The values the body sees move one step on.
            let e = self.active.last_mut().unwrap();
            if step >= 0.0 {
                e.2 += 1;
            } else {
                e.1 -= 1;
            }
        }
        for _ in 0..1 + self.r.below(3) {
            self.stmt(depth.saturating_sub(1), indent + 1, sub);
        }
        if let Some(lb) = &label {
            let v = lo + self.r.below((hi.max(lo) - lo + 1) as u64) as i64;
            self.line(&format!("IF {name} = {v} THEN GOTO {lb}"), indent + 1);
        }
        self.active.pop();
        self.dead -= (trips == 0) as u32;
        let next = if self.r.chance(30) { "NEXT".to_string() } else { format!("NEXT {name}") };
        self.line(&next, indent);
        if let Some(lb) = label {
            self.line(&format!("{lb}:"), 0);
        }
        if indent == 0 && self.r.chance(5) {
            self.line(&format!("PRINT {name}"), 0);
            self.line("END", 0);
            self.ended = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Generated Float-loop programs compile.
    #[test]
    fn generated_demote_programs_compile() {
        for seed in 0..200 {
            let p = program_demote(seed);
            if let Err(e) = crate::compile_one("gen.bas", &p) {
                panic!("seed {seed}:\n{p}\n{}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n"));
            }
        }
    }

    /// Generated Float programs compile.
    #[test]
    fn generated_float_programs_compile() {
        for seed in 0..200 {
            let p = program_float(seed);
            if let Err(e) = crate::compile_one("gen.bas", &p) {
                panic!("seed {seed}:\n{p}\n{}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n"));
            }
        }
    }

    /// Generated programs are valid B1.
    #[test]
    fn generated_programs_compile() {
        for seed in 0..200 {
            let p = program(seed);
            if let Err(e) = crate::compile_one("gen.bas", &p) {
                panic!("seed {seed}:\n{p}\n{}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n"));
            }
        }
    }
}
