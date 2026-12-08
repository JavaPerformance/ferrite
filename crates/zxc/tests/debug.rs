//! Debug info end to end: compiled programs stepped on the emulated
//! Spectrum, checked against the line table, the IR interpreter's
//! statement trace, variable locations, unwinding and writes at
//! breakpoints.

mod common;

use std::collections::HashMap;

use common::*;
use zxc::Profile;
use zxc::run::Session;
use zxc_debug::{Addr, DebugInfo, Lang};

// (`sq` is inlined into main: `used` keeps its own copy, M12a)
const PROG: &str = "__attribute__((used)) int sq(int x)
{
    int y = x * x;
    return y;
}

int fact(int n)
{
    if (n <= 1)
        return 1;
    return n * fact(n - 1);
}

int main(void)
{
    int s = 0;
    for (int i = 0; i < 5; i++) {
        s += sq(i);
    }
    s += fact(5);
    if (s > 100)
        s = s - 100;
    else
        s = 0;
    return s;
}
";
// 0+1+4+9+16 = 30, + 120 = 150, - 100 = 50.
const LINE_LOOP: u32 = 18;
const LINE_SQ_RET: u32 = 4;
const LINE_FACT_BASE: u32 = 10;

fn mem(s: &Session) -> impl Fn(u16) -> u8 + '_ {
    |a| s.machine.peek(a)
}

fn stmt_lines(d: &DebugInfo) -> HashMap<u16, u32> {
    d.lines
        .iter()
        .filter(|r| r.is_stmt() && d.files[r.file as usize].lang == Lang::C)
        .map(|r| (r.start.addr, r.line))
        .collect()
}

fn read_int(d: &DebugInfo, s: &Session, name: &str) -> Option<i16> {
    let regs = s.regs();
    let v = d.variable_at(name, Addr::flat(regs.pc))?;
    let bytes = d.read_variable(v, &regs, &mem(s))?;
    Some(i16::from_le_bytes([bytes[0], *bytes.get(1).unwrap_or(&0)]))
}

/// Run until PC is at one of `bps` (or the program ends).
fn run_to(s: &mut Session, bps: &[u16]) -> bool {
    loop {
        if s.done() || s.steps > 5_000_000 {
            return false;
        }
        s.step();
        if bps.contains(&s.pc()) {
            return true;
        }
    }
}

#[test]
fn line_stepping_matches_the_interpreter() {
    let b = build("prog.c", PROG, Profile::Debug).unwrap();
    let d = &b.debug;
    // The interpreter's statement trace.
    let mut it = zxc_ir::interp::Interp::new(&b.module).unwrap();
    it.stmt_trace = Some(Vec::new());
    assert_eq!(it.call("main", &[]).unwrap(), Some(50));
    let trace: Vec<u32> = it.stmt_trace.take().unwrap().iter().map(|l| l.line).collect();
    // The machine: every statement start reached.
    let stmts = stmt_lines(d);
    let mut s = Session::new(&b, None, false);
    let mut seen = Vec::new();
    while !s.done() && s.steps < 5_000_000 {
        s.step();
        if let Some(&l) = stmts.get(&s.pc()) {
            seen.push(l);
        }
    }
    assert!(s.done());
    assert_eq!(s.machine.cpu().bc, 50);
    let with_code: Vec<u32> = stmts.values().copied().collect();
    let collapse = |v: Vec<u32>| {
        let mut o: Vec<u32> = Vec::new();
        for x in v {
            if o.last() != Some(&x) {
                o.push(x);
            }
        }
        o
    };
    let want = collapse(trace.into_iter().filter(|l| with_code.contains(l)).collect());
    let got = collapse(seen);
    assert_eq!(got, want, "machine statement lines vs interpreter trace");
    // Every statement line of the program can take a breakpoint.
    for line in [3, 4, 9, 10, 11, 16, 17, 18, 20, 21, 22, 24, 25] {
        assert!(!d.breakpoints("prog.c", line).is_empty(), "no breakpoint address for line {line}");
    }
}

fn check_variables(p: Profile) {
    let b = build_calls(p);
    let d = &b.debug;
    let bp = d.breakpoints("prog.c", LINE_LOOP);
    assert!(!bp.is_empty());
    let bps: Vec<u16> = bp.iter().map(|a| a.addr).collect();
    let mut s = Session::new(&b, None, false);
    let mut hits = Vec::new();
    while run_to(&mut s, &bps) {
        hits.push((read_int(d, &s, "i"), read_int(d, &s, "s")));
    }
    assert_eq!(s.machine.cpu().bc, 50);
    let want: Vec<(i16, i16)> = vec![(0, 0), (1, 0), (2, 1), (3, 5), (4, 14)];
    assert_eq!(hits.len(), 5, "{p:?}: {hits:?}");
    for (h, w) in hits.iter().zip(&want) {
        // Release builds may have a variable optimised out at a point,
        // never a wrong value.
        if p == Profile::Debug {
            assert_eq!(*h, (Some(w.0), Some(w.1)), "{p:?}: {hits:?}");
        } else {
            assert!(h.0.is_none_or(|v| v == w.0) && h.1.is_none_or(|v| v == w.1), "{p:?}: {hits:?}");
        }
    }
}

