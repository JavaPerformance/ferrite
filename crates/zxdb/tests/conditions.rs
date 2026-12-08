//! Breakpoint conditions in C and BASIC: the condition lowered to the
//! emulator's language (`zx::Condition`) has the value the engine computes
//! from the source expression, for every type and operator, over random
//! variable values; Float and string conditions are tested by the engine
//! (and say so); a variable the build does not keep at the address is an
//! error, never a guess.

use std::sync::Arc;

use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};
use zxc_debug::expr::{self, Lowered, Scope, Syntax};
use zxc_debug::{Addr, DebugInfo};
use zxdb::{Engine, regs};

mod common;
use common::GAME_C;

const BASIC: &str = "\
DIM b AS Byte = -5
DIM ub AS UByte = 200
DIM w AS Integer = -300
DIM uw AS UInteger = 40000
DIM l AS Long = -100000
DIM ul AS ULong = 3000000000
DIM s$ = \"HERO\"
DIM i AS UByte
FOR i = 1 TO 3
    b = b + 1
NEXT i
";
const L_LOOP: u32 = 10;

/// A small deterministic generator.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn stop_at(b: &Build, file: &str, line: u32, cond: Option<&str>, interrupts: bool) -> (Engine, Session) {
    let mut e = Engine::new();
    e.set_debug_info(Some(Arc::new(b.debug.clone())));
    let mut s = Session::new(b, None, interrupts);
    e.add_breakpoint(file, line, cond).unwrap();
    e.install(&mut s.machine);
    e.run(&mut s.machine, 200).expect("breakpoint");
    e.clear();
    e.install(&mut s.machine);
    (e, s)
}

/// Host value and emulator value of each condition, equal; returns the
/// host values.
fn compare(d: &DebugInfo, s: &Session, syntax: Syntax, conds: &[&str]) -> Vec<bool> {
    let r = regs(&s.machine);
    let mem = |a: u16| s.machine.peek(a);
    let mut out = Vec::new();
    for c in conds {
        let compiled = expr::compile(d, c, syntax, Addr::flat(r.pc)).unwrap_or_else(|e| panic!("{c}: {e}"));
        let host = compiled.eval(&r, &mem).unwrap();
        match compiled.lower() {
            Lowered::Machine(text) => {
                let mc = zx::Condition::parse(&text).unwrap_or_else(|e| panic!("{c}: {text}: {e}"));
                let v = mc.value(s.machine.cpu(), &mem, 0, 0) != 0;
                assert_eq!(v, host, "{c}\n  lowered: {text}");
            }
            Lowered::Host(why) => panic!("{c} was not lowered: {why}"),
        }
        out.push(host);
    }
    out
}

/// Random bytes into the variables named.
fn scramble(d: &DebugInfo, s: &mut Session, syntax: Syntax, names: &[&str], rng: &mut Rng) {
    let r = regs(&s.machine);
    let places: Vec<(u16, u16)> = {
        let mem = |a: u16| s.machine.peek(a);
        let scope = Scope { regs: r, mem: &mem, outer: false };
        names.iter().map(|n| expr::address_of(d, n, syntax, &scope).map(|(a, l, _)| (a, l)).unwrap()).collect()
    };
    for (a, len) in places {
        for k in 0..len {
            // Small values often (comparisons near the edges), any byte too.
            let v = match rng.next() % 4 {
                0 => 0,
                1 => 0xFF,
                _ => rng.next() as u8,
            };
            s.machine.poke(a.wrapping_add(k), v);
        }
    }
}

