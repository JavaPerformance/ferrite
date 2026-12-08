//! BASIC B2 additions of M6 that zxbc 1.19 does not build (zxc
//! extensions, each reported by `check --compat`) or that go through the
//! ROM: GOSUB inside a SUB, dynamic arrays (DIM with run-time bounds, DIM
//! DYNAMIC, REDIM [PRESERVE], ERASE) and their debugger display, array
//! parameters in the debugger, LOAD/SAVE/VERIFY CODE and SCREEN$ and the
//! ZX Printer (LPRINT, LLIST, COPY) under the rom profile, and the errors
//! that name the fix (a Kit game, the INPUT statement).
//!
//! The zxbc-compatible parts (array parameters, optional ByRef
//! parameters) are corpus programs (`tests/basic/compat`), compared with
//! zxbc there.

#[path = "common/rom.rs"]
mod rom;

use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};
use zxc_debug::expr::{self, Scope, Syntax};

fn build(text: &str, p: Profile) -> Build {
    let o = Options { profile: p, ..Options::default() };
    zxc::build_basic(&[SourceFile::new("prog.bas", text)], &[], &|_, _| None, &o).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn errors(text: &str, rom: bool) -> Vec<String> {
    let o = zxc_basic::Options { rom, ..zxc_basic::Options::default() };
    match zxc_basic::compile(&[zxc_basic::Source { path: "prog.bas", text }], &|_, _| None, &o) {
        Ok(_) => Vec::new(),
        Err(ds) => ds.iter().filter(|d| d.is_error()).map(|d| d.to_string()).collect(),
    }
}

/// The `check --compat` codes of a program.
fn compat_codes(text: &str) -> Vec<&'static str> {
    let ds = zxc_basic::check_compat(&[zxc_basic::Source { path: "prog.bas", text }], &|_, _| None, &zxc_basic::Options::default());
    let mut c: Vec<&'static str> = ds.iter().filter_map(|d| d.code).collect();
    c.dedup();
    c
}

fn screen_lines(b: &Build, interrupts: bool) -> Vec<String> {
    let r = Session::new(b, None, interrupts).finish(20_000_000);
    assert!(r.returned, "the program did not return");
    zxc::run::screen_text(&r.machine)
        .lines()
        .map(|l| l.trim_end().to_string())
        .filter(|l| !l.is_empty() && !l.contains("1982 Sinclair Research"))
        .collect()
}

const GOSUB_SUB: &str = "SUB s(n AS UByte)
    DIM k AS UByte = 3
    GOSUB 100
    PRINT \"back\"; k
    IF n > 0 THEN s(n - 1)
    ON n + 1 GOSUB 200, 300
    RETURN
100 PRINT \"in\"; n; k
    k = k + 1
    GOSUB 200
    RETURN
200 PRINT \"two\"; n
    RETURN
300 PRINT \"three\"
    RETURN
END SUB
FUNCTION f(x AS UByte) AS UByte
    DIM r AS UByte
    GOSUB sq
    RETURN r + 1
sq:
    r = x * x
    RETURN
END FUNCTION
s(1)
PRINT f(5); \" \"; f(3)
";

/// GOSUB inside a SUB or FUNCTION: each activation has its own return
/// stack (recursion included); RETURN with no GOSUB pending leaves the
/// SUB, and a FUNCTION's `RETURN value` always returns from it.
#[test]
fn gosub_inside_a_sub() {
    for p in [Profile::Debug, Profile::Release] {
        let lines = screen_lines(&build(GOSUB_SUB, p), false);
        // ON n GOSUB counts from 0 (as zxbc's): s(0) takes 300, s(1)'s
        // ON 2 none.
        assert_eq!(lines, ["in13", "two1", "back4", "in03", "two0", "back4", "three", "26 10"], "{p:?}");
    }
    assert!(compat_codes(GOSUB_SUB).contains(&"Z0106"), "{:?}", compat_codes(GOSUB_SUB));
}

