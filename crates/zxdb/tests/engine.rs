//! The engine on real builds: breakpoints by file:line with conditions
//! lowered to the emulator (one stop, however many false hits), stepping
//! into / over / out by line, run to a line, the call stack with
//! arguments, typed locals and watches, data breakpoints, the mixed view,
//! step back, and a BASIC program stopped on a line reading a record field
//! of asm data (`;@ struct` / `;@ var`).

use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};
use zxdb::{Access, Engine, StepKind, StopKind, Test, regs};

mod common;
use common::*;

const L_ADD_BODY: u32 = 7;
const L_ADD_RET: u32 = 8;
const L_MOVE_X: u32 = 13;
const L_MOVE_Y: u32 = 14;
const L_CALL_MOVE: u32 = 25;
const L_TOTAL: u32 = 26;
const L_RETURN: u32 = 28;

fn build_c(p: Profile) -> Build {
    zxc::build_c(&[SourceFile::new("game.c", GAME_C)], &[], &|_, _| None, &Options { profile: p, ..Default::default() })
        .unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn engine(b: &Build) -> Engine {
    let mut e = Engine::new();
    e.set_debug_info(Some(Arc::new(b.debug.clone())));
    e
}

fn line(e: &Engine, s: &Session) -> u32 {
    e.location(s.machine.cpu().pc).map_or(0, |l| l.line)
}

fn local(e: &Engine, s: &Session, name: &str) -> String {
    let r = regs(&s.machine);
    let mem = |a: u16| s.machine.peek(a);
    e.evaluate(name, &r, &mem, 0).value.unwrap_or_else(|x| format!("<{x}>"))
}

#[test]
fn conditional_breakpoint_runs_in_the_emulator() {
    let b = build_c(Profile::Debug);
    let mut e = engine(&b);
    let mut s = Session::new(&b, None, false);
    let id = e.add_breakpoint("game.c", L_MOVE_X, Some("dx == 5 && p->x > 10")).unwrap();
    let bp = e.breakpoints().iter().find(|x| x.id == id).unwrap();
    assert!(!bp.sites.is_empty());
    for site in &bp.sites {
        let Test::Machine(text) = &site.test else { panic!("not lowered: {:?}", site.test) };
        assert!(text.contains("peek") || text.contains("IX"), "{text}");
    }
    e.install(&mut s.machine);
    // Every early stop of the machine is counted: the condition is false
    // five times and the machine never stops for those.
    let mut early = 0;
    let mut stop = None;
    for _ in 0..200 {
        let st = s.machine.run_frame();
        if st.breakpoint {
            early += 1;
            if let zxdb::Verdict::Stop(x) = e.on_stop(&mut s.machine) {
                stop = Some(x);
                break;
            }
        }
    }
    let stop = stop.expect("no stop");
    assert_eq!(early, 1, "the emulator stopped for false conditions");
    assert_eq!(stop.kind, StopKind::Breakpoint { id });
    assert_eq!(stop.at.as_ref().unwrap().line, L_MOVE_X);
    assert_eq!(local(&e, &s, "dx"), "5");
    // pts[1] was moved once (i = 1): x = 10 + 1, y = add(1, 1).
    assert_eq!(local(&e, &s, "p->x"), "11");
    assert_eq!(local(&e, &s, "p->y"), "2");
    assert_eq!(local(&e, &s, "pts[1].x + 1"), "12");
    assert_eq!(local(&e, &s, "pts[2]"), "{x = 22, y = 3}");
    assert_eq!(e.breakpoints()[0].hits, 1);

    // The call stack, with arguments.
    let r = regs(&s.machine);
    let mem = |a: u16| s.machine.peek(a);
    let st = e.stack(&r, &mem);
    assert_eq!(st[0].function.as_deref(), Some("move"));
    assert_eq!(st[0].args.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["p", "dx"]);
    assert_eq!(st[0].args[1].value.as_deref(), Ok("5"));
    assert_eq!(st[1].function.as_deref(), Some("main"));
    assert_eq!(st[1].line, L_CALL_MOVE);
    // main's i, read in the outer frame (a debug build keeps it in memory).
    let i = e.evaluate("i", &r, &mem, 1);
    assert_eq!(i.value.as_deref(), Ok("5"), "{i:?}");
    let locals = e.locals(&r, &mem, 0);
    assert!(locals.iter().any(|l| l.name == "dx" && l.value.as_deref() == Ok("5")), "{locals:?}");
    let globals = e.globals(&r, &mem);
    assert!(globals.iter().any(|g| g.name == "total"), "{globals:?}");
    // A record expands to its fields.
    let p = e.evaluate("*p", &r, &mem, 0);
    let (ty, place) = p.children.clone().expect("a record expands");
    let fields = e.expand(&ty, &place, &mem);
    assert_eq!(fields.iter().map(|f| (f.name.as_str(), f.value.as_deref().unwrap())).collect::<Vec<_>>(), [("x", "11"), ("y", "2")]);
    // Hover: the member chain under the mouse.
    let h = e.hover("    p->x = p->x + dx;", 7, &r, &mem, 0).unwrap();
    assert_eq!((h.name.as_str(), h.value.as_deref()), ("p->x", Ok("11")));
}

#[test]
fn stepping_by_line() {
    let b = build_c(Profile::Debug);
    let mut e = engine(&b);
    let mut s = Session::new(&b, None, false);
    e.add_breakpoint("game.c", L_MOVE_X, Some("dx == 2")).unwrap();
    e.install(&mut s.machine);
    let stop = e.run(&mut s.machine, 100).expect("breakpoint");
    assert_eq!(stop.at.unwrap().line, L_MOVE_X);
    e.clear();
    e.install(&mut s.machine);

    // Over: the next line of move.
    e.begin_step(&mut s.machine, StepKind::Over).unwrap();
    let st = e.run(&mut s.machine, 10).expect("step over");
    assert_eq!(st.kind, StopKind::Step);
    assert_eq!(line(&e, &s), L_MOVE_Y);
    // Into: add's first line, past its prologue (the arguments are home).
    e.begin_step(&mut s.machine, StepKind::Into).unwrap();
    e.run(&mut s.machine, 10).expect("step into");
    assert_eq!(line(&e, &s), L_ADD_BODY);
    assert_eq!(local(&e, &s, "a"), "2");
    assert_eq!(local(&e, &s, "b"), "1");
    e.begin_step(&mut s.machine, StepKind::Over).unwrap();
    e.run(&mut s.machine, 10).expect("step over");
    assert_eq!(line(&e, &s), L_ADD_RET);
    assert_eq!(local(&e, &s, "s"), "3");
    // Out: back in move, inside the line that called add.
    e.begin_step(&mut s.machine, StepKind::Out).unwrap();
    let st = e.run(&mut s.machine, 10).expect("step out");
    assert_eq!(line(&e, &s), L_MOVE_Y);
    assert!(st.mid_line);
    // Over from the end of move: main's next line.
    e.begin_step(&mut s.machine, StepKind::Over).unwrap();
    e.run(&mut s.machine, 10).expect("step over");
    let mut l = line(&e, &s);
    if l != L_TOTAL {
        // (the closing brace of move may have code: one more step)
        e.begin_step(&mut s.machine, StepKind::Over).unwrap();
        e.run(&mut s.machine, 10).expect("step over");
        l = line(&e, &s);
    }
    assert_eq!(l, L_TOTAL);
    // Over the call of move: no stop inside it.
    e.begin_step(&mut s.machine, StepKind::Over).unwrap();
    e.run(&mut s.machine, 10).expect("step over");
    let l = line(&e, &s);
    assert!(l == 24 || l == L_CALL_MOVE, "{l}");
    if l == 24 {
        e.begin_step(&mut s.machine, StepKind::Over).unwrap();
        e.run(&mut s.machine, 10).expect("step over");
    }
    assert_eq!(line(&e, &s), L_CALL_MOVE);
    e.begin_step(&mut s.machine, StepKind::Over).unwrap();
    e.run(&mut s.machine, 10).expect("step over");
    assert_eq!(line(&e, &s), L_TOTAL);
    // Run to a line.
    assert_eq!(e.run_to_line(&mut s.machine, "game.c", L_RETURN).unwrap(), L_RETURN);
    e.run(&mut s.machine, 100).expect("run to line");
    assert_eq!(line(&e, &s), L_RETURN);
    let total = local(&e, &s, "total");
    assert_ne!(total, "0");
}

#[test]
fn data_breakpoint_on_a_global() {
    let b = build_c(Profile::Debug);
    let mut e = engine(&b);
    let mut s = Session::new(&b, None, false);
    // Stop first where main's frame exists, then watch.
    e.add_breakpoint("game.c", L_CALL_MOVE, None).unwrap();
    e.install(&mut s.machine);
    e.run(&mut s.machine, 100).expect("breakpoint");
    e.clear();
    let id = e.add_data_breakpoint("total", Access::Write, &s.machine).unwrap();
    e.install(&mut s.machine);
    let st = e.run(&mut s.machine, 100).expect("data breakpoint");
    let StopKind::Data { id: got, write, old, new, .. } = st.kind.clone() else { panic!("{st:?}") };
    assert_eq!(got, id);
    assert!(write);
    assert_eq!(st.at.as_ref().unwrap().line, L_TOTAL);
    assert_eq!(old, vec![0, 0]);
    // total = 0 + pts[0].x, pts[0].x = 0 + 0: written, unchanged. The
    // next write changes it.
    let st = e.run(&mut s.machine, 100).expect("data breakpoint");
    let StopKind::Data { new: n2, .. } = st.kind else { panic!() };
    assert_ne!(n2, new);
    // An element of an array of records.
    let id2 = e.add_data_breakpoint("pts[3].y", Access::Write, &s.machine).unwrap();
    e.remove(id);
    e.install(&mut s.machine);
    let st = e.run(&mut s.machine, 100).expect("data breakpoint");
    assert!(matches!(st.kind, StopKind::Data { id, .. } if id == id2));
    assert_eq!(st.at.as_ref().unwrap().line, L_MOVE_Y);
}

#[test]
fn optimised_out_is_said_so() {
    let b = build_c(Profile::Release);
    let mut e = engine(&b);
    let mut s = Session::new(&b, None, false);
    // (In a release build `add` is inlined into `move`, and `move` into
    // main's loop: `return s` has no code of its own there, the sum does;
    // the stack shows add and move as frames of their own.)
    e.add_breakpoint("game.c", L_ADD_BODY, None).unwrap();
    e.install(&mut s.machine);
    e.run(&mut s.machine, 100).expect("breakpoint");
    let r = regs(&s.machine);
    let mem = |a: u16| s.machine.peek(a);
    // Whatever the release build kept: a value, or optimised out; and a
    // condition on a variable it did not keep is an error, not a guess.
    for l in e.locals(&r, &mem, 0) {
        if let Err(x) = &l.value {
            assert!(x.contains("optimised out"), "{l:?}");
        }
    }
    let frames = e.stack(&r, &mem);
    assert!(frames.len() >= 2, "{frames:?}");
}

#[test]
fn mixed_view_interleaves_source_and_code() {
    let b = build_c(Profile::Debug);
    let e = engine(&b);
    let s = Session::new(&b, None, false);
    let d = e.debug_info().unwrap();
    let f = d.function("add").unwrap();
    let mem = |a: u16| s.machine.peek(a);
    let src = |p: &str| (p == "game.c").then(|| GAME_C.to_string());
    let rows = zxdb::mixed::mixed_function(d, f.entry.addr, &mem, &src);
    let text = zxdb::mixed::render(&rows, None);
    assert!(text.contains("game.c:7:     int s = a + b;"), "{text}");
    assert!(text.contains("game.c:8:     return s;"), "{text}");
    assert!(rows.iter().any(|r| matches!(r, zxdb::mixed::MixedRow::Instr { stmt: true, .. })));
    // Lines appear in address order, each before its code.
    let first_src = text.lines().position(|l| l.starts_with("game.c:")).unwrap();
    let first_ins = text.lines().position(|l| l.contains(&format!("{:04X}", f.entry.addr))).unwrap();
    assert!(first_src < first_ins, "{text}");
}

#[test]
fn step_back_finds_the_previous_line() {
    let b = build_c(Profile::Debug);
    let mut e = engine(&b);
    let mut s = Session::new(&b, None, false);
    let start = s.machine.save_state();
    e.add_breakpoint("game.c", L_MOVE_Y, Some("dx == 3")).unwrap();
    e.install(&mut s.machine);
    e.run(&mut s.machine, 100).expect("breakpoint");
    let now = s.machine.instruction_count();
    let here = e.location(s.machine.cpu().pc);
    let sp = s.machine.cpu().sp;
    // From the state at the start, the last statement before now.
    let mut scratch = zx::Machine::new_boxed(zx::Model::Spectrum48k);
    scratch.load_state(&start).unwrap();
    let back = e.last_statement_before(&mut scratch, now, here.as_ref(), sp).expect("a previous line");
    // Going there (load and run to the count) lands on move's first line.
    let mut m = zx::Machine::new_boxed(zx::Model::Spectrum48k);
    m.load_state(&start).unwrap();
    m.run_instructions(back - m.instruction_count());
    assert_eq!(e.location(m.cpu().pc).unwrap().line, L_MOVE_X);
}

// ------------------------------------------------------------ BASIC

fn files(list: &[(&str, &str)]) -> impl Fn(&str) -> io::Result<Vec<u8>> {
    let map: HashMap<String, Vec<u8>> = list.iter().map(|(k, v)| (k.to_string(), v.as_bytes().to_vec())).collect();
    move |p: &str| map.get(p).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found"))
}



#[test]
fn basic_line_and_a_record_field() {
    let manifest = "name = \"hero\"\nsource = \"main.bas\"\nsources = [\"hero.asm\"]\nformats = [\"tap\"]\n\n[compile]\nopt = \"debug\"\n";
    let list = [(zx_pack_manifest(), manifest), ("main.bas", MAIN_BAS), ("hero.asm", HERO_ASM)];
    let read = files(&list);
    let m = zx_pack::include::read_manifest(&read).unwrap();
    let pb = zxc::project::build_project(&m, &read).unwrap_or_else(|e| panic!("{e}"));
    let mut e = engine(&pb.build);
    // One variable, typed by the `;@ var` (asm.bas binds it too).
    assert_eq!(pb.build.debug.variables.iter().filter(|v| v.name == "hero").count(), 1);
    let mut s = Session::new(&pb.build, None, true);
    let id = e.add_breakpoint("main.bas", 5, Some("n = 7")).unwrap();
    assert!(matches!(e.breakpoints()[0].sites[0].test, Test::Machine(_)), "{:?}", e.breakpoints()[0]);
    e.install(&mut s.machine);
    let st = e.run(&mut s.machine, 500).expect("breakpoint");
    assert_eq!(st.kind, StopKind::Breakpoint { id });
    assert_eq!(st.at.unwrap().line, 5);
    assert_eq!(local(&e, &s, "n"), "7");
    assert_eq!(local(&e, &s, "hero.score"), "1007");
    assert_eq!(local(&e, &s, "HERO.Lives"), "3");
    assert_eq!(local(&e, &s, "hero.score > 1000 AND n < 10"), "true");
}

fn zx_pack_manifest() -> &'static str {
    zx_pack::include::MANIFEST
}