#[test]
fn variables_at_breakpoints_debug() {
    check_variables(Profile::Debug);
}

#[test]
fn variables_at_breakpoints_release() {
    check_variables(Profile::Release);
}

/// A build without inlining and tail calls (the real calls and returns
/// are what is unwound).
fn build_calls(p: Profile) -> zxc::Build {
    let o = zxc::Options { opt: zxc::Opt::all().without("inline").without("tail"), ..opts(p) };
    zxc::build_c(&[zxc::SourceFile::new("prog.c", PROG)], &[], &|_, _| None, &o).unwrap()
}

/// Release: `sq` (static, called once) is inlined into main's loop and
/// left out. A breakpoint on its body stops in the copy; the call stack
/// shows `sq` as a frame of its own (inlined) over main at the call's
/// line; values read there are right or optimised out, never another
/// frame's (main's `x` is not sq's `x`).
#[test]
fn inlined_calls_are_frames() {
    const P: &str = "volatile unsigned char vals[5];

static int sq(int x)
{
    int y = x * x;
    return y;
}

int main(void)
{
    int s = 0, x = 1000;
    for (int i = 0; i < 5; i++)
        vals[i] = (unsigned char)(i * 3 + 1);
    for (int i = 0; i < 5; i++) {
        s += sq(vals[i]);
    }
    return s + x;
}
";
    // 1 + 16 + 49 + 100 + 169 = 335, + 1000.
    let b = build("prog.c", P, Profile::Release).unwrap();
    let d = &b.debug;
    assert!(d.function("sq").is_none(), "sq is inlined and left out");
    assert!(d.inline_sites.iter().any(|s| s.callee == "sq" && s.line == 15), "{:?}", d.inline_sites);
    let bps: Vec<u16> = d.breakpoints("prog.c", 5).iter().map(|a| a.addr).collect();
    assert!(!bps.is_empty());
    let mut s = Session::new(&b, None, false);
    let mut seen = Vec::new();
    while run_to(&mut s, &bps) {
        let frames = d.unwind(&s.regs(), &mem(&s));
        let names: Vec<&str> = frames.iter().filter_map(|f| f.function.as_deref()).collect();
        assert_eq!(names, ["sq", "main"]);
        assert_eq!((frames[0].line, frames[1].line), (5, 15));
        seen.push(read_int(d, &s, "x"));
    }
    assert_eq!(s.machine.cpu().bc, 1335);
    assert_eq!(seen.len(), 5);
    for (k, x) in seen.iter().enumerate() {
        assert!(x.is_none_or(|x| x == 3 * k as i16 + 1), "x = {x:?} in call {k}");
    }
}

#[test]
fn unwinding_and_parameters() {
    for p in [Profile::Debug, Profile::Release] {
        let b = build_calls(p);
        let d = &b.debug;
        // In sq: the caller is main at the loop line.
        let bps: Vec<u16> = d.breakpoints("prog.c", LINE_SQ_RET).iter().map(|a| a.addr).collect();
        let mut s = Session::new(&b, None, false);
        assert!(run_to(&mut s, &bps));
        let frames = d.unwind(&s.regs(), &mem(&s));
        let names: Vec<&str> = frames.iter().filter_map(|f| f.function.as_deref()).collect();
        assert_eq!(names, ["sq", "main"], "{p:?}");
        assert_eq!(frames[0].line, LINE_SQ_RET);
        assert_eq!(frames[1].line, LINE_LOOP, "{p:?}: return address in main maps to the call's line");
        // Release: x is dead after the multiply (optimised out there, never
        // a wrong value).
        let x = read_int(d, &s, "x");
        assert!(x == Some(0) || (p == Profile::Release && x.is_none()), "{p:?}: x = {x:?}");
        assert_eq!(read_int(d, &s, "y"), Some(0), "{p:?}");
        // In fact's base case: five fact frames (IX frames, recursive).
        let bps: Vec<u16> = d.breakpoints("prog.c", LINE_FACT_BASE).iter().map(|a| a.addr).collect();
        assert!(run_to(&mut s, &bps));
        let frames = d.unwind(&s.regs(), &mem(&s));
        let names: Vec<&str> = frames.iter().filter_map(|f| f.function.as_deref()).collect();
        assert_eq!(names, ["fact", "fact", "fact", "fact", "fact", "main"], "{p:?}");
        assert!(frames.iter().all(|f| f.exact), "{p:?}: unwind rows cover the code");
        // n in each frame: 1, 2, 3, 4, 5.
        let f = d.function("fact").unwrap();
        assert!(matches!(f.frame, zxc_debug::FrameKind::Ix { .. }));
        let mut ns = Vec::new();
        for fr in &frames[..5] {
            let mut regs = s.regs();
            regs.pc = fr.pc;
            regs.sp = fr.sp;
            regs.ix = fr.ix;
            let v = d.variable_at("n", Addr::flat(fr.pc)).unwrap();
            let bytes = if fr.pc == s.regs().pc {
                d.read_variable(v, &regs, &mem(&s))
            } else {
                d.read_outer_variable(v, &regs, &mem(&s))
            };
            // Release: n is dead in the base case (optimised out there);
            // the callers keep it across the call.
            match bytes {
                Some(b) => ns.push(i16::from_le_bytes([b[0], b[1]])),
                None => {
                    assert!(p == Profile::Release && fr.pc == s.regs().pc, "{p:?}: n unknown at {:04X}", fr.pc);
                    ns.push(1);
                }
            }
        }
        assert_eq!(ns, [1, 2, 3, 4, 5], "{p:?}");
    }
}