const DYN: &str = "DIM n AS UByte = 4
DIM a(1 TO n) AS Integer
DIM s$(n)
DIM DYNAMIC m(2, 2) AS UByte
DIM i AS UByte
FOR i = 1 TO n
    a(i) = i * 100
    s$(i) = STR$(i) + \"x\"
NEXT i
PRINT a(1); \" \"; a(n); \" \"; UBOUND(a, 1); \" \"; s$(4)
REDIM PRESERVE a(1 TO 6)
PRINT a(4); \" \"; a(6); \" \"; UBOUND(a)
REDIM PRESERVE s$(2)
PRINT s$(2); \" \"; UBOUND(s$, 1)
m(2, 2) = 9
m(1, 0) = 5
PRINT m(2, 2); m(1, 0); UBOUND(m, 0)
REDIM m(3, 1)
PRINT m(2, 1); \" \"; UBOUND(m, 1); UBOUND(m, 2)
SUB t(k AS UByte)
    DIM q(k) AS UInteger
    DIM j AS UByte
    FOR j = 0 TO k
        q(j) = 1000 + j
    NEXT j
    POKE 40001, 1
    PRINT q(k); \" \"; LBOUND(q); \" \"; UBOUND(q)
END SUB
SUB total(v() AS Integer)
    POKE 40002, 1
    PRINT v(4) + v(1)
END SUB
t(3)
t(9)
total(a)
POKE 40000, 1
ERASE a, s$
PRINT \"done\"
";

/// Dynamic arrays: bounds known at run time, DIM DYNAMIC, REDIM
/// (PRESERVE keeps the elements in their order in memory), ERASE, local
/// dynamic arrays freed when the SUB returns (the heap is the same after
/// as before), strings freed with them.
#[test]
fn dynamic_arrays_run() {
    for p in [Profile::Debug, Profile::Release] {
        let lines = screen_lines(&build(DYN, p), false);
        assert_eq!(
            lines,
            ["100 144 4 4x", "144 0 6", "2x 2", "952", "0 31", "1003 0 3", "1009 0 9", "244", "done"],
            "{p:?}"
        );
    }
    let codes = compat_codes(DYN);
    assert!(codes.contains(&"Z0107"), "{codes:?}");
}

/// Run to the first instruction of `line` (prog.bas) and evaluate
/// expressions there, as the debugger shows them.
fn at_line(b: &Build, line: u32, exprs: &[&str]) -> Vec<String> {
    let d = &b.debug;
    let bps: Vec<u16> = d.breakpoints("prog.bas", line).iter().map(|a| a.addr).collect();
    assert!(!bps.is_empty(), "no code at line {line}");
    let mut s = Session::new(b, None, false);
    while !bps.contains(&s.pc()) {
        assert!(!s.done() && s.steps < 20_000_000, "line {line} was not reached");
        s.step();
    }
    let regs = s.regs();
    let m = |a: u16| s.machine.peek(a);
    let scope = Scope { regs, mem: &m, outer: false };
    exprs
        .iter()
        .map(|e| {
            let v = expr::evaluate(d, e, Syntax::Basic, &scope);
            format!("{}: {}", v.type_name, v.value.unwrap_or_else(|x| format!("error: {x}")))
        })
        .collect()
}

fn line_of(text: &str, what: &str) -> u32 {
    text.lines().position(|l| l.trim() == what).unwrap_or_else(|| panic!("no line {what}")) as u32 + 1
}

/// The debugger shows a dynamic array's elements through its descriptor
/// (bounds as the program set them), indexes it, shows a local dynamic
/// array and an array parameter (the caller's array, read through).
#[test]
fn dynamic_arrays_in_the_debugger() {
    let b = build(DYN, Profile::Debug);
    let main = at_line(&b, line_of(DYN, "POKE 40000, 1"), &["a", "a(4)", "a(6)", "m", "s$", "s$(1)"]);
    // a(i) = i * 100 is UByte arithmetic (i is a UByte): 300 is 44.
    assert_eq!(
        main,
        [
            "Integer(): [100, 200, 44, 144, 0, 0]",
            "Integer: 144",
            "Integer: 0",
            "UByte(): [[0, 0], [0, 0], [0, 0], [0, 0]]",
            "String(): [\"\", \"1x\", \"2x\"]",
            "String: \"1x\"",
        ]
    );
    let sub = at_line(&b, line_of(DYN, "POKE 40001, 1"), &["q", "q(2)", "k"]);
    assert_eq!(sub, ["UInteger(): [1000, 1001, 1002, 1003]", "UInteger: 1002", "UByte: 3"]);
    let param = at_line(&b, line_of(DYN, "POKE 40002, 1"), &["v(4)", "v(1)"]);
    assert_eq!(param, ["Integer: 144", "Integer: 100"]);
}

