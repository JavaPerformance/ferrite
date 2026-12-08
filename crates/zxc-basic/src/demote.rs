//! Float demotion (DESIGN.md section 6, optimisation 10), the analysis
//! half: which FOR loops over a Float counter may run on an integer
//! instead (`lower.rs` does the rest, release builds only).
//!
//! The rule is strict: the demoted loop must give, byte for byte, what
//! the Float loop gives wherever anything can see it. zxbc (and so zxc)
//! writes a whole-number constant in the normalised form, never the
//! ROM's small-integer form (`float_bytes`), so a Float counter holds
//! normalised numbers. [`simulate`] runs the Float loop's own operations
//! on the bit-exact model of the ROM's calculator (zx-romfp): the
//! constant stores, the `__zxc_fcmp` test at the top (the sign of a ROM
//! subtraction) and the `__zxc_fadd` at NEXT. A loop is demoted only when
//! every value the counter takes, the one after the last step included,
//! is exactly `float_bytes(n)` of the integer `n` the integer loop holds,
//! and every test agrees with the integer test. The counter's memory is
//! then rewritten after every step with `__zxc_ffromu16(n)` or
//! `__zxc_ffromi16(n)` (the bytes `__zxc_ffromi` gives: an integer becomes
//! the normalised Float; `zxc-rt/tests/routines.rs` checks all 65536
//! inputs), so memory, PRINT, the debugger at every statement and the
//! BASIC differential see what they saw. The counter is unsigned when it
//! never goes below 0 (cheaper compares).
//!
//! The integer is only right while nothing else writes the counter:
//! [`body_ok`] refuses a body that assigns it (LET, READ, a FOR, a DIM,
//! a ByRef argument), takes its address, has inline assembler, a GOSUB or
//! a label something jumps to, or calls a routine that may write it
//! ([`Facts`]: a SUB or FUNCTION that assigns the name, any assembler).

use std::collections::HashSet;

use zx_romfp as fp;

use crate::ast::*;
use crate::lower::float_bytes;

/// A demotable counter: every value it takes lies in `lo..=hi`, and the
/// integer that holds it is signed (`-32768..=32767`) or not (`0..=65535`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counter {
    pub lo: i64,
    pub hi: i64,
    pub signed: bool,
}

/// `__zxc_fcmp`: the sign of the ROM's `x - y` (0, 1 or -1), as the
/// routine tests it (exponent and the first three mantissa bytes zero:
/// zero; else the sign bit).
pub fn fcmp(x: fp::Fp, y: fp::Fp) -> Option<i8> {
    let d = fp::sub(x, y).ok()?;
    if d[0] | d[1] | d[2] | d[3] == 0 {
        return Some(0);
    }
    Some(if d[1] & 0x80 != 0 { -1 } else { 1 })
}

/// Can `FOR v = a TO b STEP s` (constants) run on an integer? Runs the
/// Float loop on the model, step by step, beside the integer loop (see
/// the module comment); `None` when anything differs, when a value does
/// not fit 16 bits or when the loop does not end.
pub fn simulate(a: i64, b: i64, s: i64) -> Option<Counter> {
    if s == 0 {
        return None;
    }
    // Every value lies between the start and the value after the last
    // step (the loop does not run at all: just the start).
    let runs = if s > 0 { a <= b } else { a >= b };
    let trips = if runs { (b - a) / s + 1 } else { 0 };
    let exit = a + trips * s;
    let (lo, hi) = (a.min(exit), a.max(exit));
    // Unsigned when it can be (cheaper compares on the Z80).
    let signed = if lo >= 0 && hi <= 65535 {
        false
    } else if lo >= -32768 && hi <= 32767 {
        true
    } else {
        return None;
    };
    let fb = |x: i64| float_bytes(x as f64);
    let (mut m, limit, step) = (fb(a)?, fb(b)?, fb(s)?);
    let mut n = a;
    for _ in 0..=trips {
        // The test at the top: `v > limit` (STEP >= 0) or `v < limit`.
        let done = if s > 0 { fcmp(m, limit)? == 1 } else { fcmp(limit, m)? == 1 };
        if done != (if s > 0 { n > b } else { n < b }) {
            return None;
        }
        if done {
            return (n == exit).then_some(Counter { lo, hi, signed });
        }
        // NEXT: the ROM's addition, and the integer's.
        m = fp::add(m, step).ok()?;
        n += s;
        if m != fb(n)? {
            return None;
        }
    }
    None
}

