//! C and BASIC projects through the project tools (they build with zxc,
//! like the studio): assemble (the project), build, run_build on the
//! machine, and errors at the C file's line; compile, routines and
//! call_routine with C functions and BASIC SUBs/FUNCTIONs.

use std::path::PathBuf;

use ferrite_ai::Workspace;
use ferrite_ai::tools::Registry;
use serde_json::{Value, json};

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn call(r: &Registry, ws: &mut Workspace, name: &str, input: Value) -> ferrite_ai::ToolOutput {
    let out = r.call(ws, name, &input);
    eprintln!("--- {name} {input}\n{}", out.text_content());
    out
}

fn ok(r: &Registry, ws: &mut Workspace, name: &str, input: Value) -> String {
    let out = call(r, ws, name, input);
    assert!(!out.is_error, "{name} failed: {}", out.text_content());
    out.text_content()
}

const MAIN_C: &str = "unsigned char hits;\nint add7(int x);\n\nint main(void)\n{\n    hits = 42;\n    for (;;) {\n    }\n    return add7(hits);\n}\n";
const FX_ASM: &str = "; add7: HL = HL + 7. Clobbers F, DE.\n_add7:  ld de,7\n        add hl,de\n        ret\n";

#[test]
fn c_project_builds_and_runs() {
    let r = Registry::new();
    let dir = tmp("cproject");
    let mut ws = Workspace::new(&dir).unwrap();
    std::fs::write(
        dir.join("ferrite-game.toml"),
        "name = \"cgame\"\nsource = \"main.c\"\nsources = [\"fx.asm\"]\nformats = [\"tap\"]\n",
    )
    .unwrap();
    std::fs::write(dir.join("main.c"), MAIN_C).unwrap();
    std::fs::write(dir.join("fx.asm"), FX_ASM).unwrap();

    // assemble builds the project (nothing written), C lines in the listing.
    let t = ok(&r, &mut ws, "assemble", json!({"symbols": "*", "listing": {"file": "main.c", "from_line": 4, "to_line": 7}}));
    assert!(t.contains("assembled main.c (+1 included files)"), "{t}");
    assert!(t.contains("(__zxc_start)") && t.contains("_main") && t.contains("_add7"), "{t}");
    assert!(t.contains("listing main.c:4-7:") && t.lines().any(|l| l.contains("    6| ")), "{t}");
    assert!(!dir.join("build").exists());
    let t = ok(&r, &mut ws, "project_info", json!({}));
    assert!(t.contains("sources: main.c, fx.asm"), "{t}");

    let t = ok(&r, &mut ws, "build", json!({}));
    assert!(t.contains("wrote build/cgame.tap"), "{t}");
    let out = call(&r, &mut ws, "run_build", json!({"frames_after": 10}));
    let t = out.text_content();
    assert!(!out.is_error && t.contains("reached after"), "{t}");
    // main ran: its variable is set.
    let t = ok(&r, &mut ws, "read_memory", json!({"address": "_hits", "length": 1}));
    assert_eq!(t.split_whitespace().nth(1), Some("2A"), "{t}");

    // An error in the C file, at its line, with the line.
    std::fs::write(dir.join("main.c"), MAIN_C.replace("hits = 42;", "hits = 42 +;")).unwrap();
    let out = call(&r, &mut ws, "build", json!({}));
    let t = out.text_content();
    assert!(out.is_error && t.contains("main.c:6:") && t.contains("hits = 42 +;"), "{t}");
    let out = call(&r, &mut ws, "run_build", json!({}));
    assert!(out.is_error && out.text_content().contains("main.c:6:"));
}

const KIT_CORE: &str = ";@ module core\n;@ config STACK_TOP $BE00\n;@ config STACK_SIZE 256\n";
const KIT_MATHS: &str = "\
;@ module maths uses core
;@ struct point 2
;@   field x:u8
;@   field y:u8

; mul_add: HL = BC + A * E.
;@ mul_add(A=a:u8, E=b:u8, BC=c:u16) -> HL=r:u16
;@   clobbers AF DE
mul_add:
        ld h,b
        ld l,c
        ld d,0
.loop:  or a
        ret z
        add hl,de
        dec a
        jr .loop

