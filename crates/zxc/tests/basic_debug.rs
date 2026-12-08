//! BASIC debug info end to end (the debug profile): programs stepped on
//! the emulated Spectrum against the line table and the IR interpreter's
//! statement trace; variables (globals, locals, parameters, Strings) at
//! breakpoints; unwinding through SUBs, FUNCTIONs and recursion; a write
//! at a breakpoint taking effect.

use std::collections::HashMap;

use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};
use zxc_debug::{Addr, DebugInfo, Lang};

const PROG: &str = "FUNCTION sq(x AS Integer) AS Integer
    DIM y AS Integer
    y = x * x
    RETURN y
END FUNCTION

FUNCTION fact(n AS Integer) AS Integer
    IF n <= 1 THEN RETURN 1
    RETURN n * fact(n - 1)
END FUNCTION

DIM s AS Integer = 0
DIM i AS Integer
FOR i = 0 TO 4
    s = s + sq(i)
NEXT i
s = s + fact(5)
IF s > 100 THEN
    s = s - 100
ELSE
    s = 0
END IF
";
// 0+1+4+9+16 = 30, + 120 = 150, - 100 = 50.
const LINE_LOOP: u32 = 15;
const LINE_SQ_RET: u32 = 4;
const LINE_FACT_BASE: u32 = 8;

fn build(src: &str, p: Profile) -> Build {
    let o = Options { profile: p, ..Options::default() };
    zxc::build_basic(&[SourceFile::new("prog.bas", src)], &[], &|_, _| None, &o).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn mem(s: &Session) -> impl Fn(u16) -> u8 + '_ {
    |a| s.machine.peek(a)
}

fn stmt_lines(d: &DebugInfo) -> HashMap<u16, u32> {
    d.lines
        .iter()
        .filter(|r| r.is_stmt() && d.files[r.file as usize].lang == Lang::Basic)
        .map(|r| (r.start.addr, r.line))
        .collect()
}

fn read_int(d: &DebugInfo, s: &Session, name: &str) -> Option<i16> {
    let regs = s.regs();
    let v = d.variable_at(name, Addr::flat(regs.pc))?;
    let bytes = d.read_variable(v, &regs, &mem(s))?;
    Some(i16::from_le_bytes([bytes[0], *bytes.get(1).unwrap_or(&0)]))
}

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

fn global(b: &Build, s: &Session, name: &str) -> i16 {
    let a = b.symbol(&format!("_{name}")).unwrap();
    i16::from_le_bytes([s.machine.peek(a), s.machine.peek(a + 1)])
}

#[test]
fn line_stepping_matches_the_interpreter() {
    let b = build(PROG, Profile::Debug);
    let d = &b.debug;
    assert!(d.files.iter().any(|f| f.path == "prog.bas" && f.lang == Lang::Basic));
    let mut it = zxc_ir::interp::Interp::new(&b.module).unwrap();
    it.stmt_trace = Some(Vec::new());
    it.call("main", &[]).unwrap();
    let trace: Vec<u32> = it.stmt_trace.take().unwrap().iter().map(|l| l.line).collect();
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
    assert_eq!(global(&b, &s, "s"), 50);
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
    for line in [3, 4, 8, 9, 14, 15, 17, 18, 19, 21] {
        assert!(!d.breakpoints("prog.bas", line).is_empty(), "no breakpoint address for line {line}");
    }
}

#[test]
fn variables_at_breakpoints() {
    let b = build(PROG, Profile::Debug);
    let d = &b.debug;
    let bps: Vec<u16> = d.breakpoints("prog.bas", LINE_LOOP).iter().map(|a| a.addr).collect();
    assert!(!bps.is_empty());
    let mut s = Session::new(&b, None, false);
    let mut hits = Vec::new();
    while run_to(&mut s, &bps) {
        hits.push((read_int(d, &s, "i"), read_int(d, &s, "s")));
    }
    let want: Vec<(Option<i16>, Option<i16>)> = [(0, 0), (1, 0), (2, 1), (3, 5), (4, 14)].iter().map(|&(a, b)| (Some(a), Some(b))).collect();
    assert_eq!(hits, want);
}