/// The largest magnitude an integer standing for a Float may reach:
/// the ROM adds, subtracts and multiplies normalised whole numbers below
/// 2^31 exactly (32-bit mantissas), and compares them exactly.
pub const EXACT: i64 = (1 << 31) - 1;

/// Every expression of a statement (not of the statements inside it).
pub fn stmt_exprs<'a>(s: &'a Stmt, f: &mut dyn FnMut(&'a Expr)) {
    fn args<'a>(a: &'a [Arg], f: &mut dyn FnMut(&'a Expr)) {
        for x in a {
            match x {
                Arg::E(e) => f(e),
                Arg::Range(a, b) => {
                    a.iter().for_each(&mut *f);
                    b.iter().for_each(&mut *f);
                }
            }
        }
    }
    fn lvalue<'a>(lv: &'a LValue, f: &mut dyn FnMut(&'a Expr)) {
        args(&lv.args, f);
        for (_, a, _) in &lv.path {
            args(a, f);
        }
    }
    fn init<'a>(i: &'a Init, f: &mut dyn FnMut(&'a Expr)) {
        match i {
            Init::Expr(e) => f(e),
            Init::List(l, _) => l.iter().for_each(|i| init(i, f)),
        }
    }
    fn dimvars<'a>(vs: &'a [DimVar], f: &mut dyn FnMut(&'a Expr)) {
        for v in vs {
            for (lo, hi) in v.bounds.iter().flatten() {
                lo.iter().for_each(&mut *f);
                f(hi);
            }
        }
    }
    fn items<'a>(it: &'a [PrintItem], f: &mut dyn FnMut(&'a Expr)) {
        for i in it {
            match i {
                PrintItem::Expr(e) | PrintItem::Tab(e) | PrintItem::Attr(_, e) => f(e),
                PrintItem::At(a, b) => {
                    f(a);
                    f(b);
                }
                PrintItem::Semi | PrintItem::Comma => {}
            }
        }
    }
    match s {
        Stmt::Dim(d, _) => {
            dimvars(&d.vars, f);
            if let Some(i) = &d.init {
                init(i, f);
            }
            d.at.iter().for_each(&mut *f);
        }
        Stmt::Const(_, _, e, _) | Stmt::Attr(_, e, _) | Stmt::Border(e, _) | Stmt::Pause(e, _) | Stmt::On(e, _, _, _) => f(e),
        Stmt::Let(lv, e, _) => {
            lvalue(lv, f);
            f(e);
        }
        Stmt::If(arms, _, _) => arms.iter().for_each(|(c, _)| f(c)),
        Stmt::For { var, from, to, step, .. } => {
            lvalue(var, f);
            f(from);
            f(to);
            step.iter().for_each(&mut *f);
        }
        Stmt::While(c, _, _) => f(c),
        Stmt::Do { pre, post, .. } => {
            pre.iter().chain(post).for_each(|(_, c)| f(c));
        }
        Stmt::Return(e, _) | Stmt::Randomize(e, _) | Stmt::End(e, _) => e.iter().for_each(&mut *f),
        Stmt::Call(_, a, _) => args(a, f),
        Stmt::Print(it, _) | Stmt::Printer(_, it, _) => items(it, f),
        Stmt::Beep(a, b, _) | Stmt::Poke(_, a, b, _) | Stmt::Out(a, b, _) => {
            f(a);
            f(b);
        }
        Stmt::Data(es, _) => es.iter().for_each(&mut *f),
        Stmt::Graphics(_, attrs, es, _) => {
            attrs.iter().for_each(|(_, e)| f(e));
            es.iter().for_each(&mut *f);
        }
        Stmt::Read(lvs, _) => lvs.iter().for_each(|lv| lvalue(lv, f)),
        Stmt::Redim(_, vs, _) => dimvars(vs, f),
        Stmt::Tape(_, e, d, _) => {
            f(e);
            if let TapeData::Code(a, b) = d {
                a.iter().chain(b).for_each(&mut *f);
            }
        }
        Stmt::Exit(..)
        | Stmt::Continue(..)
        | Stmt::Goto(..)
        | Stmt::Gosub(..)
        | Stmt::Label(..)
        | Stmt::Cls(_)
        | Stmt::Stop(_)
        | Stmt::Asm(..)
        | Stmt::Pragma(..)
        | Stmt::Unsupported(..)
        | Stmt::Restore(..)
        | Stmt::TypeDecl(..)
        | Stmt::Erase(..) => {}
    }
}

