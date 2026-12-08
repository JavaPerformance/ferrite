//! TYPE records, TYPE PTRs, Float and Fixed in running programs and in
//! the debugger (M6): values as PRINT shows them, records expanded, a PTR
//! read through (`p.x`), and conditions on a Float.

use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};
use zxc_debug::expr::{self, Scope, Syntax};
use zxc_debug::Addr;

const PROG: &str = "TYPE point
    x AS UByte
    y AS Integer
END TYPE
TYPE thing
    name(0 TO 3) AS UByte
    pos AS point
    speed AS Float
    next AS thing PTR
    f AS Fixed
END TYPE
DIM a AS thing
DIM b AS thing
DIM t(2) AS thing
DIM p AS thing PTR
DIM i AS UByte
DIM w AS Float
DIM fx AS Fixed
DIM s AS String
a.pos.x = 7
a.pos.y = -300
a.speed = 1.5
a.f = 2.25
a.name(0) = 65: a.name(1) = 66
b = a
b.pos.x = b.pos.x + 2
p = @t(1)
p.pos.y = 1234
p.next = @a
PRINT a.pos.x; \" \"; a.pos.y; \" \"; a.speed; \" \"; a.f; \" \"; CHR$(a.name(0)); CHR$(a.name(1))
PRINT b.pos.x; \" \"; b.speed * 2; \" \"; t(1).pos.y; \" \"; p.next.pos.x
FOR i = 0 TO 2
    t(i).pos.x = i * 10
NEXT i
PRINT t(0).pos.x + t(1).pos.x + t(2).pos.x
SUB bump(q AS thing, n AS UByte)
    q.pos.x = q.pos.x + n
END SUB
FUNCTION first() AS thing PTR
    RETURN @t(2)
END FUNCTION
bump(a, 3)
bump(t(2), 1)
PRINT a.pos.x; \" \"; first().pos.x; \" \"; @a.pos - @a
w = a.speed / 3
fx = a.f * 2
s = \"rec\"
FOR i = 1 TO 4
    w = w + 0.5
NEXT i
POKE 40000, 1
";
const LINE_END: u32 = 51;

