//! BASIC diagnostics that name the fix (docs/compilers/ERGONOMICS.md §3,
//! the BASIC rows): one test per row, on Kit projects built from the real
//! Kit modules in games/kit (the generated kit.bas carries the
//! `#pragma zxc_*` hints the messages use).

use std::collections::HashMap;
use std::io;

use zx_pack::ProjectFailure;
use zx_pack::include::{MANIFEST, read_manifest};
use zxc::project::{ProjectBuild, build_project_with};
use zxc::run::Session;
use zxc::{Options, SourceFile};

fn kit_dir() -> String {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/kit/").to_string()
}

/// Build a Kit project: `main.bas` (and `extra` files; `.asm` ones are
/// sources) over the named Kit modules, read from games/kit.
fn kit_build(modules: &[&str], main: &str, extra: &[(&str, &str)]) -> Result<ProjectBuild, ProjectFailure> {
    let quoted: Vec<String> = modules.iter().map(|m| format!("\"{m}\"")).collect();
    // The tables sound's configuration names (the game's data).
    let mut extra = extra.to_vec();
    if modules.contains(&"sound") {
        extra.push(("snd.asm", "MUS_INSTR equ $F000\nMUS_NOTES equ $F100\nBEEP_NOTES equ $F200\n"));
    }
    let glyphs = if modules.contains(&"screen") { "glyphs = 0xF800\n" } else { "" };
    let manifest = format!(
        "name = \"d\"\nsource = \"main.bas\"\nsources = [{}]\nformats = [\"tap\"]\n[kit]\npath = \"kit\"\nmodules = [{}]\n{glyphs}",
        extra.iter().filter(|(p, _)| p.ends_with(".asm")).map(|(p, _)| format!("\"{p}\"")).collect::<Vec<_>>().join(", "),
        quoted.join(", ")
    );
    let mut map: HashMap<String, Vec<u8>> = HashMap::new();
    map.insert(MANIFEST.into(), manifest.into_bytes());
    map.insert("main.bas".into(), main.as_bytes().to_vec());
    for (p, t) in &extra {
        map.insert(p.to_string(), t.as_bytes().to_vec());
    }
    let mut kit_files = Vec::new();
    for e in std::fs::read_dir(kit_dir()).unwrap() {
        let e = e.unwrap();
        let n = e.file_name().to_string_lossy().to_string();
        if n.ends_with(".asm") {
            map.insert(format!("kit/{n}"), std::fs::read(e.path()).unwrap());
            kit_files.push(n);
        }
    }
    let read = move |p: &str| map.get(p).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found"));
    let list = move |d: &str| -> io::Result<Vec<String>> { Ok(if d == "kit" { kit_files.clone() } else { Vec::new() }) };
    let m = read_manifest(&read)?;
    build_project_with(&m, &read, &list)
}

/// The errors of a Kit project that must not build (`file:line:col: message`).
fn errors(modules: &[&str], main: &str, extra: &[(&str, &str)]) -> Vec<String> {
    match kit_build(modules, main, extra) {
        Ok(_) => panic!("built:\n{main}"),
        Err(e) => e.errors.iter().map(|e| format!("{}:{}:{}: {}", e.file, e.line, e.column, e.message)).collect(),
    }
}

/// A Kit project that builds.
fn built(modules: &[&str], main: &str, extra: &[(&str, &str)]) -> ProjectBuild {
    kit_build(modules, main, extra).unwrap_or_else(|e| panic!("{e}\n{main}"))
}

/// Run a built program to its end (`__zxc_exit`).
fn run(b: &ProjectBuild) -> Session {
    let stop = b.build.symbol("__zxc_exit.stop").unwrap();
    let mut s = Session::new(&b.build, None, false);
    while s.pc() != stop && s.tstates < 20_000_000 {
        s.step();
    }
    assert_eq!(s.pc(), stop, "the program did not finish");
    s
}

fn word(s: &Session, a: u16) -> u16 {
    s.machine.peek(a) as u16 | (s.machine.peek(a + 1) as u16) << 8
}

/// Assert that `errs` has exactly one error and it contains `want`.
#[track_caller]
fn one(errs: &[String], want: &str) {
    assert!(errs.len() == 1 && errs[0].contains(want), "want only {want:?}, got:\n{}", errs.join("\n"));
}