/// The statements directly inside a statement (a block's).
pub fn inner(s: &Stmt) -> Vec<&[Stmt]> {
    match s {
        Stmt::If(arms, els, _) => arms.iter().map(|(_, b)| b.as_slice()).chain(els.as_deref()).collect(),
        Stmt::For { body, .. } | Stmt::While(_, body, _) | Stmt::Do { body, .. } => vec![body.as_slice()],
        _ => Vec::new(),
    }
}

/// An expression and every expression inside it.
pub fn each_expr<'a>(e: &'a Expr, f: &mut dyn FnMut(&'a Expr)) {
    fn args<'a>(a: &'a [Arg], f: &mut dyn FnMut(&'a Expr)) {
        for x in a {
            match x {
                Arg::E(e) => each_expr(e, f),
                Arg::Range(a, b) => {
                    for e in a.iter().chain(b) {
                        each_expr(e, f);
                    }
                }
            }
        }
    }
    f(e);
    match e {
        Expr::Index(_, a, _) => args(a, f),
        Expr::Field(x, _, a, _) => {
            each_expr(x, f);
            args(a, f);
        }
        Expr::Slice(a, b, c, _) => {
            each_expr(a, f);
            for e in b.iter().chain(c) {
                each_expr(e, f);
            }
        }
        Expr::Unary(_, a, _) | Expr::AddrOf(a, _) | Expr::Cast(_, a, _) | Expr::Peek(_, a, _) => each_expr(a, f),
        Expr::Binary(_, a, b, _) => {
            each_expr(a, f);
            each_expr(b, f);
        }
        Expr::Int(..) | Expr::Float(..) | Expr::Str(..) | Expr::Name(..) => {}
    }
}

/// Every statement of a block, nested ones included.
pub fn each_stmt<'a>(b: &'a [Stmt], f: &mut dyn FnMut(&'a Stmt)) {
    for s in b {
        f(s);
        for i in inner(s) {
            each_stmt(i, f);
        }
    }
}

/// The variable an `@` expression names (`@x`, `@x(i)`).
fn addr_root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Name(n, _) | Expr::Index(n, _, _) => Some(n),
        Expr::Field(x, ..) => addr_root(x),
        _ => None,
    }
}

/// Bare names passed as arguments where the parameter is ByRef (`byref`
/// says, for a routine name and an argument's index).
fn byref_args<'a>(name: &str, args: &'a [Arg], byref: &dyn Fn(&str, usize) -> bool, out: &mut dyn FnMut(&'a str)) {
    for (i, a) in args.iter().enumerate() {
        if let Arg::E(Expr::Name(n, _)) = a
            && byref(name, i)
        {
            out(n);
        }
    }
}

/// What the whole program does to variables. Names are lower case
/// (a superset whatever the case rules).
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Names whose address is taken anywhere (`@x`, `DIM ... AT @x`).
    pub addr: HashSet<String>,
    /// Names a SUB or FUNCTION may assign (also by a ByRef argument).
    pub fn_writes: HashSet<String>,
    /// A SUB or FUNCTION has inline assembler (it may write anything).
    pub fn_asm: bool,
}