/// The tape blocks of a .tap (each with its flag and parity).
fn tap_blocks(tap: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut o = 0;
    while o + 2 <= tap.len() {
        let n = u16::from_le_bytes([tap[o], tap[o + 1]]) as usize;
        out.push(tap[o + 2..o + 2 + n].to_vec());
        o += 2 + n;
    }
    out
}

/// A standard CODE header block.
fn code_header(name: &str, len: u16, start: u16) -> Vec<u8> {
    let mut b = vec![0x00, 0x03];
    let mut n = name.as_bytes().to_vec();
    n.resize(10, b' ');
    b.extend(n);
    b.extend(len.to_le_bytes());
    b.extend(start.to_le_bytes());
    b.extend(32768u16.to_le_bytes());
    b.push(b.iter().fold(0, |p, x| p ^ x));
    b
}

fn data_block(bytes: &[u8]) -> Vec<u8> {
    let mut b = vec![0xFF];
    b.extend(bytes);
    b.push(b.iter().fold(0, |p, x| p ^ x));
    b
}

/// Run with interrupts on, a key pressed now and then (SAVE's "Start
/// tape, then press any key."), until the program returns.
fn run_pressing(mut s: Session, max_t: u64) -> zxc::run::Run {
    let frame = s.machine.model().frame_tstates() as u64;
    while !s.done() && s.tstates < max_t {
        let down = (s.tstates / frame) % 20 < 4;
        s.machine.key(zx::Key::N, down);
        s.step();
    }
    s.machine.key(zx::Key::N, false);
    s.finish(0)
}

const SAVE: &str = "DIM i AS UByte
FOR i = 0 TO 9
    POKE 40000 + i, i * 7
NEXT i
SAVE \"data\" CODE 40000, 10
SAVE \"a long file name\" CODE 40000, 3
SAVE \"scr\" SCREEN$
PRINT \"saved\"
";

/// SAVE CODE and SCREEN$ through the ROM: the ROM's headers (type 3, the
/// name padded or cut to 10, length, start, 32768) and data blocks.
#[test]
fn save_code_and_screen() {
    let b = build(SAVE, Profile::Release);
    let mut r = run_pressing(Session::new(&b, None, true), 400_000_000);
    assert!(r.returned, "SAVE did not return");
    let tap = r.machine.take_saved_tape().expect("nothing saved");
    let blocks = tap_blocks(&tap);
    assert_eq!(blocks.len(), 6);
    let data: Vec<u8> = (0..10).map(|i| i * 7).collect();
    assert_eq!(blocks[0], code_header("data", 10, 40000));
    assert_eq!(blocks[1], data_block(&data));
    assert_eq!(blocks[2], code_header("a long fil", 3, 40000));
    assert_eq!(blocks[3], data_block(&data[..3]));
    assert_eq!(blocks[4], code_header("scr", 6912, 16384));
    assert_eq!(blocks[5].len(), 6914);
    // (zxbc 1.19's SAVE shows the same prompt, but its blocks never pass
    // the ROM's SA-BYTES entry the emulator records at, so they are not
    // compared here.)
}

const LOAD: &str = "LOAD \"\" CODE
PRINT PEEK 40000; \" \"; PEEK 40009
LOAD \"two\" CODE 50000
PRINT PEEK 50000; \" \"; PEEK 50001
VERIFY \"two\" CODE 50000
PRINT \"verified\"
LOAD \"pic\" SCREEN$
";

