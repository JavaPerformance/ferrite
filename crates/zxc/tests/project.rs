//! Project builds (`zxc::project`): C main with C and asm sources, asm
//! main calling compiled C, plain asm projects (byte-identical to the old
//! zx-pack path), errors at their files and lines.

use std::collections::HashMap;
use std::io;

use zx_pack::include::{MANIFEST, read_manifest};
use zxc::project::{ProjectBuild, build_project};
use zxc::run::Session;

fn files(list: &[(&str, &str)]) -> impl Fn(&str) -> io::Result<Vec<u8>> {
    let map: HashMap<String, Vec<u8>> = list.iter().map(|(k, v)| (k.to_string(), v.as_bytes().to_vec())).collect();
    move |p: &str| map.get(p).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found"))
}

fn build(list: &[(&str, &str)]) -> Result<ProjectBuild, zx_pack::ProjectFailure> {
    let read = files(list);
    let m = read_manifest(&read)?;
    build_project(&m, &read)
}

// (`twice` is inlined into main: `used` keeps its own copy, M12a)
const UTIL_C: &str = "#include \"util.h\"\n__attribute__((used)) int twice(int x)\n{\n    return x + x;\n}\n";
const UTIL_H: &str = "int twice(int x);\n";
const FX_ASM: &str = ";@ add7(HL=x:u16) -> HL=r:u16\n;@   clobbers F DE\nadd7:\n        ld de,7\n        add hl,de\n        ret\n";

#[test]
fn c_main_with_c_and_asm_sources() {
    for opt in ["debug", "balanced"] {
        let manifest = format!(
            "name = \"cgame\"\nsource = \"main.c\"\nsources = [\"util.c\", \"fx.asm\"]\nformats = [\"tap\"]\n\n[compile]\nopt = \"{opt}\"\n"
        );
        let main_c = "#include \"util.h\"\nint add7(int x) __contract(\"add7(HL=x:u16) -> HL=r:u16\");\n\nint main(void)\n{\n    int a = twice(10);\n    return add7(a);\n}\n";
        let b = build(&[(MANIFEST, &manifest), ("main.c", main_c), ("util.c", UTIL_C), ("util.h", UTIL_H), ("fx.asm", FX_ASM)])
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(b.output.file("cgame.tap").is_some_and(|t| t.len() > 100));
        assert_eq!(b.files, ["main.c", "util.c", "fx.asm", "util.h"]);
        assert!(b.compiled());
        let r = Session::new(&b.build, None, false).finish(1_000_000);
        assert!(r.returned);
        assert_eq!(r.bc, 27, "{opt}");
        // Debug info covers the C files and the asm file.
        let d = &b.build.debug;
        assert!(!d.breakpoints("util.c", 4).is_empty(), "{opt}");
        assert!(!d.breakpoints("fx.asm", 4).is_empty(), "{opt}");
        assert!(d.function("add7").is_some_and(|f| f.contract.is_some()));
        // Origins: the asm line and a C line of the program text.
        let lines: Vec<(String, usize)> = (1..=b.build.origins.len()).filter_map(|l| b.origin(l)).collect();
        assert!(lines.contains(&("fx.asm".into(), 5)));
        assert!(lines.iter().any(|(f, l)| f == "util.c" && *l == 4));
        // The tape's entry is the start-up code.
        assert_eq!(b.output.entry, b.build.symbol("__zxc_start"));
        // The generated code of a function and of a line, with its source.
        let l = b.build.listing(zxc::ListingOf::Function("twice".into())).unwrap();
        let text = l.to_string();
        assert!(text.contains("; util.c:4  return x + x;"), "{text}");
        assert_eq!(l.start, b.build.symbol("_twice"), "{text}");
        assert!(l.bytes > 0 && l.t_min > 0 && l.t_max >= l.t_min, "{text}");
        let line = b.build.listing(zxc::ListingOf::Lines { file: "util.c".into(), from: 4, to: 4 }).unwrap();
        assert!(line.bytes <= l.bytes && line.to_string().contains("util.c:4"));
        assert!(b.build.listing(zxc::ListingOf::Function("nope".into())).is_none());
    }
}