/// Collect [`Facts`] over the main program's statements and the SUB and
/// FUNCTION bodies; `byref(routine, i)`: its parameter `i` is ByRef.
pub fn facts<'a>(main: &[&'a Stmt], fns: &[&'a FuncDef], byref: &dyn Fn(&str, usize) -> bool) -> Facts {
    let mut fa = Facts::default();
    let addr = |s: &Stmt, fa: &mut Facts| {
        stmt_exprs(s, &mut |e| {
            each_expr(e, &mut |x| {
                if let Expr::AddrOf(a, _) = x
                    && let Some(n) = addr_root(a)
                {
                    fa.addr.insert(n.to_ascii_lowercase());
                }
            })
        });
    };
    for s in main {
        each_stmt(std::slice::from_ref(*s), &mut |s| addr(s, &mut fa));
    }
    for f in fns {
        each_stmt(&f.body, &mut |s| {
            addr(s, &mut fa);
            let mut w = |n: &str| {
                fa.fn_writes.insert(n.to_ascii_lowercase());
            };
            match s {
                Stmt::Let(lv, ..) => w(&lv.name),
                Stmt::Read(lvs, _) => lvs.iter().for_each(|lv| w(&lv.name)),
                Stmt::For { var, .. } => w(&var.name),
                Stmt::Dim(d, _) => d.vars.iter().for_each(|v| w(&v.name)),
                Stmt::Call(n, a, _) => byref_args(n, a, byref, &mut w),
                Stmt::Asm(..) => fa.fn_asm = true,
                _ => {}
            }
            let mut found = Vec::new();
            stmt_exprs(s, &mut |e| {
                each_expr(e, &mut |x| {
                    if let Expr::Index(n, a, _) = x {
                        byref_args(n, a, byref, &mut |v| found.push(v.to_ascii_lowercase()));
                    }
                })
            });
            fa.fn_writes.extend(found);
        });
    }
    fa
}

/// How a call in a loop body is judged.
pub struct Calls<'a> {
    /// Is this name a SUB or FUNCTION (or any routine the program calls
    /// by name)?
    pub is_routine: &'a dyn Fn(&str) -> bool,
    /// A routine written in BASIC in this program (not assembler, not a
    /// contract, not only declared).
    pub is_basic: &'a dyn Fn(&str) -> bool,
    /// Its parameter `i` is ByRef.
    pub byref: &'a dyn Fn(&str, usize) -> bool,
}

/// May the counter `name` (lower case) of a FOR loop with this body run
/// on an integer? (See the module comment.) `global`: the counter is a
/// global (or a STATIC), which routines can write; `jumped`: is this
/// label (as written) the target of a jump.
pub fn body_ok(body: &[Stmt], name: &str, global: bool, facts: &Facts, calls: &Calls, jumped: &dyn Fn(&str) -> bool) -> bool {
    if facts.addr.contains(name) {
        return false;
    }
    let is = |n: &str| n.eq_ignore_ascii_case(name);
    let mut ok = true;
    // A call: the counter as a ByRef argument, or a routine that may
    // write a global counter.
    let call = |n: &str, a: &[Arg]| -> bool {
        let mut hit = false;
        byref_args(n, a, calls.byref, &mut |v| hit |= is(v));
        !hit && !(global && (facts.fn_asm || facts.fn_writes.contains(name) || !(calls.is_basic)(n)))
    };
    each_stmt(body, &mut |s| {
        if !ok {
            return;
        }
        ok = match s {
            Stmt::Let(lv, ..) => !is(&lv.name),
            Stmt::Read(lvs, _) => !lvs.iter().any(|lv| is(&lv.name)),
            Stmt::For { var, .. } => !is(&var.name),
            Stmt::Dim(d, _) => !d.vars.iter().any(|v| is(&v.name)),
            Stmt::Gosub(..) | Stmt::On(_, true, _, _) | Stmt::Asm(..) | Stmt::Unsupported(..) => false,
            Stmt::Label(l, _) => !jumped(l),
            Stmt::Call(n, a, _) => call(n, a),
            _ => true,
        };
        stmt_exprs(s, &mut |e| {
            each_expr(e, &mut |x| match x {
                Expr::Index(n, a, _) if (calls.is_routine)(n) => ok &= call(n, a),
                Expr::Name(n, _) if (calls.is_routine)(n) => ok &= call(n, &[]),
                Expr::AddrOf(..) => ok &= !each_name(x, &is),
                _ => {}
            })
        });
    });
    ok
}

