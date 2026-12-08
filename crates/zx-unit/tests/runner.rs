//! The runner on a small project built from its manifest: passing and
//! failing tests of every kind, setup, model override, snapshots, an
//! image from a "compiler", determinism.

use std::path::PathBuf;

use zx::Model;
use zx_unit::{DirProject, Num, Options, Program, TestSpec, run_files, run_project, spec};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("zx-unit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("tests")).unwrap();
    d
}

const SOURCE: &str = "        org $8000
start:  jp start
; add2: A = B + C, also in result. Clobbers F. (31 T)
add2:   ld a,b
        add a,c
        ld (result),a
        ret
; plot: the ROM's 'A' at cell 0,0, attribute $47 there.
plot:   ld hl,$3D00+('A'-32)*8
        ld de,$4000
        ld b,8
.row:   ld a,(hl)
        ld (de),a
        inc hl
        inc d
        djnz .row
        ld a,$47
        ld ($5800),a
        ret
spin:   jr spin
stop:   di
        halt
init:   ld a,$AA
        ld (flag),a
        ret
getflag: ld a,(flag)
        ld hl,result
        ret
wait:   halt
        ret
result: db 0
flag:   db 0
";

const TESTS: &str = r#"
[setup]
call = "init"

[[test]]
name = "add2 adds"
routine = "add2"
registers = { B = 2, C = 3 }
expect = { A = 5, flags = "NZ NC" }
expect_memory = [{ address = "result", value = 5 }]
max_cost = 31

[[test]]
name = "add2 wrong on purpose"
routine = "add2"
registers = { B = 2, C = 3 }
expect = { A = 6, flags = "Z" }
expect_memory = { address = "result", hex = "07" }
max_cost = 30

[[test]]
name = "spin never returns"
routine = "spin"
max_tstates = 1000
stop = "limit"

[[test]]
name = "stop halts"
routine = "stop"
returns = false

[[test]]
name = "plot draws an A"
routine = "plot"
expect_text = ["A", { row = 0, equals = "A" }, { not_contains = "B" }]
expect_screen = [{ x = 0, y = 0, w = 1, h = 1, attrs = 0x47, pixels = "00 3C 42 42 7E 42 42 00" }, { x = 0, y = 0, w = 8, h = 8, unit = "pixels", png = "tests/shots/a.png" }]

[[test]]
name = "setup ran"
routine = "getflag"
expect = { A = 0xAA, HL = "result" }

[[test]]
name = "halt with interrupts"
routine = "wait"
interrupts = true

[[test]]
name = "unknown label"
routine = "nowhere"
"#;

fn project(name: &str) -> DirProject {
    let d = temp(name);
    std::fs::write(d.join("ferrite-game.toml"), "name = \"ut\"\nsource = \"main.asm\"\nentry = \"start\"\nformats = [\"tap\", \"tzx\"]\nturbo = \"3x\"\n").unwrap();
    std::fs::write(d.join("main.asm"), SOURCE).unwrap();
    std::fs::write(d.join("tests/basics.toml"), TESTS).unwrap();
    std::fs::write(d.join("tests/on128.toml"), "model = \"128k\"\n[[test]]\nroutine = \"add2\"\nregisters = { B = 1, C = 1 }\nexpect = { A = 2 }\n").unwrap();
    DirProject::new(d)
}