#[test]
fn writing_a_variable_at_a_breakpoint_takes_effect() {
    let b = build("prog.c", PROG, Profile::Debug).unwrap();
    let d = &b.debug;
    let bps: Vec<u16> = d.breakpoints("prog.c", LINE_LOOP).iter().map(|a| a.addr).collect();
    let mut s = Session::new(&b, None, false);
    for _ in 0..3 {
        assert!(run_to(&mut s, &bps));
    }
    assert_eq!(read_int(d, &s, "i"), Some(2));
    // i = 4: one more iteration (sq(4) = 16): s = 0+1+16 = 17, + 120 = 137.
    let v = d.variable_at("i", Addr::flat(s.pc())).unwrap();
    let zxc_debug::Location::Static(a) = d.location(v, Addr::flat(s.pc())) else { panic!("i is in memory") };
    s.machine.poke(a.addr, 4);
    s.machine.poke(a.addr + 1, 0);
    let r = s.finish(50_000_000);
    assert_eq!(r.bc, 37);
}

#[test]
fn fdbg_round_trip_and_tables() {
    let b = build("prog.c", PROG, Profile::Release).unwrap();
    let text = b.fdbg();
    let back = DebugInfo::from_json(&text).unwrap();
    assert_eq!(back, b.debug);
    let d = &b.debug;
    // Rows sorted, not overlapping.
    for w in d.lines.windows(2) {
        assert!(w[0].start.addr + w[0].len <= w[1].start.addr);
    }
    for f in ["sq", "fact", "main"] {
        let f = d.function(f).unwrap();
        assert!(f.prologue_end.is_some());
        assert!(!d.call_sites.is_empty());
    }
    assert!(d.function("__zxc_start").is_some_and(|f| f.skip), "runtime routines are marked skip");
}

#[test]
fn asm_only_debug_info() {
    let src = ";@ add3(HL=a:u16) -> HL=r:u16\n;@   clobbers F\nadd3:\n        inc hl\n        inc hl\n        inc hl\n        ret\n\nstart:\n        ld hl,4\n        call add3\n        ld b,h\n        ld c,l\n        ret\n";
    let b = zxc::build_asm(&[zxc::SourceFile::new("lib.asm", src)], &zxc::Options::default()).unwrap();
    let d = &b.debug;
    let f = d.function("add3").unwrap();
    assert!(f.contract.as_deref().unwrap().starts_with("add3(HL=a:u16) -> HL=r:u16"));
    assert_eq!(f.ranges[0].1, 4);
    assert_eq!(d.breakpoints("lib.asm", 10).len(), 1);
    let start = b.symbol("start").unwrap();
    let r = Session::new(&b, Some(start), false).finish(10_000);
    assert_eq!(r.bc, 7);
}

#[test]
fn code_ending_at_the_top_of_memory() {
    // A routine whose bytes end exactly at FFFF (Kit glyph data does).
    let src = "        org 0xFFF0\ntop:\n        ret\n        ds 15\n";
    let b = zxc::build_asm(&[zxc::SourceFile::new("top.asm", src)], &zxc::Options::default()).unwrap();
    let f = b.debug.function("top").unwrap();
    assert_eq!(f.ranges[0], (Addr::flat(0xFFF0), 16));
}
