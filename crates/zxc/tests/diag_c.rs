//! ERGONOMICS.md §3, the C rows: each mistake a C Kit game can make, built
//! as a project against the real Kit (games/kit), and the message zxc
//! gives. (The BASIC rows are in diag_basic.rs.)

use std::collections::HashMap;
use std::io;

use zx_pack::include::{MANIFEST, read_manifest};
use zxc::project::{ProjectBuild, build_project_with};

const KIT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/kit/");

/// Every Kit module (so the ones a game leaves out are known too).
fn kit_files() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = std::fs::read_dir(KIT)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".asm"))
        .map(|n| (format!("kit/{n}"), std::fs::read_to_string(format!("{KIT}{n}")).unwrap()))
        .collect();
    v.sort();
    v
}

/// Build a C Kit game: `main.c`, the Kit modules `modules`, and `extra`
/// files (an asm source listed in the manifest when it ends in .asm).
fn build_with(main: &str, modules: &[&str], extra: &[(&str, &str)]) -> Result<ProjectBuild, String> {
    let sources: Vec<String> = extra.iter().filter(|(n, _)| n.ends_with(".asm")).map(|(n, _)| format!("\"{n}\"")).collect();
    let mods: Vec<String> = modules.iter().map(|m| format!("\"{m}\"")).collect();
    // (The screen module's font address, as demo-c sets it.)
    let glyphs = if modules.contains(&"screen") { "glyphs = 0xF800\n" } else { "" };
    let manifest = format!(
        "name = \"d\"\nsource = \"main.c\"\nsources = [{}]\nformats = [\"tap\"]\n[kit]\npath = \"kit\"\nmodules = [{}]\n{glyphs}",
        sources.join(", "),
        mods.join(", ")
    );
    let mut list: Vec<(String, String)> = vec![(MANIFEST.to_string(), manifest), ("main.c".into(), main.into())];
    list.extend(extra.iter().map(|(n, t)| (n.to_string(), t.to_string())));
    list.extend(kit_files());
    let map: HashMap<String, Vec<u8>> = list.iter().map(|(k, v)| (k.clone(), v.as_bytes().to_vec())).collect();
    let read = move |p: &str| map.get(p).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found"));
    let names: Vec<String> = list.iter().map(|(k, _)| k.clone()).collect();
    let lister = move |d: &str| -> io::Result<Vec<String>> {
        Ok(names.iter().filter_map(|n| n.rsplit_once('/').filter(|(p, _)| *p == d).map(|(_, f)| f.to_string())).collect())
    };
    let m = read_manifest(&read).map_err(|e| e.to_string())?;
    build_project_with(&m, &read, &lister).map_err(|e| e.to_string())
}

fn build(main: &str, modules: &[&str]) -> Result<ProjectBuild, String> {
    build_with(main, modules, &[])
}

const BASE_KIT: &[&str] = &["core", "screen", "sprites", "input", "bg"];

/// The sound module's tables (a game supplies them; zeros will do).
const TABLES: &str = "BEEP_NOTES:\n        ds 96\nMUS_NOTES:\n        ds 96\nMUS_INSTR:\n        db 0,0\n";

fn with_sound(main: &str) -> Result<ProjectBuild, String> {
    let mut m = BASE_KIT.to_vec();
    m.push("sound");
    build_with(main, &m, &[("tables.asm", TABLES)])
}

fn program(body: &str) -> String {
    format!("#include <stdint.h>\n#include \"kit.h\"\n\nint main(void)\n{{\n{body}\n    for (;;) {{}}\n}}\n")
}

/// The build fails, and its errors say `want`.
fn error(main: &str, modules: &[&str], want: &str) -> String {
    match build(main, modules) {
        Ok(_) => panic!("built; wanted the error {want:?}\n{main}"),
        Err(e) => {
            assert!(e.contains(want), "wanted {want:?} in:\n{e}");
            e
        }
    }
}

/// The build succeeds, and its warnings say `want`.
fn warning(main: &str, modules: &[&str], want: &str) {
    let b = build(main, modules).unwrap_or_else(|e| panic!("{e}"));
    assert!(b.build.warnings.iter().any(|w| w.contains(want)), "wanted the warning {want:?} in {:#?}", b.build.warnings);
}

fn clean(main: &str, modules: &[&str]) -> ProjectBuild {
    let b = build(main, modules).unwrap_or_else(|e| panic!("{e}\n{main}"));
    assert!(b.build.warnings.is_empty(), "{:#?}", b.build.warnings);
    b
}

