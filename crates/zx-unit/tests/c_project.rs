//! A C project builds through the same path as the studio's (zxc): its
//! tests run against the loaded program, routines are located in their
//! files, and the build (with its debug info) stays with the program.

use std::path::PathBuf;

use zx_unit::{DirProject, Options, Program, run_project};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("zx-unit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("tests")).unwrap();
    d
}

#[test]
fn c_project_builds_and_runs_its_tests() {
    let d = temp("cproject");
    std::fs::write(d.join("ferrite-game.toml"), "name = \"cut\"\nsource = \"main.c\"\nsources = [\"fx.asm\"]\n").unwrap();
    std::fs::write(d.join("main.c"), "int count;\nint add7(int x);\n\nint main(void)\n{\n    count = add7(count);\n    return count;\n}\n")
        .unwrap();
    std::fs::write(
        d.join("fx.asm"),
        "; add7: HL = HL + 7. Clobbers F, DE.\n_add7:  ld de,7\n        add hl,de\n        ret\n\n\
         ;@ mul_add(A=a:u8, E=b:u8, BC=c:u16) -> HL=r:u16\n;@   clobbers AF DE\nmul_add:\n        ld h,b\n        ld l,c\n        ld d,0\n\
         .loop:  or a\n        ret z\n        add hl,de\n        dec a\n        jr .loop\n",
    )
    .unwrap();
    std::fs::write(
        d.join("tests/fx.toml"),
        "[[test]]\nname = \"adds 7\"\nroutine = \"_add7\"\nregisters = { HL = 5 }\nexpect = { HL = 12 }\n\n\
         [[test]]\nname = \"contract args\"\nroutine = \"mul_add\"\nargs = { c = 1000, b = 7, a = 6 }\nexpect = { HL = 1042 }\n",
    )
    .unwrap();
    let p = DirProject::new(&d);
    let r = run_project(&p, &Options::default());
    let text = r.text(40);
    assert!(r.build_error.is_none(), "{text}");
    assert!(r.ok() && r.passed() == 2, "{text}");
    assert_eq!(r.results[0].source, Some(("fx.asm".into(), 2)), "{text}");

    let prog = Program::build(&p).unwrap_or_else(|e| panic!("{e}"));
    let b = prog.project.as_ref().expect("the build");
    assert!(b.compiled());
    assert_eq!(b.files, ["main.c", "fx.asm"]);
    assert!(b.build.debug.function("main").is_some());
    assert_eq!(prog.entry, b.build.symbol("__zxc_start"));
    assert_eq!(prog.symbols.get("_count"), b.build.symbol("_count"));

    // A C error fails the build at its line.
    std::fs::write(d.join("main.c"), "int main(void)\n{\n    return 1 +;\n}\n").unwrap();
    let r = run_project(&p, &Options::default());
    let e = r.build_error.as_ref().expect("a build error");
    assert_eq!((e.errors[0].file.as_str(), e.errors[0].line), ("main.c", 3), "{e}");
    let _ = std::fs::remove_dir_all(&d);
}

/// zx-unit calls a C function by name (arguments by the default calling
/// convention, by position or parameter name, past three on the stack),
/// checks its result, and
/// reports a failure at the function's source line (and, when it does not
/// return, at the line where it stopped).
#[test]
fn c_functions_are_called_by_name() {
    let d = temp("cfunc");
    std::fs::write(d.join("ferrite-game.toml"), "name = \"cfn\"\nsource = \"main.c\"\nsources = [\"maths.c\"]\n").unwrap();
    std::fs::write(d.join("main.c"), "int scale(int x, unsigned char k);\n\nint main(void)\n{\n    return scale(2, 3);\n}\n").unwrap();
    let maths = "#include <stdint.h>\n\
                 int scale(int x, unsigned char k)\n\
                 {\n\
                 \x20   return x * k;\n\
                 }\n\
                 \n\
                 int32_t wide(int32_t a)\n\
                 {\n\
                 \x20   return a + 100000;\n\
                 }\n\
                 \n\
                 int32_t mix(uint8_t a, int b, uint8_t c, int d, int32_t e, uint8_t f)\n\
                 {\n\
                 \x20   return a - b + c * 3 + d * 5 + e - f * 7;\n\
                 }\n\
                 \n\
                 int spin(int n)\n\
                 {\n\
                 \x20   while (n != 0)\n\
                 \x20       n = n + 0;\n\
                 \x20   return n;\n\
                 }\n";
    std::fs::write(d.join("maths.c"), maths).unwrap();
    let tests = "[[test]]\nname = \"scale by position\"\nfunction = \"scale\"\nargs = [7, 6]\nexpect = { result = 42 }\n\n\
                 [[test]]\nname = \"scale by name, negative\"\nfunction = \"scale\"\nargs = { k = 3, x = -5 }\nexpect = { result = -15 }\n\n\
                 [[test]]\nname = \"32-bit\"\nfunction = \"wide\"\nargs = [1]\nexpect = { result = 100001 }\n\n\
                 [[test]]\nname = \"six arguments\"\nfunction = \"mix\"\nargs = { f = 2, e = 100000, d = -300, c = 200, b = 1000, a = 9 }\nexpect = { result = 98095 }\n\n\
                 [[test]]\nname = \"wrong on purpose\"\nfunction = \"scale\"\nargs = [2, 2]\nexpect = { result = 5 }\n\n\
                 [[test]]\nname = \"never returns\"\nfunction = \"spin\"\nargs = [1]\nmax_tstates = 20000\n\n\
                 [[test]]\nname = \"no such function\"\nfunction = \"nope\"\n";
    std::fs::write(d.join("tests/maths.toml"), tests).unwrap();
    let p = DirProject::new(&d);
    let r = run_project(&p, &Options { debug_fixtures: true, ..Default::default() });
    let text = r.text(40);
    assert!(r.build_error.is_none(), "{text}");
    let by_name = |n: &str| r.results.iter().find(|x| x.name == n).unwrap_or_else(|| panic!("{n}: {text}"));
    for n in ["scale by position", "scale by name, negative", "32-bit", "six arguments"] {
        assert!(by_name(n).passed, "{n}: {text}");
        assert_eq!(by_name(n).source.as_ref().map(|s| s.0.as_str()), Some("maths.c"));
    }
    let wrong = by_name("wrong on purpose");
    let mut machine = zx::Machine::new_boxed(zx::Model::Spectrum128k);
    wrong.fixture.as_ref().unwrap().restore(&mut machine).unwrap();
    assert_eq!(Some(machine.cpu().pc), wrong.address);
    let slot = machine.cpu().sp;
    let ret = u16::from_le_bytes([machine.peek(slot), machine.peek(slot.wrapping_add(1))]);
    let start = machine.frame_tstate();
    for _ in 0..10_000 {
        machine.step_instruction();
        if machine.cpu().pc == ret { break; }
    }
    assert_eq!(machine.cpu().pc, ret);
    assert_eq!(machine.cpu().hl, 4);
    assert_eq!(u64::from(machine.frame_tstate() - start), wrong.tstates.unwrap());
    assert!(!wrong.passed);
    assert_eq!(wrong.source, Some(("maths.c".into(), 2)), "{text}");
    assert!(wrong.failures[0].contains("expected 5, got 4") && wrong.failures[0].contains("maths.c:2"), "{text}");
    let spin = by_name("never returns");
    assert!(!spin.passed);
    assert!(spin.failures[0].contains("maths.c:19)") || spin.failures[0].contains("maths.c:20)"), "{text}");
    assert!(by_name("no such function").failures[0].contains("no compiled function nope"), "{text}");
    let _ = std::fs::remove_dir_all(&d);
}