#[test]
fn c_conditions_lower_exactly() {
    let b = zxc::build_c(&[SourceFile::new("game.c", GAME_C)], &[], &|_, _| None, &Options { profile: Profile::Debug, ..Default::default() })
        .unwrap();
    let (_e, mut s) = stop_at(&b, "game.c", 13, Some("dx == 5"), false);
    let d = &b.debug;
    let conds = [
        "dx == 5",
        "p->x > 10",
        "p->x + dx * 3 - 7 < 100",
        "-p->y < 0",
        "~dx == -6",
        "(p->x & 0xFF) != 0",
        "p->x / 3 == 3",
        "p->x % 7 == 4",
        "total >= 0 || dx",
        "!dx",
        "pts[dx & 3].x == p->x",
        "pts[2].y << 2 > 8",
        "p->x >> 1 == 5",
        "p->x * p->x > 100",
        "total + 1 == 0",
        "0xFFFF == -1",
        "p == &pts[1]",
        "(*p).y == p->y",
        "pts[1].x ^ 3 | 1",
        "dx > 4 && dx < 6",
        "40000u > dx",
        "p->x * 1000 < 0",
    ];
    let first = compare(d, &s, Syntax::C, &conds);
    assert_eq!(
        first,
        [
            true, true, true, true, true, true, true, true, true, false, true, true, true, true, false, true, true, true, true, true, true,
            false
        ]
    );
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..300 {
        scramble(d, &mut s, Syntax::C, &["pts", "total", "dx"], &mut rng);
        compare(d, &s, Syntax::C, &conds);
    }
}

#[test]
fn basic_conditions_lower_exactly() {
    let src = [SourceFile::new("t.bas", BASIC)];
    let b = zxc::build_basic(&src, &[], &|_, _| None, &Options { profile: Profile::Debug, ..Default::default() }).unwrap();
    let (e, mut s) = stop_at(&b, "t.bas", L_LOOP, Some("i = 3"), true);
    let d = &b.debug;
    let conds = [
        "b < 0 AND ub > 100",
        "w * 2 = -600",
        "uw > 30000",
        "l < -50000",
        "ul > 2000000000",
        "b + ub = 197",
        "NOT b",
        "b bAND 3",
        "uw SHR 1 = 20000",
        "l MOD 7 = -5",
        "i = 3 OR ub < 0",
        "i = 3 XOR b < 0",
        "-w > 299",
        "uw - 50000 < 0",
        "ul + ul > 5000000000",
        "w > 2.5 OR b <= -2.5",
        "l = -100000.0",
        "bNOT ub = -201",
        "ub SHL 2 = 800",
    ];
    let first = compare(d, &s, Syntax::Basic, &conds);
    assert_eq!(
        first,
        [true, true, true, true, true, true, false, true, true, true, true, false, true, true, true, true, true, true, true]
    );
    let mut rng = Rng(12345);
    for _ in 0..300 {
        scramble(d, &mut s, Syntax::Basic, &["b", "ub", "w", "uw", "l", "ul"], &mut rng);
        compare(d, &s, Syntax::Basic, &conds);
    }
    // Strings: tested by the engine (with the reason).
    let r = regs(&s.machine);
    let mem = |a: u16| s.machine.peek(a);
    for (c, want) in [("s$ = \"HERO\"", true), ("s$ < \"ABC\"", false), ("s$ <> \"\" AND i = 3", true)] {
        let compiled = expr::compile(d, c, Syntax::Basic, Addr::flat(r.pc)).unwrap();
        assert!(matches!(compiled.lower(), Lowered::Host(_)), "{c}");
        assert_eq!(compiled.eval(&r, &mem).unwrap(), want, "{c}");
    }
    // Watches show typed values.
    for (w, want) in [("s$", "\"HERO\""), ("i", "3"), ("I * 2", "6")] {
        assert_eq!(e.evaluate(w, &r, &mem, 0).value.as_deref(), Ok(want), "{w}");
    }
}

#[test]
fn host_conditions_stop_through_the_engine() {
    let src = [SourceFile::new("t.bas", BASIC)];
    let b = zxc::build_basic(&src, &[], &|_, _| None, &Options { profile: Profile::Debug, ..Default::default() }).unwrap();
    let mut e = Engine::new();
    e.set_debug_info(Some(Arc::new(b.debug.clone())));
    let mut s = Session::new(&b, None, true);
    // A string compared: the engine tests it at each hit.
    let id = e.add_breakpoint("t.bas", L_LOOP, Some("s$ = \"HERO\" AND i * 2 > 5")).unwrap();
    assert!(matches!(e.breakpoints()[0].sites[0].test, zxdb::Test::Host(..)));
    e.install(&mut s.machine);
    let st = e.run(&mut s.machine, 200).expect("stop");
    assert_eq!(st.kind, zxdb::StopKind::Breakpoint { id });
    let r = regs(&s.machine);
    let mem = |a: u16| s.machine.peek(a);
    assert_eq!(e.evaluate("i", &r, &mem, 0).value.as_deref(), Ok("3"));
}