; is_even: Z set when A is even.
;@ is_even(A=n:u8) -> Z=even:bool
;@   clobbers AF
is_even:
        and 1
        ret
";
const KIT_MAIN: &str = "\
#include <stdint.h>
#include \"kit.h\"

uint16_t total;

int32_t mix(uint8_t a, int b, uint8_t c, int d, int32_t e)
{
    return a - b + c * 3 + d * 5 + e;
}

int main(void)
{
    total = kit_mul_add(3, 4, 100);
    for (;;) {
    }
}
";

/// A Kit project in C: compile (generated code with C lines, the
/// function's registers), routines (contracts with their kit.h
/// prototypes, the compiled functions), call_routine with args (a Kit
/// routine's contract, a flag result, a C function with stack arguments),
/// and build writing kit.h.
#[test]
fn c_kit_project_tools() {
    let r = Registry::new();
    let dir = tmp("ckit");
    let mut ws = Workspace::new(&dir).unwrap();
    std::fs::write(dir.join("ferrite-game.toml"), "name = \"ckit\"\nsource = \"main.c\"\nformats = [\"tap\"]\n\n[kit]\n").unwrap();
    std::fs::create_dir_all(dir.join("kit")).unwrap();
    std::fs::write(dir.join("kit/core.asm"), KIT_CORE).unwrap();
    std::fs::write(dir.join("kit/maths.asm"), KIT_MATHS).unwrap();
    std::fs::write(dir.join("main.c"), KIT_MAIN).unwrap();

    let t = ok(&r, &mut ws, "compile", json!({}));
    assert!(t.contains("no warnings") && t.contains("  mix main.c:6"), "{t}");
    let t = ok(&r, &mut ws, "compile", json!({"function": "mix"}));
    assert!(t.contains("contract: mix(A=a:u8, DE=b:u16, C=c:u8, stack=d:u16, stack=e:u32) -> DEHL=result:u32"), "{t}");
    assert!(t.contains("; main.c:8  return a - b + c * 3 + d * 5 + e;") && t.contains(" T for each instruction once"), "{t}");
    let t = ok(&r, &mut ws, "compile", json!({"file": "main.c", "from_line": 13, "to_line": 13}));
    assert!(t.contains("; main.c:13  total = kit_mul_add(3, 4, 100);") && t.contains("call mul_add"), "{t}");
    assert!(call(&r, &mut ws, "compile", json!({"function": "nope"})).is_error);

    let t = ok(&r, &mut ws, "routines", json!({"kit": true}));
    assert!(t.contains("  C (kit.h): uint16_t kit_mul_add(uint8_t a, uint8_t b, uint16_t c);"), "{t}");
    assert!(t.contains("  C (kit.h): bool kit_is_even(uint8_t n);"), "{t}");
    assert!(t.contains("main.c:6 mix (C)") && t.contains("2 compiled C functions"), "{t}");

    let t = ok(&r, &mut ws, "build", json!({}));
    assert!(t.contains("build/include/kit.h"), "{t}");
    let h = std::fs::read_to_string(dir.join("build/include/kit.h")).unwrap();
    assert!(h.contains("struct kit_point {") && h.contains("kit_mul_add"), "{h}");

    // Arguments by name through the contract; outputs by name and type.
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "mul_add", "args": [{"name": "c", "value": 1000}, {"name": "b", "value": 7}, {"name": "a", "value": 6}], "assemble": true}));
    assert!(t.contains("args: a=6 (A), b=7 (E), c=1000 (BC)") && t.contains("outputs: r = 1042 (0412) (HL)"), "{t}");
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "is_even", "args": [6], "assemble": true}));
    assert!(t.contains("outputs: even = true (Z)"), "{t}");
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "is_even", "args": [{"name": "n", "value": 7}], "assemble": true}));
    assert!(t.contains("outputs: even = false (Z)"), "{t}");
    // A C function, five arguments (two on the stack).
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "mix", "args": [9, 1000, 200, {"name": "e", "value": 100000}, {"name": "d", "value": -300}], "assemble": true}));
    assert!(t.contains("returned after") && t.contains("outputs: result = 98109 "), "{t}");
    let out = call(&r, &mut ws, "call_routine", json!({"routine": "mul_add", "args": [{"name": "z", "value": 1}]}));
    assert!(out.is_error && out.text_content().contains("mul_add has no parameter z (parameters: a, b, c)"));
}