/// Graphics statements (M6) step line by line like any other: over PLOT,
/// DRAW (a line and an arc: zxc's arc SUB is library code), CIRCLE and
/// POINT; a Float local stays readable between them.
#[test]
fn stepping_through_graphics() {
    const SRC: &str = "#include <point.bas>\nDIM a AS Float = 1.5\nPLOT 10, 10\nDRAW 40, 30\nDRAW 30, 0, a\nCIRCLE 128, 96, 20\nPOKE 40000, POINT(10, 10)\nPRINT a\n";
    for p in [Profile::Debug, Profile::Release] {
        let b = zxc::build_basic(&[SourceFile::new("g.bas", SRC)], &[], &|_, _| None, &Options { profile: p, ..Default::default() })
            .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let mut e = engine(&b);
        let mut s = Session::new(&b, None, false);
        e.add_breakpoint("g.bas", 3, None).unwrap();
        e.install(&mut s.machine);
        e.run(&mut s.machine, 100).expect("breakpoint");
        assert_eq!(line(&e, &s), 3);
        e.clear();
        e.install(&mut s.machine);
        let mut seen = vec![3];
        for _ in 0..5 {
            e.begin_step(&mut s.machine, StepKind::Over).unwrap();
            e.run(&mut s.machine, 50).expect("step over");
            let f = e.location(s.machine.cpu().pc).map(|l| l.file.clone());
            assert_eq!(f.as_deref(), Some("g.bas"), "{p:?}: stopped in {f:?}");
            seen.push(line(&e, &s));
            assert_eq!(local(&e, &s, "a"), "1.5");
        }
        assert_eq!(seen, [3, 4, 5, 6, 7, 8], "{p:?}");
        // Into an arc: zxc's own code is not stepped into.
        let mut s = Session::new(&b, None, false);
        e.add_breakpoint("g.bas", 5, None).unwrap();
        e.install(&mut s.machine);
        e.run(&mut s.machine, 100).expect("breakpoint");
        e.clear();
        e.install(&mut s.machine);
        e.begin_step(&mut s.machine, StepKind::Into).unwrap();
        e.run(&mut s.machine, 50).expect("step into");
        let l = e.location(s.machine.cpu().pc).unwrap();
        assert_eq!((l.file.as_str(), l.line), ("g.bas", 6), "{p:?}");
    }
}