/// zx-unit calls BASIC SUBs and FUNCTIONs by name (in any case) in each
/// calling convention: the default one, STDCALL (arguments on the stack,
/// popped by the function) and FASTCALL (an ASM body); a SUB's effect is
/// checked in memory; a failure names the BASIC line.
#[test]
fn basic_subs_and_functions_are_called_by_name() {
    let d = temp("basicfn");
    std::fs::write(d.join("ferrite-game.toml"), "name = \"bfn\"\nsource = \"main.bas\"\nsources = [\"maths.bas\"]\n").unwrap();
    std::fs::write(d.join("main.bas"), "DIM score AS UInteger\nscore = fact(5)\n").unwrap();
    let maths = "\
DECLARE FUNCTION fact(n AS UInteger) AS UInteger
FUNCTION fact(n AS UInteger) AS UInteger
    IF n <= 1 THEN RETURN 1
    RETURN n * fact(n - 1)
END FUNCTION

FUNCTION STDCALL blend(a AS UByte, b AS Integer, c AS Long) AS Long
    RETURN a * 3 + b + c
END FUNCTION

FUNCTION FASTCALL quad(x AS UInteger) AS UInteger
    ASM
        add hl,hl
        add hl,hl
    END ASM
END FUNCTION

SUB addScore(points AS UByte)
    POKE UInteger 40000, PEEK(UInteger, 40000) + points
END SUB
";
    std::fs::write(d.join("maths.bas"), maths).unwrap();
    let tests = "[[test]]\nname = \"fact 7\"\nfunction = \"fact\"\nargs = [7]\nexpect = { result = 5040 }\n\n\
                 [[test]]\nname = \"any case\"\nfunction = \"FACT\"\nargs = { n = 4 }\nexpect = { result = 24 }\n\n\
                 [[test]]\nname = \"stdcall\"\nfunction = \"blend\"\nargs = { c = 100000, b = -7, a = 20 }\nexpect = { result = 100053 }\n\n\
                 [[test]]\nname = \"fastcall asm\"\nfunction = \"quad\"\nargs = [1000]\nexpect = { result = 4000 }\n\n\
                 [[test]]\nname = \"a sub\"\nfunction = \"addScore\"\nargs = [9]\nmemory = [{ address = 40000, value = 1000, size = 2 }]\n\
                 expect_memory = [{ address = 40000, value = 1009, size = 2 }]\n\n\
                 [[test]]\nname = \"wrong on purpose\"\nfunction = \"quad\"\nargs = [2]\nexpect = { result = 9 }\n";
    std::fs::write(d.join("tests/maths.toml"), tests).unwrap();
    let p = DirProject::new(&d);
    let r = run_project(&p, &Options::default());
    let text = r.text(40);
    assert!(r.build_error.is_none(), "{text}");
    let by_name = |n: &str| r.results.iter().find(|x| x.name == n).unwrap_or_else(|| panic!("{n}: {text}"));
    for n in ["fact 7", "any case", "stdcall", "fastcall asm", "a sub"] {
        assert!(by_name(n).passed, "{n}: {text}");
        assert_eq!(by_name(n).source.as_ref().map(|s| s.0.as_str()), Some("maths.bas"), "{n}: {text}");
    }
    let wrong = by_name("wrong on purpose");
    assert!(!wrong.passed);
    assert_eq!(wrong.source, Some(("maths.bas".into(), 11)), "{text}");
    assert!(wrong.failures[0].contains("expected 9, got 8") && wrong.failures[0].contains("maths.bas:11"), "{text}");
    let _ = std::fs::remove_dir_all(&d);
}