#[test]
fn asm_main_calls_compiled_c() {
    let manifest = "name = \"mixed\"\nsource = \"main.asm\"\nsources = [\"logic.c\"]\nformats = [\"tap\"]\n\n[compile]\norg = 0x9000\n";
    let main_asm = "        org 0x8000\nstart:\n        call __zxc_init\n        ld hl,5\n        call _bump\n        ld hl,(_total)\n        ld b,h\n        ld c,l\n        ret\n        end start\n";
    let logic_c = "int total;\nint hits = 3;\nvoid bump(int x)\n{\n    total = total + x * hits;\n}\n";
    let b = build(&[(MANIFEST, manifest), ("main.asm", main_asm), ("logic.c", logic_c)]).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(b.build.entry, 0x8000);
    assert_eq!(b.output.entry, Some(0x8000));
    assert!(b.build.symbol("_bump").unwrap() >= 0x9000);
    let r = Session::new(&b.build, None, false).finish(1_000_000);
    assert!(r.returned);
    assert_eq!(r.bc, 15);
}

#[test]
fn plain_asm_project_is_unchanged() {
    let list = [
        (MANIFEST, "name = \"inc\"\nsource = \"main.asm\"\nformats = [\"tap\", \"tzx\"]\n"),
        ("main.asm", "  org $8000\nstart:\n  include \"lib/a.asm\"\n  ret\nbuf: ds 4\n  end start\n  this line is ignored\n"),
        ("lib/a.asm", "  nop\n  include \"../lib/b.asm\"\n"),
        ("lib/b.asm", "  ld a,1\n"),
    ];
    let read = files(&list);
    let m = read_manifest(&read).unwrap();
    let old = zx_pack::build_project(&m, &read).unwrap();
    let new = build_project(&m, &read).unwrap();
    assert_eq!(old.output.files, new.output.files, "tapes are byte-identical");
    assert_eq!(old.output.entry, new.output.entry);
    assert_eq!(old.output.symbols, new.output.symbols);
    assert!(!new.compiled());
    assert_eq!(new.files, ["main.asm", "lib/a.asm", "lib/b.asm"]);
    // Debug info for the asm files.
    assert_eq!(new.build.debug.breakpoints("lib/b.asm", 1).len(), 1);
}

#[test]
fn errors_point_at_files_and_lines() {
    let manifest = "name = \"bad\"\nsource = \"main.c\"\nsources = [\"fx.asm\"]\n";
    let e = build(&[(MANIFEST, manifest), ("main.c", "int main(void)\n{\n    return 1 +;\n}\n"), ("fx.asm", FX_ASM)]).unwrap_err();
    assert_eq!((e.errors[0].file.as_str(), e.errors[0].line), ("main.c", 3), "{e}");
    let e = build(&[(MANIFEST, manifest), ("main.c", "int main(void) { return 0; }\n"), ("fx.asm", "  ld a,1\n  bogus\n")]).unwrap_err();
    assert_eq!((e.errors[0].file.as_str(), e.errors[0].line), ("fx.asm", 2), "{e}");
    let main = "#include <stdlib.h>\nint main(void) { return malloc(4) != 0; }\n";
    let e = build(&[(MANIFEST, "name = \"x\"\nsource = \"main.c\"\n[compile]\nheap = 2\n"), ("main.c", main)]).unwrap_err();
    assert!(e.to_string().contains("malloc needs a heap"), "{e}");
}

/// List the in-memory files of a directory (for the Kit's modules).
fn lister(list: &[(&str, &str)]) -> impl Fn(&str) -> io::Result<Vec<String>> {
    let names: Vec<String> = list.iter().map(|(k, _)| k.to_string()).collect();
    move |d: &str| {
        Ok(names.iter().filter_map(|n| n.rsplit_once('/').filter(|(p, _)| *p == d).map(|(_, f)| f.to_string())).collect())
    }
}