/// Does the expression name a variable `is` accepts?
fn each_name(e: &Expr, is: &dyn Fn(&str) -> bool) -> bool {
    let mut hit = false;
    each_expr(e, &mut |x| {
        if let Expr::Name(n, _) | Expr::Index(n, _, _) = x {
            hit |= is(n);
        }
    });
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fb(x: i64) -> fp::Fp {
        float_bytes(x as f64).unwrap()
    }

    /// The facts the integer code relies on, on the model of the ROM:
    /// normalised whole numbers add, subtract, multiply and negate
    /// exactly while the results stay below 2^31, giving the normalised
    /// form again (`float_bytes`, zero all zero bytes), and compare
    /// exactly. Every pair of a dense range, then random pairs.
    #[test]
    fn rom_arithmetic_on_whole_numbers_is_exact() {
        let mut pairs: Vec<(i64, i64)> = Vec::new();
        for x in -300..=300 {
            for y in -300..=300 {
                pairs.push((x, y));
            }
        }
        let mut r: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            r
        };
        for _ in 0..400_000 {
            let bits = [8, 16, 17, 24, 30, 31][(next() % 6) as usize];
            let mut v = || {
                let m = (next() % (1u64 << bits)) as i64;
                if next() & 1 == 0 { m } else { -m }
            };
            pairs.push((v(), v()));
        }
        for (x, y) in pairs {
            let (a, b) = (fb(x), fb(y));
            if (x + y).abs() <= EXACT {
                assert_eq!(fp::add(a, b), Ok(fb(x + y)), "{x} + {y}");
            }
            if (x - y).abs() <= EXACT {
                assert_eq!(fp::sub(a, b), Ok(fb(x - y)), "{x} - {y}");
            }
            if (x as i128 * y as i128).abs() <= EXACT as i128 {
                assert_eq!(fp::mul(a, b), Ok(fb(x * y)), "{x} * {y}");
            }
            assert_eq!(fp::negate(a), fb(-x), "-{x}");
            if x.abs() <= EXACT && y.abs() <= EXACT {
                assert_eq!(fcmp(a, b), Some((x.cmp(&y)) as i8), "{x} vs {y}");
            }
        }
    }

    #[test]
    fn simulated_loops() {
        assert_eq!(simulate(1, 1000, 1), Some(Counter { lo: 1, hi: 1001, signed: false }));
        assert_eq!(simulate(10, 1, -1), Some(Counter { lo: 0, hi: 10, signed: false }));
        assert_eq!(simulate(-5, 5, 2), Some(Counter { lo: -5, hi: 7, signed: true }));
        assert_eq!(simulate(0, 65534, 1), Some(Counter { lo: 0, hi: 65535, signed: false }));
        assert_eq!(simulate(0, 65535, 1), None, "the value after the last step is 65536");
        assert_eq!(simulate(-32768, 32767, 1), None, "32768 after the last step: not 16 bits either way");
        assert_eq!(simulate(1, 10, 0), None, "never ends");
        assert_eq!(simulate(5, 1, 1), Some(Counter { lo: 5, hi: 5, signed: false }), "runs no time");
        assert_eq!(simulate(-3, 3, 1), Some(Counter { lo: -3, hi: 4, signed: true }));
        assert_eq!(simulate(100, -100, -7), Some(Counter { lo: -103, hi: 100, signed: true }));
    }
}