fn build(p: Profile) -> Build {
    let o = Options { profile: p, ..Options::default() };
    zxc::build_basic(&[SourceFile::new("prog.bas", PROG)], &[], &|_, _| None, &o).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

#[test]
fn records_run() {
    for p in [Profile::Debug, Profile::Release] {
        let b = build(p);
        let r = Session::new(&b, None, false).finish(5_000_000);
        assert!(r.returned, "{p:?}");
        let text = zxc::run::screen_text(&r.machine);
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        assert_eq!(&lines[..4], ["7 -300 1.5 2.25 AB", "9 3 1234 7", "30", "10 21 4"], "{p:?}:\n{text}");
    }
}

/// The debugger at the last line: Float, Fixed, String, a record (padding
/// hidden), an array of records, a PTR followed, and a condition on a
/// Float evaluated as the program would.
#[test]
fn records_floats_in_the_debugger() {
    let b = build(Profile::Debug);
    let d = &b.debug;
    assert_eq!(PROG.lines().nth(LINE_END as usize - 1), Some("POKE 40000, 1"));
    let bps: Vec<u16> = d.breakpoints("prog.bas", LINE_END).iter().map(|a| a.addr).collect();
    assert!(!bps.is_empty());
    let mut s = Session::new(&b, None, false);
    while !bps.contains(&s.pc()) {
        assert!(!s.done() && s.steps < 5_000_000, "the breakpoint was not reached");
        s.step();
    }
    let regs = s.regs();
    let m = |a: u16| s.machine.peek(a);
    let scope = Scope { regs: regs.clone(), mem: &m, outer: false };
    let show = |e: &str| {
        let v = expr::evaluate(d, e, Syntax::Basic, &scope);
        v.value.unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(show("w"), "2.5");
    assert_eq!(show("fx"), "4.5");
    assert_eq!(show("s"), "\"rec\"");
    assert_eq!(show("a.speed"), "1.5");
    assert_eq!(show("a.pos.y"), "-300");
    assert_eq!(show("a.pos"), "{x = 10, y = -300}");
    assert_eq!(show("p.pos.y"), "1234");
    assert_eq!(show("p.next.pos.x"), "10");
    assert_eq!(show("t(2).pos.x"), "21");
    let a = show("a");
    assert!(a.starts_with("{name = [65, 66, 0, 0], pos = {x = 10, y = -300}, speed = 1.5, next = $0000, f = 2.25"), "{a}");
    // Conditions on a Float (and through a PTR).
    for (c, want) in [("w > 2.25", true), ("w < 2.5", false), ("w = 2.5", true), ("p.pos.y = 1234 AND a.speed > 1", true)] {
        let k = expr::compile(d, c, Syntax::Basic, Addr::flat(regs.pc)).unwrap_or_else(|e| panic!("{c}: {e}"));
        assert_eq!(k.eval(&regs, &m), Ok(want), "{c}");
    }
}

/// Record initialisers (M6.5, a zxc extension like TYPE): a record, an
/// array of records with trailing fields left out, a nested record and
/// an array field, an address field (`@name`), in a global and in a SUB;
/// and the errors.
#[test]
fn record_initialisers() {
    let src = "TYPE pstep
    cmd AS UByte
    a AS Byte
    n AS UInteger
END TYPE
TYPE wave
    delay AS UByte
    path AS pstep PTR
    home AS pstep
    xy(1) AS Integer
END TYPE
DIM p(2) AS pstep => {{1, -2, 300}, {2, 5}, {255}}
DIM w AS wave => {7, @p, {9, -1, 2}, {-5, 1000}}
DIM q AS pstep PTR
SUB local
    DIM s(1) AS pstep => {{3, 4, 5}, {6}}
    PRINT s(0).cmd; \" \"; s(0).a; \" \"; s(0).n; \" \"; s(1).cmd; \" \"; s(1).n
END SUB
PRINT p(0).cmd; \" \"; p(0).a; \" \"; p(0).n; \" \"; p(1).a; \" \"; p(1).n; \" \"; p(2).cmd
q = w.path
PRINT w.delay; \" \"; q.n; \" \"; w.home.cmd; \" \"; w.home.a; \" \"; w.xy(0); \" \"; w.xy(1)
local()
";
    for p in [Profile::Debug, Profile::Release] {
        let o = Options { profile: p, ..Options::default() };
        let b = zxc::build_basic(&[SourceFile::new("init.bas", src)], &[], &|_, _| None, &o).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let r = Session::new(&b, None, false).finish(5_000_000);
        assert!(r.returned, "{p:?}");
        let text = zxc::run::screen_text(&r.machine);
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        assert_eq!(&lines[..3], ["1 -2 300 5 0 255", "7 300 9 -1 -5 1000", "3 4 5 6 0"], "{p:?}:\n{text}");
    }
    let err = |body: &str| {
        let src = format!("TYPE pstep\n    cmd AS UByte\n    n AS UInteger\nEND TYPE\n{body}\n");
        match zxc::build_basic(&[SourceFile::new("e.bas", &src)], &[], &|_, _| None, &Options::default()) {
            Ok(_) => panic!("built:\n{src}"),
            Err(e) => e.join("\n"),
        }
    };
    let e = err("DIM s AS pstep => {1, 2, 3}");
    assert!(e.contains("e.bas:5:19: error: 3 values for the 2 fields of pstep"), "{e}");
    let e = err("DIM s(1) AS pstep => {{1}, {2}, {3}}");
    assert!(e.contains("the initialiser has 3 records for 2 elements"), "{e}");
    let e = err("DIM s AS pstep = 4");
    assert!(e.contains("a pstep's initial value is the list of its fields: => {...}"), "{e}");
    let e = err("DIM k AS UByte\nDIM s AS pstep => {k, 2}");
    assert!(e.contains("cmd: a record's initial values must be constant"), "{e}");
}