const UTIL: &[&str] = &["core", "util"];
const SPRITES: &[&str] = &["core", "screen", "bg", "sprites", "util"];
const SOUND: &[&str] = &["core", "sound"];
const SCHED: &[&str] = &["core", "frame", "sched"];

/// ERGONOMICS §3 #2: a Kit output into a BYREF parameter or an array
/// element compiles (once "value %0 has no location"), and is stored.
#[test]
fn row_02_output_into_byref_and_element() {
    let main = "#include \"kit.bas\"\nDIM v AS UByte\nDIM w AS UInteger\nDIM seeds(3) AS UInteger\nDIM i AS UByte\n\
                SUB roll(BYREF s AS UInteger)\n    v = kit_rand(s)\nEND SUB\n\
                kit_srand($1234)\nroll(w)\nFOR i = 0 TO 3\n    v = kit_rand(seeds(i))\nNEXT i\n\
                POKE UInteger 40000, w\nPOKE UInteger 40002, seeds(3)\nPOKE UInteger 40004, seeds(0)\n";
    let s = run(&built(UTIL, main, &[]));
    let (w, s3, s0) = (word(&s, 40000), word(&s, 40002), word(&s, 40004));
    assert!(w != 0 && s3 != 0 && s0 != 0 && w != s3 && s0 != s3, "{w:04X} {s0:04X} {s3:04X}");
}

const GFX_ASM: &str = ";@ var gfx_ball:u8[]\ngfx_ball:\n        db 1,2,3,4\n;@ var gfx_one:u8\ngfx_one:\n        db 7\n";

/// ERGONOMICS §3 #3: asm data without `@`: an array is its address; an
/// 8-bit scalar is an error naming `@`.
#[test]
fn row_03_asm_data_without_at() {
    let head = "#include \"kit.bas\"\n#include \"asm.bas\"\nDIM p AS UInteger\nDIM x AS UByte\n";
    let b = built(SPRITES, &format!("{head}p = kit_spr_set(0, 10, 20, gfx_ball, $F8, $42)\nPOKE UInteger 40000, kit_spr(0).gfx\n"), &[("gfx.asm", GFX_ASM)]);
    let s = run(&b);
    assert_eq!(word(&s, 40000), b.build.symbol("gfx_ball").unwrap());
    let e = errors(SPRITES, &format!("{head}p = kit_spr_set(0, 10, 20, x, $F8, $42)\n"), &[("gfx.asm", GFX_ASM)]);
    one(&e, "main.bas:5:28: kit_spr_set: frame is an address, and x is a UByte (its value); write @x");
    let e = errors(SPRITES, &format!("{head}p = kit_spr_set(0, 10, 20, gfx_one, $F8, $42)\n"), &[("gfx.asm", GFX_ASM)]);
    one(&e, "kit_spr_set: frame is an address, and gfx_one is a UByte (its first byte); write @gfx_one");
}

const SFX: &str = "#include \"kit.bas\"\nDIM sfxZap(8) AS UByte => {12, 40, 6, 15 * KIT_SFX_VOL, 6, 120, 246, 10 * KIT_SFX_VOL, KIT_SFX_END}\n";

/// ERGONOMICS §3 #4: an element's value for an address.
#[test]
fn row_04_element_value_as_address() {
    let e = errors(SOUND, &format!("{SFX}kit_sfx_play(sfxZap(0), 1)\n"), &[]);
    one(&e, "main.bas:3:14: kit_sfx_play: effect is an address, and sfxZap(0) is a UByte value; write sfxZap or @sfxZap(0)");
}

/// ERGONOMICS §3 #5: a whole array is its address.
#[test]
fn row_05_whole_array_as_address() {
    built(SOUND, &format!("{SFX}kit_sfx_play(sfxZap, 1)\nkit_sfx_play(@sfxZap(4), 1)\n"), &[]);
}