/// A Kit-style task table in asm (a `;@ callback` shape and a record with
/// a `fn<...>` field) calling C functions: kit.h's typedef, a C
/// function's address stored in the field, the asm calling it with A =
/// the task's period.
#[test]
fn kit_callbacks_into_c() {
    let manifest = "name = \"tasks\"\nsource = \"main.c\"\nformats = [\"tap\"]\n\n[kit]\npath = \"kit\"\nmodules = [\"tasks\"]\ntasks = 3\n";
    let core = ";@ module core\n;@ config STACK_TOP $BE00\n;@ config STACK_SIZE 256\n";
    let tasks = "\
; A task's routine: A = the frames since it last ran.
;@ module tasks uses core
;@ config TASKS 2
;@ callback task_fn(A=elapsed:u8)
;@   clobbers all
;@ struct task 4
;@   field routine:fn<task_fn>
;@   field period:u8
;@   field runs:u8
;@ reserve TASK_TAB 4*TASKS fast
;@ var task_tab:task[TASKS]
task_tab equ TASK_TAB

; run_tasks: run every task with a routine once.
;@ run_tasks()
;@   clobbers all
run_tasks:
        ld ix,task_tab
        ld b,TASKS
.next:  push bc
        ld l,(ix+0)
        ld h,(ix+1)
        ld a,h
        or l
        jr z,.skip
        inc (ix+3)
        ld a,(ix+2)
        push ix
        call .go
        pop ix
.skip:  pop bc
        ld de,4
        add ix,de
        djnz .next
        ret
.go:    jp (hl)
";
    let main_c = "\
#include <stdint.h>
#include \"kit.h\"

uint8_t seen[8];
uint8_t calls;

void fast(uint8_t elapsed) { seen[calls++] = elapsed; }
static void slow(uint8_t elapsed) { seen[calls++] = elapsed + 100; }

int main(void)
{
    kit_task_fn f = fast;
    kit_task_tab[0].routine = f;
    kit_task_tab[0].period = 1;
    kit_task_tab[2].routine = slow;
    kit_task_tab[2].period = 5;
    kit_run_tasks();
    kit_run_tasks();
    return kit_task_tab[2].runs;
}
";
    let list = [(MANIFEST, manifest), ("main.c", main_c), ("kit/core.asm", core), ("kit/tasks.asm", tasks)];
    let read = files(&list);
    let m = read_manifest(&read).unwrap();
    let b = zxc::project::build_project_with(&m, &read, &lister(&list)).unwrap_or_else(|e| panic!("{e}"));
    let kit_h = &b.generated.iter().find(|(p, _)| p == "build/include/kit.h").unwrap().1;
    assert!(kit_h.contains("typedef void (*kit_task_fn)(uint8_t elapsed);"), "{kit_h}");
    assert!(kit_h.contains("    kit_task_fn routine; /* +0 */"), "{kit_h}");
    // (At its EQU's address, known to the compiler.)
    assert!(kit_h.contains("extern kit_task kit_task_tab[KIT_TASKS] __at(0x"), "{kit_h}");
    let stop = b.build.symbol("__zxc_exit.stop").unwrap();
    let mut s = Session::new(&b.build, None, false);
    while s.pc() != stop && s.tstates < 1_000_000 {
        s.step();
    }
    assert_eq!(s.pc(), stop, "main did not finish");
    let seen = b.build.symbol("_seen").unwrap();
    let got: Vec<u8> = (0..5).map(|i| s.machine.peek(seen + i)).collect();
    assert_eq!(got, [1, 105, 1, 105, 0]);
    assert_eq!(s.machine.peek(b.build.symbol("_calls").unwrap()), 4);
}