const KIT_BAS_MAIN: &str = "\
#include \"kit.bas\"
DIM total AS UInteger

FUNCTION mix(a AS UByte, b AS Integer) AS Integer
    RETURN a - b
END FUNCTION

FUNCTION FASTCALL twice(x AS UInteger) AS UInteger
    ASM
        add hl,hl
    END ASM
END FUNCTION

FUNCTION STDCALL sum3(a AS UByte, b AS UInteger, c AS ULong) AS ULong
    RETURN a + b + c
END FUNCTION

SUB setTotal(v AS UInteger)
    total = v
END SUB

total = kit_mul_add(3, 4, 100)
";

/// A BASIC Kit project: compile lists the SUBs and FUNCTIONs and shows one
/// with its contract (in any case), routines gives the Kit's contracts as
/// kit.bas DECLAREs, call_routine calls BASIC functions of each calling
/// convention (default, FASTCALL, STDCALL), build writes kit.bas.
#[test]
fn basic_kit_project_tools() {
    let r = Registry::new();
    let dir = tmp("basickit");
    let mut ws = Workspace::new(&dir).unwrap();
    std::fs::write(dir.join("ferrite-game.toml"), "name = \"bkit\"\nsource = \"main.bas\"\nformats = [\"tap\"]\n\n[kit]\n").unwrap();
    std::fs::create_dir_all(dir.join("kit")).unwrap();
    std::fs::write(dir.join("kit/core.asm"), KIT_CORE).unwrap();
    std::fs::write(dir.join("kit/maths.asm"), KIT_MATHS).unwrap();
    std::fs::write(dir.join("main.bas"), KIT_BAS_MAIN).unwrap();

    let t = ok(&r, &mut ws, "compile", json!({}));
    assert!(t.contains("  mix main.bas:4") && t.contains("  sum3 main.bas:14"), "{t}");
    let t = ok(&r, &mut ws, "compile", json!({"function": "MIX"}));
    assert!(t.contains("contract: mix(A=a:u8, DE=b:u16) -> HL=result:u16"), "{t}");
    assert!(t.contains("; main.bas:5  RETURN a - b"), "{t}");
    let t = ok(&r, &mut ws, "compile", json!({"function": "sum3"}));
    assert!(t.contains("contract: sum3(stack=a:u8, stack=b:u16, stack=c:u32) -> DEHL=result:u32"), "{t}");

    let t = ok(&r, &mut ws, "routines", json!({"kit": true}));
    assert!(t.contains("  BASIC (kit.bas): DECLARE FUNCTION kit_mul_add(a AS UByte, b AS UByte, c AS UInteger) AS UInteger"), "{t}");
    assert!(!t.contains("  C (kit.h)"), "{t}");
    assert!(t.contains("main.bas:4 mix (BASIC)") && t.contains("main.bas:18 setTotal (BASIC)"), "{t}");
    assert!(t.contains("4 compiled BASIC functions") && !t.contains(" main (BASIC)"), "{t}");

    // Each calling convention.
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "mix", "args": [200, {"name": "b", "value": 50}], "assemble": true}));
    assert!(t.contains("returned after") && t.contains("outputs: result = 150 "), "{t}");
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "twice", "args": [21], "assemble": true}));
    assert!(t.contains("returned after") && t.contains("outputs: result = 42 "), "{t}");
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "sum3", "args": [5, 1000, 100000], "assemble": true}));
    assert!(t.contains("returned after") && t.contains("outputs: result = 101005 "), "{t}");
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "setTotal", "args": [1234], "assemble": true, "watch": ["_total"]}));
    assert!(t.contains("returned after"), "{t}");

    let t = ok(&r, &mut ws, "build", json!({}));
    assert!(t.contains("build/include/kit.bas"), "{t}");
    let k = std::fs::read_to_string(dir.join("build/include/kit.bas")).unwrap();
    assert!(k.contains("kit_mul_add"), "{k}");
}