/// ERGONOMICS §3 #6: logical AND on a Kit flag (KIT_IN_RIGHT is 1, so
/// only the bindings' `flags` hint tells it is a bit); none for bAND.
#[test]
fn row_06_logical_and_on_a_flag() {
    let main = "#include \"kit.bas\"\nDIM k AS UByte\nDIM x AS UByte\n\
                IF k AND KIT_IN_RIGHT THEN x = 1\n\
                IF k bAND KIT_IN_RIGHT THEN x = 2\n\
                IF (k bAND KIT_IN_LEFT) AND x < 3 THEN x = 3\n\
                IF x = 1 AND k = 2 THEN x = 4\n";
    let b = built(&["core", "input"], main, &[]);
    let w: Vec<&String> = b.build.warnings.iter().filter(|w| w.contains("logical")).collect();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].contains("main.bas:4:")
            && w[0].ends_with("AND is logical in BASIC: k AND KIT_IN_RIGHT is true whenever k is not 0, as KIT_IN_RIGHT (1) is a single bit. For the bit, write (k bAND KIT_IN_RIGHT)"),
        "{}",
        w[0]
    );
}

/// ERGONOMICS §3 #8: names of modules ferrite-game.toml does not select:
/// one error per module, no "unknown SUB" or DIM advice after it.
#[test]
fn row_08_module_not_selected() {
    let main = "#include \"kit.bas\"\nkit_init()\nkit_spr_set(0, 10, 20, 0, $F8, $42)\nx = kit_in_now\n\
                IF KIT_IN_FIRE THEN kit_init()\nkit_spr_hide(0)\nkit_in_now = 5\nDIM s AS kit_sprite\n";
    let e = errors(&["core"], main, &[]);
    assert_eq!(
        e,
        [
            "main.bas:3:1: kit_spr_set is in Kit module 'sprites', which ferrite-game.toml does not select: add \"sprites\" to [kit] modules",
            "main.bas:4:5: kit_in_now is in Kit module 'input', which ferrite-game.toml does not select: add \"input\" to [kit] modules",
        ],
        "{}",
        e.join("\n")
    );
}

/// ERGONOMICS §3 #10: the wrong number of arguments, with the signature.
#[test]
fn row_10_argument_count() {
    let e = errors(SPRITES, "#include \"kit.bas\"\nDIM p AS UInteger\np = kit_spr_set(0, 10, 20, 0, $F8)\n", &[]);
    one(&e, "main.bas:3:5: kit_spr_set takes 6 arguments, 5 given: kit_spr_set(slot, x, y, frame, and_mask, or_mask)");
    let e = errors(&["core", "screen"], "#include \"kit.bas\"\nkit_cls()\n", &[]);
    one(&e, "kit_cls takes 1 argument, 0 given: kit_cls(colour)");
    // An extra output may be left out.
    let e = errors(UTIL, "#include \"kit.bas\"\nDIM a, b AS UInteger\nDIM v AS UByte\nv = kit_rand(a, b)\n", &[]);
    one(&e, "kit_rand takes 0 to 1 arguments, 2 given: kit_rand([seed])");
}

/// ERGONOMICS §3 #12: `kit_rand()`, its extra output left out.
#[test]
fn row_12_output_left_out() {
    let main = "#include \"kit.bas\"\nDIM v, w AS UByte\nkit_srand($1234)\nv = kit_rand()\nw = kit_rand()\n\
                IF kit_rand() bAND 1 THEN POKE 40002, 1\nPOKE 40000, v\nPOKE 40001, w\n";
    let s = run(&built(UTIL, main, &[]));
    assert_ne!(s.machine.peek(40000), s.machine.peek(40001));
}

/// ERGONOMICS §3 #13: a constant for an output.
#[test]
fn row_13_constant_for_an_output() {
    let e = errors(UTIL, "#include \"kit.bas\"\nDIM v AS UByte\nv = kit_rand(0)\n", &[]);
    one(&e, "main.bas:3:14: seed is an output: leave it out, or give a UInteger variable");
}

/// ERGONOMICS §3 #14: an output into a variable of the wrong type.
#[test]
fn row_14_output_of_the_wrong_type() {
    let e = errors(UTIL, "#include \"kit.bas\"\nDIM v, s AS UByte\nv = kit_rand(s)\n", &[]);
    one(&e, "main.bas:3:14: BYREF seed: s is UByte, not UInteger; leave it out if you don't need it");
}