/// A contract's extra outputs stored through pointers known only at run
/// time (a pointer variable, a parameter, an array element; BASIC BYREF
/// parameters and array elements): once an internal error ("value has
/// no location", ERGONOMICS.md F1).
#[test]
fn contract_outputs_through_runtime_pointers() {
    const R2_ASM: &str = "r2:     ld hl,$1234\n        ld a,7\n        ret\n";
    let main_c = "#include <stdint.h>\nuint8_t r2(uint16_t *seed) __contract(\"r2() -> A=value:u8, HL=seed:u16 clobbers F\");\n\
        uint16_t s, t[3];\nuint8_t v;\nstatic void get(uint16_t *out) { v = r2(out); }\n\
        int main(void) {\n    uint16_t *ps = &t[1];\n    uint8_t i = 2;\n    uint16_t sum;\n    v = r2(ps);\n    sum = t[1] + v;\n\
        get(&s);\n    sum += s + v;\n    v = r2(&t[i]);\n    sum += t[2];\n    return sum;\n}\n";
    let main_bas = "DECLARE FUNCTION r2(BYREF seed AS UInteger) AS UByte CONTRACT \"r2() -> A=value:u8, HL=seed:u16 clobbers F\"\n\
        DIM v AS UByte\nDIM w AS UInteger\nDIM seeds(3) AS UInteger\nDIM i AS UByte\n\
        SUB roll(BYREF s AS UInteger)\n    v = r2(s)\nEND SUB\nroll(w)\nFOR i = 0 TO 3\n    v = r2(seeds(i))\nNEXT i\n\
        POKE UInteger 40000, w + seeds(3) + v\n";
    for opt in ["debug", "balanced"] {
        let manifest = format!("name = \"r\"\nsource = \"main.c\"\nsources = [\"r.asm\"]\n[compile]\nopt = \"{opt}\"\n");
        let b = build(&[(MANIFEST, &manifest), ("main.c", main_c), ("r.asm", R2_ASM)]).unwrap_or_else(|e| panic!("{opt}: {e}"));
        let r = Session::new(&b.build, None, false).finish(1_000_000);
        assert!(r.returned, "{opt}");
        assert_eq!(r.bc, (0x1234 + 7) * 2 + 0x1234, "{opt}");
        let manifest = format!("name = \"r\"\nsource = \"main.bas\"\nsources = [\"r.asm\"]\n[compile]\nopt = \"{opt}\"\n");
        let b = build(&[(MANIFEST, &manifest), ("main.bas", main_bas), ("r.asm", R2_ASM)]).unwrap_or_else(|e| panic!("{opt}: {e}"));
        let r = Session::new(&b.build, None, false).finish(1_000_000);
        assert!(r.returned, "{opt}");
        let w = r.machine.peek(40000) as u16 | (r.machine.peek(40001) as u16) << 8;
        assert_eq!(w, 0x1234 * 2 + 7, "{opt}");
    }
}

/// A value live across a contract call whose inputs and changes take
/// every main register (A, DE, BC in, AF HL clobbered): placing the
/// arguments must not move it into a register the routine changes (once
/// "value %7 has no location", Kit 2's `spr_move`).
#[test]
fn value_kept_across_a_contract_taking_every_register() {
    const MV_ASM: &str = "mv:     ld hl,0\n        ret\n";
    let main_bas = "DECLARE SUB mv(slot AS UByte, x AS Integer, y AS Integer) _\n    CONTRACT \"mv(A=slot:u8, DE=x:i16, BC=y:i16) clobbers AF HL cost 145\"\n\
        DIM keepIn AS UInteger = $5A5A\nDIM a AS Integer = 25664\nSUB t\n    DIM keep AS UInteger\n    keep = keepIn + 72\n\
        mv(27, a, 27921)\n    POKE UInteger 40000, keep\nEND SUB\nt()\n";
    for opt in ["debug", "balanced", "speed"] {
        let manifest = format!("name = \"r\"\nsource = \"main.bas\"\nsources = [\"r.asm\"]\n[compile]\nopt = \"{opt}\"\n");
        let b = build(&[(MANIFEST, &manifest), ("main.bas", main_bas), ("r.asm", MV_ASM)]).unwrap_or_else(|e| panic!("{opt}: {e}"));
        let r = Session::new(&b.build, None, false).finish(1_000_000);
        assert!(r.returned, "{opt}");
        let w = r.machine.peek(40000) as u16 | (r.machine.peek(40001) as u16) << 8;
        assert_eq!(w, 0x5A5A + 72, "{opt}");
    }
}