/// LOAD CODE (the header's address, or another), LOAD with a name (the
/// other blocks skipped), VERIFY, LOAD SCREEN$.
#[test]
fn load_and_verify() {
    let b = build(LOAD, Profile::Release);
    let mut tape = Vec::new();
    let mut put = |blk: Vec<u8>| {
        tape.extend((blk.len() as u16).to_le_bytes());
        tape.extend(blk);
    };
    let ten: Vec<u8> = (0..10).map(|i| 100 + i).collect();
    put(code_header("one", 10, 40000));
    put(data_block(&ten));
    put(code_header("skip", 2, 30000));
    put(data_block(&[1, 2]));
    put(code_header("two", 2, 60000));
    put(data_block(&[42, 43]));
    put(code_header("two", 2, 60000));
    put(data_block(&[42, 43]));
    let mut pic = vec![0u8; 6912];
    pic[0] = 0xAA;
    pic[6144] = 0x38;
    put(code_header("pic", 6912, 16384));
    put(data_block(&pic));
    let mut s = Session::new(&b, None, true);
    s.machine.load_file("t.tap", &tape).unwrap();
    s.machine.tape_play();
    let r = s.finish(2_000_000_000);
    assert!(r.returned, "LOAD did not return");
    assert_eq!(r.machine.peek(16384), 0xAA, "SCREEN$ not loaded");
    assert_eq!(r.machine.peek(40000), 100);
    assert_eq!(r.machine.peek(50001), 43);
    assert_eq!(r.machine.peek(60000), 0, "LOAD CODE 50000 loaded at the header's address");
}

/// The printer's paper (rows of 32 bytes, ink bits set).
fn paper(m: &zx::Machine) -> Vec<[u8; 32]> {
    let Some((png, rows)) = m.printer_png() else { return Vec::new() };
    // The PNG holds the rows uncompressed (stored deflate blocks), each a
    // filter byte and 32 inverted bytes.
    let at = png.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
    let mut raw: Vec<u8> = Vec::new();
    let mut o = at + 2;
    loop {
        let last = png[o] & 1;
        let n = u16::from_le_bytes([png[o + 1], png[o + 2]]) as usize;
        raw.extend(&png[o + 5..o + 5 + n]);
        o += 5 + n;
        if last == 1 {
            break;
        }
    }
    (0..rows)
        .map(|r| {
            let mut row = [0u8; 32];
            for (i, x) in row.iter_mut().enumerate() {
                *x = !raw[r * 33 + 1 + i];
            }
            row
        })
        .collect()
}

/// LPRINT, COPY and LLIST under the rom profile print what Sinclair
/// BASIC's own statements print (the same ROM routines).
#[test]
fn printer_through_the_rom() {
    let prog = "CLS\nPRINT \"SCREEN\"\nLPRINT \"HELLO\"; 42, \"X\"\nLPRINT TAB 3; \"T\"\nCOPY\n";
    assert!(compat_codes(prog).contains(&"Z0108"));
    let b = build(prog, Profile::Release);
    let mut s = Session::new(&b, None, true);
    s.machine.attach_printer(false);
    let r = s.finish(200_000_000);
    assert!(r.returned);
    let ours = paper(&r.machine);
    let m = rom::MARK;
    let basic = format!("1 POKE {m},1: CLS : PRINT \"SCREEN\": LPRINT \"HELLO\";42,\"X\": LPRINT TAB 3;\"T\": COPY : POKE {m},2\n");
    let theirs = paper(&rom::rom_run_with(&basic, 400_000_000, |m| m.attach_printer(false)).machine);
    // Two LPRINT lines and the screen's 176 lines.
    assert_eq!(ours.len(), 16 + 176, "{} rows printed", ours.len());
    assert!(ours[..8].iter().any(|r| r.iter().any(|b| *b != 0)), "LPRINT printed nothing");
    assert_eq!(ours, theirs, "LPRINT/COPY differ from Sinclair BASIC's");

    // LLIST lists the BASIC program in memory (a compiled program's
    // loader), as BASIC's LLIST does.
    let listing = format!("1 POKE {m},1: LLIST : POKE {m},2\n");
    let theirs = paper(&rom::rom_run_with(&listing, 400_000_000, |m| m.attach_printer(false)).machine);
    let b = build("LLIST\n", Profile::Release);
    let mut s = Session::new(&b, None, true);
    s.machine.attach_printer(false);
    rom::put_program(&mut s.machine, &listing);
    let r = s.finish(200_000_000);
    assert!(r.returned);
    let ours = paper(&r.machine);
    // The line takes two printer lines.
    assert_eq!(ours.len(), 16);
    assert_eq!(ours, theirs, "LLIST differs from Sinclair BASIC's");
}