/// ERGONOMICS §3 #16: a misspelt routine.
#[test]
fn row_16_misspelt_routine() {
    let e = errors(SPRITES, "#include \"kit.bas\"\nkit_spr_sett(0, 10, 20, 0, $F8, $42)\n", &[]);
    one(&e, "main.bas:2:1: unknown SUB kit_spr_sett: did you mean kit_spr_set?");
    let e = errors(UTIL, "#include \"kit.bas\"\nDIM v AS UByte\nv = kit_rnad()\n", &[]);
    one(&e, "kit_rnad is not an array, a FUNCTION or a built-in function: did you mean kit_rand?");
    // Nothing close: no guess.
    let e = errors(UTIL, "#include \"kit.bas\"\nfrobnicate(1)\n", &[]);
    assert_eq!(e, ["main.bas:2:1: unknown SUB frobnicate"]);
}

/// ERGONOMICS §3 #18: a misspelt variable; no DIM advice for a Kit name.
#[test]
fn row_18_misspelt_variable() {
    let e = errors(&["core", "input"], "#include \"kit.bas\"\nx = kit_in_nw\n", &[]);
    one(&e, "main.bas:2:5: variable kit_in_nw is not declared: did you mean kit_in_now");
    let e = errors(&["core", "input"], "#include \"kit.bas\"\nx = KIT_IN_FIR\n", &[]);
    one(&e, "variable KIT_IN_FIR is not declared: did you mean KIT_IN_FIRE?");
    let e = errors(&["core", "input"], "#include \"kit.bas\"\nx = kit_zork\n", &[]);
    one(&e, "variable kit_zork is not declared, and the Kit has no kit_zork");
    assert!(!e[0].contains("DIM"), "{e:?}");
}

/// ERGONOMICS §3 #19: a Kit routine in the wrong case (names are
/// case-sensitive, as in zxbc).
#[test]
fn row_19_wrong_case() {
    let e = errors(&["core", "screen"], "#include \"kit.bas\"\nKIT_INIT()\nKit_Cls(0)\n", &[]);
    assert_eq!(
        e,
        ["main.bas:2:1: unknown SUB KIT_INIT: Kit routines are lower case: kit_init", "main.bas:3:1: unknown SUB Kit_Cls: Kit routines are lower case: kit_cls"],
        "{e:?}"
    );
}

/// ERGONOMICS §3 #20: a constant a UByte input cannot hold.
#[test]
fn row_20_constant_out_of_range() {
    let b = built(&["core", "screen"], "#include \"kit.bas\"\nkit_cls(300)\nkit_print_glyph(65, -1, 3, $47)\nkit_cls(255)\n", &[]);
    let w: Vec<&String> = b.build.warnings.iter().filter(|w| w.contains("does not fit")).collect();
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[0].ends_with("main.bas:2:9: warning: 300 does not fit colour (UByte, 0-255): it becomes 44"), "{}", w[0]);
    assert!(w[1].ends_with("main.bas:3:21: warning: -1 does not fit col (UByte, 0-255): it becomes 255"), "{}", w[1]);
}

const TASKS: &str = "#include \"kit.bas\"\nDIM t AS UInteger\nSUB fast(elapsed AS UByte)\nEND SUB\n\
                     SUB slow(a AS UInteger, b AS UInteger)\nEND SUB\nFUNCTION f(elapsed AS UByte) AS UByte\n    RETURN 1\nEND FUNCTION\n";

/// ERGONOMICS §3 #21: a constant that breaks the contract's `requires`.
#[test]
fn row_21_constant_breaks_requires() {
    let e = errors(SCHED, &format!("{TASKS}t = kit_fr_task_add(@fast, 0, 1)\nt = kit_fr_task_add(@fast, 200, 1)\n"), &[]);
    assert_eq!(e.len(), 2, "{e:?}");
    assert!(e[0].ends_with("main.bas:10:5: kit_fr_task_add requires 1 <= period <= 127; period is 0"), "{e:?}");
    assert!(e[1].ends_with("kit_fr_task_add requires 1 <= period <= 127; period is 200"), "{e:?}");
    built(SCHED, &format!("{TASKS}t = kit_fr_task_add(@fast, 127, 1)\nt = kit_fr_task_add(0, 1, 0)\n"), &[]);
}