/// BASIC M6 values in the debugger: a Float, a Fixed, a TYPE record (with
/// a Float field), an array of Floats and a String, at a breakpoint whose
/// condition is on a Float (the engine reads it, the emulator stops once).
#[test]
fn basic_floats_records_and_strings() {
    const SRC: &str = "TYPE Pt
    x AS Integer
    y AS Float
END TYPE
DIM p AS Pt
DIM f AS Float
DIM q AS Fixed
DIM s AS String
DIM a(3) AS Float
DIM i AS UByte
FOR i = 0 TO 3
    f = f + 0.25
    q = q + 1.5
    a(i) = f * 2
    p.x = p.x + 1
    p.y = f / 2
    s = s + \"ab\"
NEXT i
PRINT f
";
    for prof in [Profile::Debug, Profile::Release] {
        let b = zxc::build_basic(&[SourceFile::new("v.bas", SRC)], &[], &|_, _| None, &Options { profile: prof, ..Default::default() })
            .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let mut e = engine(&b);
        let mut s = Session::new(&b, None, false);
        e.add_breakpoint("v.bas", 17, Some("f > 0.6")).unwrap();
        e.install(&mut s.machine);
        let st = e.run(&mut s.machine, 200).expect("breakpoint");
        assert_eq!(st.at.unwrap().line, 17, "{prof:?}");
        assert_eq!(local(&e, &s, "f"), "0.75", "{prof:?}");
        assert_eq!(local(&e, &s, "q"), "4.5", "{prof:?}");
        assert_eq!(local(&e, &s, "i"), "2", "{prof:?}");
        assert_eq!(local(&e, &s, "p.x"), "3", "{prof:?}");
        assert_eq!(local(&e, &s, "p.y"), "0.375", "{prof:?}");
        assert_eq!(local(&e, &s, "s"), "\"abab\"", "{prof:?}");
        assert_eq!(local(&e, &s, "a(2)"), "1.5", "{prof:?}");
        assert_eq!(local(&e, &s, "a"), "[0.5, 1, 1.5, 0]", "{prof:?}");
        assert_eq!(local(&e, &s, "f * 2 = a(2) AND q > 4"), "true", "{prof:?}");
        // The record expands to its fields.
        let r = regs(&s.machine);
        let mem = |x: u16| s.machine.peek(x);
        let v = e.evaluate("p", &r, &mem, 0);
        let (ty, place) = v.children.clone().expect("a record expands");
        let fields = e.expand(&ty, &place, &mem);
        assert_eq!(fields.iter().map(|f| (f.name.as_str(), f.value.as_deref().unwrap())).collect::<Vec<_>>(), [("x", "3"), ("y", "0.375")], "{prof:?}");
        // The variables view lists them all, with values (a release build
        // may keep a main-program variable as one of main's locals).
        let mut g = e.globals(&r, &mem);
        g.extend(e.locals(&r, &mem, 0));
        for n in ["f", "q", "p", "s", "a", "i"] {
            assert!(g.iter().any(|x| x.name == n && x.value.is_ok()), "{prof:?}: {n} in {g:?}");
        }
    }
}