#[test]
fn runs_a_project() {
    let p = project("run");
    let opts = Options { update_snapshots: true, ..Default::default() };
    let r = run_project(&p, &opts);
    let text = r.text(40);
    eprintln!("{text}");
    assert!(r.build_error.is_none(), "{text}");
    assert_eq!(r.files, ["tests/basics.toml", "tests/on128.toml"]);
    let by = |n: &str| r.results.iter().find(|t| t.name == n).unwrap_or_else(|| panic!("{n}: {text}"));
    let t = by("add2 adds");
    assert!(t.passed, "{text}");
    assert_eq!(t.tstates, Some(31), "uncontended at the top of a frame");
    assert_eq!(t.source, Some(("main.asm".into(), 4)), "where the routine is");
    assert_eq!(t.line, 5);
    let t = by("add2 wrong on purpose");
    assert!(!t.passed);
    let f = t.failures.join("\n");
    assert!(f.contains("cost: 31 T > max_cost 30"), "{f}");
    assert!(f.contains("A: expected 06 (6), got 05 (5)"), "{f}");
    assert!(f.contains("flags: expected Z, got NZ"), "{f}");
    assert!(f.contains("result (80") && f.contains("): expected 07, got 05"), "{f}");
    assert!(by("spin never returns").passed, "{text}");
    assert!(by("stop halts").passed, "{text}");
    let t = by("plot draws an A");
    assert!(t.passed, "{text}");
    assert!(t.notes.iter().any(|n| n.contains("new snapshot: wrote tests/shots/a.png")), "{:?}", t.notes);
    assert!(by("setup ran").passed, "{text}");
    assert!(by("halt with interrupts").passed, "{text}");
    let t = by("unknown label");
    assert_eq!(t.failures, ["routine: unknown label 'nowhere'"]);
    let t = r.results.iter().find(|t| t.file == "tests/on128.toml").unwrap();
    assert!(t.passed, "{text}");
    assert_eq!((r.passed(), r.failed()), (7, 2), "{text}");
    assert!(!r.ok());
    assert!(text.contains("FAIL  tests/basics.toml:13  add2 wrong on purpose"), "{text}");
    assert!(text.contains("ok    tests/basics.toml  add2 adds  31 T (max 31)"), "{text}");

    // The snapshot now exists: the same run passes it without writing,
    // and the same results come out (deterministic).
    let r2 = run_project(&p, &Options { filter: Some("plot".into()), ..Default::default() });
    assert_eq!(r2.results.len(), 1);
    assert!(r2.results[0].passed && r2.results[0].notes.is_empty(), "{}", r2.text(40));
    assert_eq!(r2.results[0].tstates, by("plot draws an A").tstates);
    // A different picture fails against it.
    std::fs::write(p.dir.join("main.asm"), SOURCE.replace("('A'-32)", "('B'-32)")).unwrap();
    let r3 = run_project(&p, &Options { filter: Some("plot".into()), ..Default::default() });
    let f = r3.results[0].failures.join("\n");
    assert!(f.contains("pixels differ from tests/shots/a.png"), "{f}");
    assert!(f.contains("\"A\" not found on the screen") && f.contains(" 0|B"), "{f}");
    assert!(f.contains("screen pixels (cells x 0, y 0): expected 00 3C 42 42 7E 42 42 00, got 00 7C 42 7C 42 42 7C 00"), "{f}");
    // Filter by file.
    let r4 = run_project(&p, &Options { file: Some("on128.toml".into()), ..Default::default() });
    assert_eq!(r4.results.len(), 1);
    assert_eq!(r4.model, Some(Model::Spectrum48k));
    let _ = std::fs::remove_dir_all(&p.dir);
}

#[test]
fn build_errors_and_bad_files() {
    let p = project("bad");
    std::fs::write(p.dir.join("tests/broken.toml"), "[[test]]\nroutine = \"add2\"\nexpect = { A = }\n").unwrap();
    let r = run_project(&p, &Options { file: Some("tests/broken.toml".into()), ..Default::default() });
    assert_eq!(r.results.len(), 1);
    assert!(r.results[0].failures[0].starts_with("tests/broken.toml:3:"), "{:?}", r.results[0].failures);
    std::fs::write(p.dir.join("main.asm"), "        org $8000\nstart:  bogus\n").unwrap();
    let r = run_project(&p, &Options::default());
    let e = r.build_error.as_ref().expect("a build error");
    assert_eq!((e.errors[0].file.as_str(), e.errors[0].line), ("main.asm", 2));
    assert!(r.text(40).contains("build failed"));
    let _ = std::fs::remove_dir_all(&p.dir);
}

/// Code from elsewhere (a compiler): an image poked into a booted machine,
/// tests built in code.
#[test]
fn image_and_tests_in_code() {
    let asm = z80_asm::assemble("        org $9000\ndouble: add a,a\n        ret\n").unwrap();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let prog = Program::from_image("image", model, asm.chunks.clone(), asm.symbols.clone());
        let mut t = TestSpec::new("double 21", Num::Sym("double".into()));
        t.registers = vec![(zx_unit::Reg::A, Num::Int(21))];
        t.expect.registers.push(spec::RegExpect { reg: zx_unit::Reg::A, value: Num::Int(42), mask: None });
        t.expect.max_cost = Some(15);
        let file = zx_unit::TestFile { path: "code".into(), tests: vec![t], ..Default::default() };
        let r = run_files(&prog, &[file], None, &Options::default());
        assert!(r.ok(), "{model:?}: {}", r.text(10));
        assert_eq!(r.results[0].tstates, Some(14));
    }
}