/// ERGONOMICS §3 #22: a callback of the wrong shape (the bindings'
/// `#pragma zxc_callback`).
#[test]
fn row_22_callback_shape() {
    let e = errors(SCHED, &format!("{TASKS}t = kit_fr_task_add(@slow, 4, 1)\nt = kit_fr_task_add(@f, 4, 1)\nt = kit_fr_task_add(1234, 4, 1)\n"), &[]);
    assert_eq!(
        e,
        [
            "main.bas:10:21: kit_fr_task_add: routine is called as task_fn(elapsed AS UByte); slow takes (a AS UInteger, b AS UInteger)",
            "main.bas:11:21: kit_fr_task_add: routine is called as task_fn(elapsed AS UByte); f is a FUNCTION: make it a SUB",
            "main.bas:12:21: kit_fr_task_add: routine is called as task_fn(elapsed AS UByte); 1234 is a number: give a SUB's address (@name)",
        ],
        "{e:?}"
    );
}

/// ERGONOMICS §3 #24: a callback without `@`.
#[test]
fn row_24_callback_without_at() {
    let e = errors(SCHED, &format!("{TASKS}t = kit_fr_task_add(fast, 4, 1)\n"), &[]);
    one(&e, "main.bas:10:21: kit_fr_task_add: routine wants the address of a SUB: write @fast");
}

/// ERGONOMICS §3 #25: writing a variable only the Kit writes.
#[test]
fn row_25_writing_a_kit_variable() {
    let e = errors(&["core", "input"], "#include \"kit.bas\"\nkit_in_now = 5\nkit_frames = 0\nkit_in_mode = 1\n", &[]);
    assert_eq!(
        e,
        ["main.bas:2:1: kit_in_now is set by kit_read_input; games read it", "main.bas:3:1: kit_frames is set by kit_isr; games read it"],
        "{e:?}"
    );
    // `?`: written by the Kit as a whole; a local of the same name is the
    // SUB's own.
    let src = "#pragma zxc_readonly = \"count=?\"\nDIM count AS UByte\nSUB s\n    DIM count AS UByte\n    count = 1\nEND SUB\ncount = 2\n";
    let e = zxc::build_basic(&[SourceFile::new("r.bas", src)], &[], &|_, _| None, &Options::default()).unwrap_err();
    assert_eq!(e, ["r.bas:7:1: error: count is set by the Kit; games read it"]);
}

/// ERGONOMICS §3 #26: writing a Kit constant.
#[test]
fn row_26_writing_a_kit_constant() {
    let e = errors(&["core", "input"], "#include \"kit.bas\"\nKIT_IN_FIRE = 1\n", &[]);
    one(&e, "main.bas:2:1: KIT_IN_FIRE is a constant");
}

/// ERGONOMICS §3 #27: a String for an address that is not text; text
/// inputs take Strings.
#[test]
fn row_27_string_to_an_address() {
    let e = errors(SOUND, "#include \"kit.bas\"\nkit_sfx_play(\"ZAP\", 1)\n", &[]);
    one(&e, "main.bas:2:14: kit_sfx_play: effect is an address, not text");
    built(&["core", "screen"], "#include \"kit.bas\"\nDIM a$ AS String\na$ = \"HI\"\nkit_print_str(\"HELLO\", 0, 0, 7)\nkit_print_str(a$, 0, 1, 7)\n", &[]);
}

/// ERGONOMICS §3 #28: a String for a number names the parameter.
#[test]
fn row_28_string_to_a_number() {
    let e = errors(&["core", "screen"], "#include \"kit.bas\"\nkit_cls(\"x\")\n", &[]);
    one(&e, "main.bas:2:9: kit_cls: colour is a number (UByte), not a String");
}

/// ERGONOMICS §3 #32: calling a Kit internal routine.
#[test]
fn row_32_calling_a_kit_internal() {
    let e = errors(SPRITES, "#include \"kit.bas\"\nkit_isr()\nkit_fwd_copy(0, 0)\n", &[]);
    assert_eq!(
        e,
        ["main.bas:2:1: kit_isr is internal to the Kit; games don't call it", "main.bas:3:1: kit_fwd_copy is internal to the Kit; games don't call it"],
        "{e:?}"
    );
}