/// Fixed and Float (BASIC M6; zxbc builds through `.dbg` import) on a
/// hand-made build description: Fixed lowers exactly, Float is the
/// engine's.
#[test]
fn fixed_and_float() {
    use zxc_debug::{LocRange, Location, Type, Variable};
    let mut d = DebugInfo::new("test", "debug");
    let fx = d.add_type(Type::Fixed);
    let fl = d.add_type(Type::Float);
    let int = d.add_type(Type::Int { name: "Integer".into(), size: 2, signed: true });
    for (name, ty, a) in [("f", fx, 0x9000u16), ("g", fl, 0x9010), ("n", int, 0x9020)] {
        d.add_variable(Variable {
            name: name.into(),
            ty,
            scope: 0,
            line: 1,
            param: false,
            locs: vec![LocRange { range: None, loc: Location::Static(Addr::flat(a)) }],
        });
    }
    let mut m = zx::Machine::new_boxed(zx::Model::Spectrum48k);
    let put = |m: &mut zx::Machine, a: u16, b: &[u8]| {
        for (i, x) in b.iter().enumerate() {
            m.poke(a + i as u16, *x);
        }
    };
    put(&mut m, 0x9000, &((2.5f64 * 65536.0) as i32).to_le_bytes());
    put(&mut m, 0x9010, &zx_romfp::from_f64(1.25).unwrap());
    put(&mut m, 0x9020, &(-3i16).to_le_bytes());
    let r = regs(&m);
    let mem = |a: u16| m.peek(a);
    let fixed = ["f > 2", "f = 2.5", "f + 1 > 3.25", "f - 0.5 = 2", "-f > n", "f + n < 0", "f >= 2.5 AND f < 2.50001"];
    for c in fixed {
        let compiled = expr::compile(&d, c, Syntax::Basic, Addr::flat(0x8000)).unwrap();
        let host = compiled.eval(&r, &mem).unwrap();
        let Lowered::Machine(text) = compiled.lower() else { panic!("{c}") };
        let v = zx::Condition::parse(&text).unwrap().value(m.cpu(), &mem, 0, 0) != 0;
        assert_eq!((host, v), (host, host), "{c}: {text}");
        assert!(host, "{c}");
    }
    for (c, want) in [("g > 1", true), ("g * 4 = 5", true), ("g + f > 3.7", true), ("g < n", false), ("g * n = -3.75", true)] {
        let compiled = expr::compile(&d, c, Syntax::Basic, Addr::flat(0x8000)).unwrap();
        assert!(matches!(compiled.lower(), Lowered::Host(_)), "{c}");
        assert_eq!(compiled.eval(&r, &mem).unwrap(), want, "{c}");
    }
    let scope = Scope { regs: r, mem: &mem, outer: false };
    assert_eq!(expr::evaluate(&d, "g", Syntax::Basic, &scope).value.as_deref(), Ok("1.25"));
    assert_eq!(expr::evaluate(&d, "f", Syntax::Basic, &scope).value.as_deref(), Ok("2.5"));
    assert_eq!(expr::evaluate(&d, "g * 2", Syntax::Basic, &scope).value.as_deref(), Ok("2.5"));
}

#[test]
fn errors_name_the_problem() {
    let b = zxc::build_c(&[SourceFile::new("game.c", GAME_C)], &[], &|_, _| None, &Options { profile: Profile::Debug, ..Default::default() })
        .unwrap();
    let mut e = Engine::new();
    e.set_debug_info(Some(Arc::new(b.debug.clone())));
    let err = e.add_breakpoint("game.c", 13, Some("nope > 1")).unwrap_err();
    assert!(err.contains("no variable 'nope'"), "{err}");
    let err = e.add_breakpoint("game.c", 13, Some("p->z")).unwrap_err();
    assert!(err.contains("no field 'z'"), "{err}");
    let err = e.add_breakpoint("game.c", 13, Some("dx ==")).unwrap_err();
    assert!(err.contains("expected a value"), "{err}");
    assert!(e.add_breakpoint("other.c", 3, None).unwrap_err().contains("not part of the build"));
    // A line without code moves to the next line with code.
    let id = e.add_breakpoint("game.c", 11, None).unwrap();
    assert_eq!(e.breakpoints().iter().find(|b| b.id == id).unwrap().line, 13);
}