#[test]
fn unwinding_and_parameters() {
    let b = build(PROG, Profile::Debug);
    let d = &b.debug;
    let bps: Vec<u16> = d.breakpoints("prog.bas", LINE_SQ_RET).iter().map(|a| a.addr).collect();
    let mut s = Session::new(&b, None, false);
    assert!(run_to(&mut s, &bps));
    let frames = d.unwind(&s.regs(), &mem(&s));
    let names: Vec<&str> = frames.iter().filter_map(|f| f.function.as_deref()).collect();
    assert_eq!(names, ["sq", "main"]);
    assert_eq!(frames[0].line, LINE_SQ_RET);
    assert_eq!(frames[1].line, LINE_LOOP, "the return address in main maps to the call's line");
    assert_eq!(read_int(d, &s, "x"), Some(0));
    assert_eq!(read_int(d, &s, "y"), Some(0));
    // fact's base case: five fact frames (recursive: IX frames).
    let bps: Vec<u16> = d.breakpoints("prog.bas", LINE_FACT_BASE).iter().map(|a| a.addr).collect();
    for _ in 0..5 {
        assert!(run_to(&mut s, &bps));
    }
    let frames = d.unwind(&s.regs(), &mem(&s));
    let names: Vec<&str> = frames.iter().filter_map(|f| f.function.as_deref()).collect();
    assert_eq!(names, ["fact", "fact", "fact", "fact", "fact", "main"]);
    assert!(frames.iter().all(|f| f.exact), "unwind rows cover the code");
    let mut ns = Vec::new();
    for fr in &frames[..5] {
        let mut regs = s.regs();
        regs.pc = fr.pc;
        regs.sp = fr.sp;
        regs.ix = fr.ix;
        let v = d.variable_at("n", Addr::flat(fr.pc)).unwrap();
        let bytes = d.read_variable(v, &regs, &mem(&s)).unwrap();
        ns.push(i16::from_le_bytes([bytes[0], bytes[1]]));
    }
    assert_eq!(ns, [1, 2, 3, 4, 5]);
}

#[test]
fn writing_a_variable_at_a_breakpoint_takes_effect() {
    let b = build(PROG, Profile::Debug);
    let d = &b.debug;
    let bps: Vec<u16> = d.breakpoints("prog.bas", LINE_LOOP).iter().map(|a| a.addr).collect();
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
    while !s.done() && s.steps < 5_000_000 {
        s.step();
    }
    assert_eq!(global(&b, &s, "s"), 37);
}

/// Strings, arrays and byte variables as a debugger shows them; the
/// statements of a SUB with an ASM block step through the block's lines.
#[test]
fn strings_arrays_and_asm_lines() {
    let src = "DIM name AS String
DIM a(2) AS UByte => {7, 8, 9}
DIM b AS Byte = -3
SUB greet(who AS String)
    DIM msg AS String
    msg = \"hi \" + who
    POKE 40000, LEN(msg)
END SUB
SUB bump
    ASM
        ld hl,40001
        inc (hl)
    END ASM
END SUB
name = \"Ann\"
greet(name)
bump
a(1) = 80
";
    let b = build(src, Profile::Debug);
    let d = &b.debug;
    let bps: Vec<u16> = d.breakpoints("prog.bas", 7).iter().map(|a| a.addr).collect();
    let mut s = Session::new(&b, None, false);
    assert!(run_to(&mut s, &bps));
    let regs = s.regs();
    let at = Addr::flat(regs.pc);
    let show = |n: &str| {
        let v = d.variable_at(n, at).unwrap_or_else(|| panic!("no {n}"));
        let bytes = d.read_variable(v, &regs, &mem(&s)).unwrap();
        d.format_value_in(d.variables[v as usize].ty, &bytes, &mem(&s))
    };
    assert_eq!(show("msg"), "\"hi Ann\"");
    assert_eq!(show("who"), "\"Ann\"");
    assert_eq!(show("name"), "\"Ann\"");
    assert_eq!(show("a"), "[7, 8, 9]");
    assert_eq!(show("b"), "-3");
    // The ASM block's lines take breakpoints.
    assert!(!d.breakpoints("prog.bas", 11).is_empty(), "no breakpoint on the ASM block's first line");
    let bps: Vec<u16> = d.breakpoints("prog.bas", 12).iter().map(|a| a.addr).collect();
    assert!(run_to(&mut s, &bps));
    let frames = d.unwind(&s.regs(), &mem(&s));
    let names: Vec<&str> = frames.iter().filter_map(|f| f.function.as_deref()).collect();
    assert_eq!(names, ["bump", "main"]);
    let r = s.finish(5_000_000);
    assert_eq!(r.machine.peek(40000), 6);
    assert_eq!(r.machine.peek(40001), 1);
}