/// ERGONOMICS §3 #33: TYPE in a user program compiles (M6) and runs.
#[test]
fn row_33_type_in_a_user_program() {
    let src = "TYPE pt\n    x AS UByte\n    y AS UInteger\nEND TYPE\nDIM a AS pt\nDIM ps(2) AS pt\na.x = 3\na.y = 1000\nps(2) = a\n\
               POKE UInteger 40000, ps(2).x + ps(2).y\n";
    let b = zxc::build_basic(&[SourceFile::new("ty.bas", src)], &[], &|_, _| None, &Options::default()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = Session::new(&b, None, false).finish(1_000_000);
    assert!(r.returned);
    assert_eq!(r.machine.peek(40000) as u16 | (r.machine.peek(40001) as u16) << 8, 1003);
}

/// ERGONOMICS §3 #34: a Kit program compiled alone (not by the project
/// build): one error, no cascade.
#[test]
fn row_34_kit_program_outside_a_project() {
    let src = "#include \"kit.bas\"\n#include \"asm.bas\"\nkit_init()\nkit_cls(0)\n";
    let e = zxc::build_basic(&[SourceFile::new("k.bas", src)], &[], &|_, _| None, &Options::default()).unwrap_err();
    assert_eq!(
        e,
        [
            "k.bas:1:1: error: kit.bas is generated by the project build: run zxc build on the folder with ferrite-game.toml",
            "k.bas:2:1: error: asm.bas is generated by the project build: run zxc build on the folder with ferrite-game.toml",
        ]
    );
}

/// ERGONOMICS §3 #34 inside a project build whose ferrite-game.toml has
/// no [kit]: "run zxc build" would be no help there; the message names
/// the manifest line that makes kit.bas (and why asm.bas is missing).
#[test]
fn row_34_kit_program_in_a_project_without_kit() {
    let manifest = "name = \"d\"\nsource = \"main.bas\"\nformats = [\"tap\"]\n";
    let main = "#include \"kit.bas\"\n#include \"asm.bas\"\nkit_init()\nkit_cls(0)\n";
    let map: HashMap<String, Vec<u8>> = [(MANIFEST.to_string(), manifest.as_bytes().to_vec()), ("main.bas".to_string(), main.as_bytes().to_vec())].into();
    let read = move |p: &str| map.get(p).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found"));
    let m = read_manifest(&read).unwrap();
    let e = build_project_with(&m, &read, &|_| Ok(Vec::new())).unwrap_err();
    let got: Vec<String> = e.errors.iter().map(|e| format!("{}:{}:{}: {}", e.file, e.line, e.column, e.message)).collect();
    assert_eq!(
        got,
        [
            "main.bas:1:1: kit.bas is generated from the Game Kit, which ferrite-game.toml does not use: add kit = true (or a [kit] section) to ferrite-game.toml",
            "main.bas:2:1: asm.bas is generated from the project's asm files with ;@ declarations, and the project has none (list the .asm file in sources; declare its routines with ;@ lines)",
        ]
    );
    // With the Kit, kit.bas is there (and only asm.bas is missing).
    let errs = errors(&["core"], "#include \"kit.bas\"\n#include \"asm.bas\"\nkit_init()\n", &[]);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].starts_with("main.bas:2:1: asm.bas is generated from the project's asm files"), "{errs:?}");
}