/// LOAD/SAVE/VERIFY and the printer need the ROM: in a Kit game (the Kit
/// owns the machine) they are errors that say so; INPUT is not a
/// statement in this BASIC (a function of input.bas).
#[test]
fn errors_that_name_the_fix() {
    for (prog, want) in [
        ("SAVE \"x\" CODE 40000, 10\n", "SAVE goes through the ROM's tape routines, which a Kit game does not keep"),
        ("LOAD \"x\" SCREEN$\n", "LOAD goes through the ROM's tape routines"),
        ("LPRINT 1\n", "LPRINT goes through the ROM's printer routines"),
        ("COPY\n", "COPY goes through the ROM's printer routines"),
    ] {
        let es = errors(prog, false);
        assert!(es.iter().any(|e| e.contains(want)), "{prog}: {es:?}");
        assert!(errors(prog, true).is_empty(), "{prog}: {:?}", errors(prog, true));
    }
    let es = errors("DIM a$ AS String\nINPUT a$\n", true);
    assert!(es.iter().any(|e| e.contains("#include <input.bas>") && e.contains("input(n)")), "{es:?}");
    let es = errors("SAVE \"x\" CODE 40000\n", true);
    assert!(es.iter().any(|e| e.contains("needs the length too")), "{es:?}");
    let es = errors("SUB s(BYVAL a() AS UByte)\nEND SUB\n", true);
    assert!(es.iter().any(|e| e.contains("leave out BYVAL")), "{es:?}");
    let es = errors("DIM a(3) AS UByte\nREDIM a(5)\n", true);
    assert!(es.iter().any(|e| e.contains("DIM DYNAMIC a(...)")), "{es:?}");
    let es = errors("SUB s(a() AS UByte)\nEND SUB\nDIM b(3) AS Integer\ns(b)\n", true);
    assert!(es.iter().any(|e| e.contains("takes an array of UByte, and b is an array of Integer")), "{es:?}");
    let es = errors("SUB s(BYREF b AS UByte = 5)\nEND SUB\ns()\n", true);
    assert!(es.iter().any(|e| e.contains("passes its default by reference, which needs a variable")), "{es:?}");
}

/// A BASIC TYPE reads in BASIC terms in the debugger: `Pt` (not
/// `struct Pt`).
#[test]
fn record_type_names_in_the_debugger() {
    let prog = "TYPE Pt\n    x AS UByte\n    y AS Integer\nEND TYPE\nDIM p AS Pt\nDIM q AS Pt PTR\nDIM r(2) AS Pt\np.x = 3\nq = @p\nPOKE 40000, 1\n";
    let b = build(prog, Profile::Debug);
    let shown = at_line(&b, line_of(prog, "POKE 40000, 1"), &["p", "q", "r", "q.x", "r(1)"]);
    assert_eq!(shown[0], "Pt: {x = 3, y = 0}");
    // A PTR reads through to the record (BASIC has no pointer values).
    assert_eq!(shown[1], "Pt: {x = 3, y = 0}");
    assert!(shown[2].starts_with("Pt(0 TO 2): ") || shown[2].starts_with("Pt[3]: "), "{}", shown[2]);
    assert_eq!(shown[3], "UByte: 3");
    assert_eq!(shown[4], "Pt: {x = 0, y = 0}");
}