/// ERGONOMICS §3 #1: an extra output through a runtime pointer compiles
/// (it was an internal error) and is stored there.
#[test]
fn row_01_extra_output_through_a_pointer() {
    clean(&program("    uint16_t s;\n    uint16_t *ps = &s;\n    uint8_t v = kit_rand(ps);\n    kit_cls(v & 7);\n    kit_rand(&s);"), BASE_KIT);
}

/// ERGONOMICS §3 #7: `==` inside `&` or `|`.
#[test]
fn row_07_precedence_of_bit_tests() {
    let k = "    uint8_t k = kit_in_now;\n";
    warning(
        &program(&format!("{k}    if (k & KIT_IN_FIRE == 0)\n        kit_cls(0);")),
        BASE_KIT,
        "'==' binds tighter than '&': this is k & (KIT_IN_FIRE == 0); write (k & KIT_IN_FIRE) == 0",
    );
    warning(
        &program(&format!("{k}    if (k == KIT_IN_LEFT | KIT_IN_FIRE)\n        kit_cls(0);")),
        BASE_KIT,
        "'==' binds tighter than '|': this is (k == KIT_IN_LEFT) | KIT_IN_FIRE; write k == (KIT_IN_LEFT | KIT_IN_FIRE)",
    );
    // Brackets: no warning.
    clean(&program(&format!("{k}    if ((k & KIT_IN_FIRE) == 0)\n        kit_cls(0);")), BASE_KIT);
}

/// ERGONOMICS §3 #9: a name from a Kit module the game does not select:
/// one error per module, naming the fix.
#[test]
fn row_09_module_not_selected() {
    let e = error(
        &program("    kit_spr_set(0, 10, 20, 0, 0xF8, 0x42);\n    kit_spr_hide(0);\n    if (kit_in_new & KIT_IN_FIRE)\n        kit_cls(0);"),
        &["core", "screen"],
        "kit_spr_set is in Kit module 'sprites', which ferrite-game.toml does not select: add \"sprites\" to [kit] modules",
    );
    assert!(e.contains("kit_in_new is in Kit module 'input', which ferrite-game.toml does not select: add \"input\" to [kit] modules"), "{e}");
    assert_eq!(e.matches("does not select").count(), 2, "once per module:\n{e}");
    assert!(!e.contains("implicit declaration") && !e.contains("not a function"), "{e}");
}

/// ERGONOMICS §3 #11: the argument count, with the prototype.
#[test]
fn row_11_argument_count() {
    let e = error(&program("    kit_spr_set(0, 10, 20, 0, 0xF8);"), BASE_KIT, "main.c:6:5: kit_spr_set: 5 arguments given, 6 expected");
    assert!(e.contains("note: kit.h:") && e.contains("kit_spr_set(uint8_t slot, uint8_t x, uint8_t y,"), "{e}");
    error(&program("    kit_cls();"), BASE_KIT, "kit_cls: 0 arguments given, 1 expected");
}

/// ERGONOMICS §3 #15: `kit_rand()` (its seed output left out).
#[test]
fn row_15_optional_output_left_out() {
    clean(&program("    kit_cls(kit_rand() & 7);"), BASE_KIT);
}

/// ERGONOMICS §3 #17 (and #19's C half): a misspelt or wrongly cased
/// routine is one error with the right name.
#[test]
fn row_17_misspelt_routine() {
    let e = error(&program("    kit_spr_sett(0, 10, 20, 0, 0xF8, 0x42);"), BASE_KIT, "'kit_spr_sett' undeclared: did you mean kit_spr_set (kit.h)?");
    assert!(e.starts_with("1 C error"), "{e}");
    error(&program("    KIT_CLS(0);"), BASE_KIT, "'KIT_CLS' undeclared: did you mean kit_cls (kit.h)?");
    error(&program("    if (kit_in_nw)\n        kit_cls(0);"), BASE_KIT, "'kit_in_nw' undeclared: did you mean kit_in_new or kit_in_now (kit.h)?");
    error(&program("    kit_cls(KIT_IN_FIRA);"), BASE_KIT, "'KIT_IN_FIRA' undeclared: did you mean KIT_IN_FIRE?");
}