/// ERGONOMICS §3 #35 (F17): `zxc check --compat` on a Kit program sees
/// the Kit: one line per generated file (what in it zxbc cannot build),
/// then each zxc-only use in the game's own source.
#[test]
fn row_35_compat_report_sees_the_kit() {
    let modules = ["core", "screen", "bg", "sprites", "util", "sound"];
    let main = "#include \"kit.bas\"\n#include \"asm.bas\"\nDIM v AS UByte\nDIM p AS UInteger\nDIM sfx(3) AS UByte => {1, 2, 3, 0}\n\
                kit_srand(1)\nv = kit_rand()\nkit_sfx_play(sfx, 1)\nkit_print_str(\"HI\", 0, 0, 7)\nkit_spr(1).x = 5\n\
                p = kit_spr_set(0, 1, 2, gfx_ball, 0, 0)\n";
    let b = built(&modules, main, &[("gfx.asm", GFX_ASM)]);
    let gen_text = |n: &str| b.generated.iter().find(|(p, _)| p.ends_with(n)).unwrap().1.clone();
    let (kit_bas, asm_bas) = (gen_text("kit.bas"), gen_text("asm.bas"));
    let include = move |name: &str, _: bool| match name {
        "kit.bas" => Some(kit_bas.clone()),
        "asm.bas" => Some(asm_bas.clone()),
        _ => None,
    };
    let ds = zxc_basic::check_compat(&[zxc_basic::Source { path: "main.bas", text: main }], &include, &Default::default());
    let text: Vec<String> = ds.iter().map(|d| d.to_string()).collect();
    let all = text.join("\n");
    assert!(ds.iter().all(|d| !d.is_error()), "{all}");
    // The generated files first, one line each.
    let kit = &text[0];
    assert!(kit.starts_with("kit.bas:1:1: warning[Z0100]: kit.bas (generated): "), "{all}");
    assert!(kit.ends_with(": zxc-only; zxbc cannot build this program"), "{all}");
    let counts = kit.split(": ").nth(3).unwrap();
    for (i, code) in ["DECLARE ... CONTRACT (Z0104)", "DECLARE EXTERN (Z0103)", "TYPE (Z0101)"].iter().enumerate() {
        let part = counts.split(", ").nth(i).unwrap_or("");
        assert!(part.ends_with(code) && part.split(' ').next().unwrap().parse::<u32>().is_ok_and(|n| n > 0), "{part}: {all}");
    }
    assert!(text[1].starts_with("asm.bas:1:1: warning[Z0100]: asm.bas (generated): 2 DECLARE EXTERN (Z0103)"), "{all}");
    assert_eq!(text.iter().filter(|t| t.starts_with("kit.bas") || t.starts_with("asm.bas")).count(), 2, "{all}");
    // Then the game's own uses, at their lines.
    let at = |line: u32, code: &str| ds.iter().any(|d| d.file == "main.bas" && d.line == line && d.code == Some(code));
    for (line, code) in [(7, "Z0109"), (8, "Z0110"), (9, "Z0105"), (10, "Z0111"), (10, "Z0112"), (11, "Z0110")] {
        assert!(at(line, code), "no {code} at line {line}:\n{all}");
    }
    let ty = zxc_basic::check_compat(&[zxc_basic::Source { path: "t.bas", text: "TYPE pt\n    x AS UByte\nEND TYPE\n" }], &|_, _| None, &Default::default());
    assert!(ty[0].to_string().contains("TYPE records (documented Boriel, but not built by the pinned zxbc 1.19.0"), "{ty:?}");
}