/// Float under a Kit map: the Kit's core puts MIRROR_BUF over the system
/// variables the ROM calculator needs, so Float through the ROM is an
/// error naming that EQU; `float = "own"` builds, and its results are
/// the ROM's.
/// BASIC graphics under the kit profile: without the Kit's pixel module
/// zxc links its own copy of games/kit/pixel.asm; with it, the Kit's
/// routines are used. Both draw the same pixels.
#[test]
fn graphics_under_the_kit() {
    let kit = concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/kit/");
    let core = std::fs::read_to_string(format!("{kit}core.asm")).unwrap();
    let pixel = std::fs::read_to_string(format!("{kit}pixel.asm")).unwrap();
    let main = "#include <point.bas>\nPLOT 10, 100\nDRAW 40, 20\nCIRCLE 128, 96, 30\nPOKE 40000, POINT(10, 100) + 2 * POINT(50, 120) + 4 * POINT(158, 96) + 8 * POINT(11, 100)\n";
    for modules in ["\"core\"", "\"core\", \"pixel\""] {
        let manifest = format!("name = \"g\"\nsource = \"main.bas\"\nformats = [\"tap\"]\n[kit]\npath = \"kit\"\nmodules = [{modules}]\n");
        let list = [(MANIFEST, manifest.as_str()), ("main.bas", main), ("kit/core.asm", core.as_str()), ("kit/pixel.asm", pixel.as_str())];
        let read = files(&list);
        let m = read_manifest(&read).unwrap();
        let b = zxc::project::build_project_with(&m, &read, &lister(&list)).unwrap_or_else(|e| panic!("{modules}: {e}"));
        // One copy of the pixel routines either way.
        assert_eq!(b.build.asm.matches("\ngx_plot:").count(), 1, "{modules}");
        let r = Session::new(&b.build, None, false).finish(20_000_000);
        assert_eq!(r.machine.peek(40000), 7, "{modules}");
    }
}

#[test]
fn float_under_the_kit_needs_own_float() {
    let core = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/kit/core.asm")).unwrap();
    let main = "\
DIM a AS Float = 1.5
DIM b AS Float
DIM c AS Float
b = a * 2.25 - 0.125
c = b / 3
IF c > 1 THEN POKE 40002, 1
POKE 40000, INT(b * 1000) bAND 255
POKE 40001, INT(b * 1000) SHR 8
";
    let manifest = |own: &str| format!("name = \"fl\"\nsource = \"main.bas\"\nformats = [\"tap\"]\n[compile]\n{own}\n[kit]\npath = \"kit\"\nmodules = [\"core\"]\n");
    let rom = manifest("");
    let list = [(MANIFEST, rom.as_str()), ("main.bas", main), ("kit/core.asm", core.as_str())];
    let read = files(&list);
    let m = read_manifest(&read).unwrap();
    let e = zxc::project::build_project_with(&m, &read, &lister(&list)).unwrap_err().to_string();
    assert!(e.contains("MIRROR_BUF equ $5B00") && e.contains("float = \"own\""), "{e}");
    let own = manifest("float = \"own\"");
    let list = [(MANIFEST, own.as_str()), ("main.bas", main), ("kit/core.asm", core.as_str())];
    let read = files(&list);
    let m = read_manifest(&read).unwrap();
    let b = zxc::project::build_project_with(&m, &read, &lister(&list)).unwrap_or_else(|e| panic!("{e}"));
    let r = Session::new(&b.build, None, false).finish(2_000_000);
    let w = r.machine.peek(40000) as u16 | (r.machine.peek(40001) as u16) << 8;
    assert_eq!(w, 3250);
    assert_eq!(r.machine.peek(40002), 1);
    // PRINT of a Float still needs the ROM: named.
    let main2 = format!("{main}PRINT b\n");
    let list = [(MANIFEST, own.as_str()), ("main.bas", main2.as_str()), ("kit/core.asm", core.as_str())];
    let read = files(&list);
    let m = read_manifest(&read).unwrap();
    let e = zxc::project::build_project_with(&m, &read, &lister(&list)).unwrap_err().to_string();
    assert!(e.contains("need the ROM calculator even with float = \"own\" (pr_f"), "{e}");
}