/// ERGONOMICS §3 #20, the C half: a constant that does not fit a byte
/// parameter.
#[test]
fn row_20_constant_out_of_range() {
    warning(&program("    kit_cls(300);"), BASE_KIT, "300 does not fit colour (uint8_t, 0-255): it becomes 44");
    warning(&program("    kit_print_glyph(65, -1, 3, 0x47);"), BASE_KIT, "-1 does not fit col (uint8_t, 0-255): it becomes 255");
}

/// ERGONOMICS §3 #21, the C half: a constant that breaks `requires`.
#[test]
fn row_21_constant_breaks_requires() {
    let main = "#include <stdint.h>\n#include \"kit.h\"\nstatic void fast(uint8_t e) { (void)e; }\nint main(void)\n{\n    kit_fr_task_add(fast, 0, 1);\n    for (;;) {}\n}\n";
    error(main, &["core", "frame", "sched"], "kit_fr_task_add requires 1 <= period <= 127; period is 0");
}

/// ERGONOMICS §3 #23: a callback of the wrong shape names the parameter.
#[test]
fn row_23_callback_shape() {
    let main = "#include <stdint.h>\n#include \"kit.h\"\nstatic void slow(uint16_t a, uint16_t b) { (void)a; (void)b; }\nint main(void)\n{\n    kit_fr_task_add(slow, 4, 1);\n    for (;;) {}\n}\n";
    let b = build(main, &["core", "frame", "sched"]).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        b.build.warnings.iter().any(|w| w.contains("incompatible pointer types in argument passing (kit_fr_task_add: routine): 'void (*)(uint16_t, uint16_t)' to 'kit_task_fn'")),
        "{:#?}",
        b.build.warnings
    );
}

/// ERGONOMICS §3 #25 and #37, the C half: writing what only the Kit
/// writes names the routine that does.
#[test]
fn row_25_37_kit_maintained_variables_and_fields() {
    error(&program("    kit_in_now = 5;"), BASE_KIT, "kit_in_now is set by kit_read_input; games read it");
    error(&program("    kit_frames = 0;"), BASE_KIT, "kit_frames is set by kit_isr; games read it");
    error(&program("    kit_spr[0].and_mask = 0xF8;"), BASE_KIT, "and_mask is set by kit_spr_paint; games read it");
    // Fields the game owns stay writable.
    clean(&program("    kit_spr[0].x = 10;"), BASE_KIT);
}

/// ERGONOMICS §3 #26, the C half: a Kit constant is named.
#[test]
fn row_26_writing_a_constant() {
    error(&program("    KIT_IN_FIRE = 5;"), BASE_KIT, "KIT_IN_FIRE is a constant");
}

/// ERGONOMICS §3 #29: `const` data to a Kit routine: no warning (typed
/// `const` parameters).
#[test]
fn row_29_const_data() {
    let main = "#include <stdint.h>\n#include \"kit.h\"\nstatic const kit_sfx_step zap[] = { { 12, 40, 6, 15 * KIT_SFX_VOL }, { KIT_SFX_END } };\nstatic const char title[] = \"HI\";\nint main(void)\n{\n    kit_sfx_play(zap, 1);\n    kit_print_str(title, 0, 0, KIT_BRIGHT | KIT_INK_YELLOW);\n    for (;;) {}\n}\n";
    let b = with_sound(main).unwrap_or_else(|e| panic!("{e}"));
    assert!(b.build.warnings.is_empty(), "{:#?}", b.build.warnings);
}

/// ERGONOMICS §3 #30: an integer for an address (or the reverse) to a
/// Kit routine is an error naming the parameter.
#[test]
fn row_30_integer_and_address_mixed_up() {
    let Err(e) = with_sound(&program("    kit_sfx_play(12, 1);")) else { panic!("built") };
    assert!(e.contains("kit_sfx_play: effect is an address (const kit_sfx_step *), and 12 is an integer"), "{e}");
    let main = "#include <stdint.h>\n#include \"kit.h\"\nstatic const char title[] = \"HI\";\nint main(void)\n{\n    kit_cls(title);\n    for (;;) {}\n}\n";
    error(main, BASE_KIT, "kit_cls: colour is a number (uint8_t), and title is an address");
    // 0 is the null pointer (an output left out).
    clean(&program("    kit_cls(kit_rand(0) & 7);"), BASE_KIT);
}