/// Run a single-file BASIC program; the bytes at 40000...
fn run_one(src: &str, n: u16) -> Vec<u8> {
    let b = zxc::build_basic(&[SourceFile::new("p.bas", src)], &[], &|_, _| None, &Options::default()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = Session::new(&b, None, false).finish(5_000_000);
    assert!(r.returned, "the program did not return");
    (0..n).map(|i| r.machine.peek(40000 + i)).collect()
}

/// zxc's library includes guard themselves (`#pragma once`), as zxbc's
/// do: <string.bas> then <lcase.bas> (which includes it) is one copy.
#[test]
fn library_includes_once() {
    let src = "#include <string.bas>\n#include <lcase.bas>\n#include <keys.bas>\n#include <keys.bas>\n#include <point.bas>\n#include <point.bas>\n\
               #include <attr.bas>\n#include <attr.bas>\n#include <screen.bas>\n#include <screen.bas>\n\
               POKE 40000, CODE(left(\"xyz\", 1))\nPOKE 40001, CODE(LCase(\"Q\"))\n";
    assert_eq!(run_one(src, 2), [b'x', b'q']);
}

/// Library include names in any case, as zxbc finds them (and still one
/// copy for `#pragma once`).
#[test]
fn library_include_names_in_any_case() {
    let src = "#include <MemCopy.bas>\n#include <HEX.bas>\n#include <hex.bas>\n#include \"String.BAS\"\n\
               DIM h AS String\nh = hex16(4660)\nPOKE 40000, CODE(h)\nPOKE 40001, LEN(h)\n\
               POKE 40010, 5\nMemCopy(40010, 40002, 1)\nPOKE 40003, CODE(right(\"ab\", 1))\n";
    assert_eq!(run_one(src, 4), [b'1', 4, 5, b'b']);
}

/// A FASTCALL SUB whose first stack parameter is a byte: the prologue
/// copies the stack slots one byte late (the byte's home gets the pushed
/// F, and the last byte lands past the frame: here `i`'s low byte).
/// (Fixed in zxc-z80's prologue: the copy starts at the block, M6.5.)
#[test]
fn fastcall_byte_stack_parameter() {
    let src = "SUB FASTCALL f(x AS UByte, y AS UByte)\n    POKE 40000, x\n    POKE 40001, y\nEND SUB\n\
               SUB FASTCALL clob(x AS UByte, y AS UByte)\n    ASM\n        pop hl\n        pop af\n        push hl\n    END ASM\nEND SUB\n\
               DIM i AS UInteger\ni = $1234\nf(7, 9)\nPOKE UInteger 40002, i\nFOR i = 0 TO 10: clob(1, 2): NEXT i\nPOKE 40004, i\n";
    assert_eq!(run_one(src, 5), [7, 9, 0x34, 0x12, 11]);
}

/// ERGONOMICS §3 #36: a record copied from a `ptr<record>` FUNCTION.
#[test]
fn row_36_record_from_a_pointer_function() {
    let e = errors(SPRITES, "#include \"kit.bas\"\nDIM s AS kit_sprite\nDIM i AS UByte\ns = kit_spr_slot(i)\n", &[]);
    one(
        &e,
        "main.bas:4:1: s = kit_spr_slot(i) would copy the kit_sprite record it points to, and changes to s would not reach it: \
         declare s AS kit_sprite PTR to use the record itself, or pass it to a SUB with BYREF s AS kit_sprite",
    );
}

/// ERGONOMICS §3 #37: writing a field only the Kit writes, through an
/// element, a BYREF record and a PTR; other fields are the game's.
#[test]
fn row_37_writing_a_kit_field() {
    let main = "#include \"kit.bas\"\nDIM i AS UByte\nDIM p AS kit_sprite PTR\n\
                SUB paint(BYREF s AS kit_sprite)\n    s.or_mask = $42\n    s.x = 3\nEND SUB\n\
                kit_spr(i).and_mask = $F8\np = kit_spr_slot(1)\np.key = 0\nkit_spr(i).x = 10\np.y = 20\n";
    let e = errors(SPRITES, main, &[]);
    assert_eq!(
        e,
        [
            "main.bas:5:5: or_mask is set by kit_spr_paint; games read it",
            "main.bas:8:1: and_mask is set by kit_spr_paint; games read it",
            "main.bas:10:1: key is set by kit_spr_render; games read it",
        ],
        "{e:?}"
    );
}

/// F16 in BASIC: a sound effect as `kit_sfx_step` records (record
/// initialisers, M6.5) is the same bytes as the byte table, terminator
/// aside, and plays through `kit_sfx_play(sfx, 1)`.
#[test]
fn sfx_steps_as_records() {
    let main = "#include \"kit.bas\"\n\
                DIM sfx(2) AS kit_sfx_step => {{12, 40, 6, 15 * KIT_SFX_VOL}, {6, 120, -10, 10 * KIT_SFX_VOL}, {KIT_SFX_END}}\n\
                DIM i AS UByte\n\
                FOR i = 0 TO 11\n    POKE 40000 + i, PEEK(@sfx + i)\nNEXT i\n\
                kit_sfx_play(sfx, 1)\n";
    let s = run(&built(SOUND, main, &[]));
    let got: Vec<u8> = (0..12).map(|k| s.machine.peek(40000 + k)).collect();
    assert_eq!(got, [12, 40, 6, 0xF0, 6, 120, 246, 0xA0, 0, 0, 0, 0]);
}