/// ERGONOMICS §3 #31: a name from asm.h without `#include "asm.h"`.
#[test]
fn row_31_forgot_asm_h() {
    let gfx = ";@ var gfx_ball:u8[]\ngfx_ball:\n        db 1, 2, 3\n";
    let main = program("    kit_spr_set(0, 10, 20, gfx_ball, 0xF8, 0x42);");
    match build_with(&main, BASE_KIT, &[("gfx.asm", gfx)]) {
        Ok(_) => panic!("built"),
        Err(e) => assert!(e.contains("'gfx_ball' undeclared: it is in asm.h (generated from gfx.asm); add #include \"asm.h\""), "{e}"),
    }
}

/// ERGONOMICS §3 #32, the C half: calling a Kit internal.
#[test]
fn row_32_kit_internal() {
    error(&program("    kit_isr();"), BASE_KIT, "kit_isr is internal to the Kit; games don't call it");
    // KIT_INTERNAL (the Kit's own tests) declares them.
    let main = "#include <stdint.h>\n#define KIT_INTERNAL\n#include \"kit.h\"\nint main(void)\n{\n    kit_isr();\n    for (;;) {}\n}\n";
    build(main, BASE_KIT).unwrap_or_else(|e| panic!("{e}"));
}

/// ERGONOMICS §3 #34, the C half: one file alone (no project build) that
/// includes kit.h: one error, no cascade.
#[test]
fn row_34_single_file() {
    let src = "#include \"kit.h\"\nint main(void)\n{\n    kit_init();\n    kit_cls(0);\n    return 0;\n}\n";
    let Err(e) = zxc_c::compile_one("k.c", src) else { panic!("compiled") };
    assert_eq!(e.len(), 1, "{e:#?}");
    assert_eq!(e[0].to_string(), "k.c:1:2: error: kit.h is generated by the project build: run zxc build on the folder with ferrite-game.toml");
}

/// ERGONOMICS §3 #34 in a project build without [kit]: the message names
/// the manifest line that makes kit.h, not "run zxc build".
#[test]
fn row_34_project_without_kit() {
    let manifest = "name = \"d\"\nsource = \"main.c\"\nformats = [\"tap\"]\n";
    let main = "#include \"kit.h\"\nint main(void)\n{\n    kit_init();\n    return 0;\n}\n";
    let map: HashMap<String, Vec<u8>> = [(MANIFEST.to_string(), manifest.as_bytes().to_vec()), ("main.c".to_string(), main.as_bytes().to_vec())].into();
    let read = move |p: &str| map.get(p).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found"));
    let m = read_manifest(&read).unwrap();
    let e = build_project_with(&m, &read, &|_| Ok(Vec::new())).unwrap_err();
    let got: Vec<String> = e.errors.iter().map(|e| format!("{}:{}:{}: {}", e.file, e.line, e.column, e.message)).collect();
    assert_eq!(
        got,
        ["main.c:1:2: kit.h is generated from the Game Kit, which ferrite-game.toml does not use: add kit = true (or a [kit] section) to ferrite-game.toml"]
    );
}

/// ERGONOMICS F18: `zxc build DIR`, the command #34's message names,
/// builds a Kit project on the disk and writes its tape, debug info and
/// bindings into DIR/build.
#[test]
fn zxc_build_dir() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("zxc-build-dir");
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in kit_files() {
        let p = root.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let game = root.join("game");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(
        game.join(MANIFEST),
        "name = \"d\"\nsource = \"main.c\"\nformats = [\"tap\"]\n[kit]\npath = \"../kit\"\nmodules = [\"core\", \"screen\"]\nglyphs = 0xF800\n",
    )
    .unwrap();
    std::fs::write(game.join("main.c"), program("    kit_setup();\n    kit_start();")).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_zxc")).arg("build").arg(&game).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}{}", text, String::from_utf8_lossy(&out.stderr));
    for f in ["build/d.tap", "build/d.fdbg", "build/include/kit.h", "build/include/kit.bas"] {
        assert!(game.join(f).is_file() && text.lines().any(|l| l == f), "{f} not written:\n{text}");
    }
    // A broken one: the error at its place, and a failure.
    std::fs::write(game.join("main.c"), program("    kit_spr_set(0, 1, 2, 0, 0, 0);")).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_zxc")).arg("build").arg(&game).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("main.c:6:5: error: kit_spr_set is in Kit module 'sprites'"), "{err}");
    std::fs::remove_dir_all(&root).unwrap();
}
