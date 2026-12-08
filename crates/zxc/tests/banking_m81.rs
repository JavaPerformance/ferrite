//! 128K banking, M8.1 fixes (Glimmerwood 2, Kit K18):
//!
//! * `[compile] banks = [1]` placed functions that draw through the Kit
//!   into bank 1: the double buffer pages bank 7 at $C000, where the
//!   banked code is, and the game crashed. Automatic placement now keeps
//!   in main memory every function that reaches hand-written code (or
//!   calls through a pointer), and every function called from one that
//!   pages $C000 (`db_begin`, `db_end`, `db_other`, `page_c000`), each
//!   with its reason in the bank map. An explicitly banked function that
//!   calls one of those routines (itself or through main memory) is an
//!   error; one called from a function that pages and reaching
//!   hand-written code, a warning.
//! * Main-memory code reading `__bank(n)` data through a table of
//!   pointers or a struct field in main memory (Glimmerwood 2's
//!   `level_name[]`) was silent: now a warning. Naming the banked data
//!   (indexing it, taking a pointer from it, a banked struct's field) was
//!   and is an error.

use std::collections::HashMap;

use zx::{Machine, Model, Options as ZxOptions, Tape128Mode};
use zx_pack::Manifest;
use zxc::project::{ProjectBuild, build_project};

const MANIFEST_C: &str = "name = \"banked\"\nsource = \"main.c\"\nmodel = \"128k\"\nformats = [\"tap\"]\n";

fn project(manifest: &str, files: &[(&str, &str)]) -> Result<ProjectBuild, String> {
    let m = Manifest::parse(manifest).map_err(|e| e.to_string())?;
    let files: HashMap<String, Vec<u8>> = files.iter().map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())).collect();
    let read = |p: &str| files.get(p).cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, p.to_string()));
    build_project(&m, &read).map_err(|e| format!("{}\n{}", e.message, e.errors.iter().map(|x| x.message.clone()).collect::<Vec<_>>().join("\n")))
}

/// A Kit project (games/kit's modules, `core` only).
fn kit_project(manifest_extra: &str, files: &[(&str, &str)]) -> Result<ProjectBuild, String> {
    use zx_pack::include::{MANIFEST, read_manifest};
    let kit_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/kit");
    let manifest = format!("name = \"banked\"\nsource = \"main.c\"\nmodel = \"128k\"\nformats = [\"tap\"]\n{manifest_extra}\n[kit]\npath = \"kit\"\nmodules = [\"core\"]\n");
    let mut map: HashMap<String, Vec<u8>> = HashMap::new();
    map.insert(MANIFEST.into(), manifest.into_bytes());
    for (n, t) in files {
        map.insert(n.to_string(), t.as_bytes().to_vec());
    }
    let mut names = Vec::new();
    for e in std::fs::read_dir(&kit_dir).unwrap() {
        let n = e.unwrap().file_name().to_string_lossy().to_string();
        if n.ends_with(".asm") {
            map.insert(format!("kit/{n}"), std::fs::read(kit_dir.join(&n)).unwrap());
            names.push(n);
        }
    }
    let read = move |p: &str| map.get(p).cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not found"));
    let list = move |d: &str| -> std::io::Result<Vec<String>> { Ok(if d == "kit" { names.clone() } else { Vec::new() }) };
    let m = read_manifest(&read).map_err(|e| e.to_string())?;
    zxc::project::build_project_with(&m, &read, &list).map_err(|e| format!("{}\n{}", e.message, e.errors.iter().map(|x| x.message.clone()).collect::<Vec<_>>().join("\n")))
}

fn sym(b: &ProjectBuild, name: &str) -> u16 {
    b.build.symbol(name).unwrap_or_else(|| panic!("no symbol {name}"))
}

fn peek16(m: &Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8
}

const PURE: usize = 40;

/// A small double-buffered Kit program too big for main memory from
/// `org`: PURE pure functions, and a frame that draws into the back
/// screen (bank 7 at $C000 while drawing) from C.
fn db_program() -> String {
    let mut s = String::from("#include \"kit.h\"\nunsigned result;\nunsigned char done;\nunsigned char bad;\n");
    for k in 0..PURE {
        s += &format!(
            "__attribute__((noinline)) unsigned pure{k}(unsigned x)\n{{\n    unsigned s = {k};\n    for (unsigned char j = 0; j < 4; j++) {{\n        s = s * {m} + (x ^ j) + {k};\n        if (s & 0x100) s ^= 0x{h:04X};\n    }}\n    return s;\n}}\n",
            m = 3 + k % 5,
            h = 0x1234 + 77 * k
        );
    }
    s += "/* Pure C, but it expects the back screen at $C000: only drawn from draw. */\n\
          __attribute__((noinline)) void paint(unsigned char k)\n{\n    volatile unsigned char *p = (volatile unsigned char *)0xC000;\n    p[k] = k;\n    if (p[k] != k) bad++;\n}\n\
          __attribute__((noinline)) void draw(unsigned char k)\n{\n    kit_db_flip();\n    kit_db_begin();\n    paint(k);\n    kit_db_end();\n}\n\
          int main(void)\n{\n    unsigned s = 0;\n    kit_init();\n    kit_db_enable(1);\n    for (unsigned char i = 0; i < 60; i++) {\n        s = s * 3";
    for k in 0..PURE {
        s += &format!(" + pure{k}(s + i)");
    }
    s += ";\n        draw(i);\n    }\n    result = s;\n    done = 0xA5;\n    for (;;) {}\n}\n";
    s
}

fn db_expect() -> u16 {
    let pure = |k: usize, x: u16| -> u16 {
        let mut s = k as u16;
        for j in 0..4u16 {
            s = s.wrapping_mul(3 + (k % 5) as u16).wrapping_add(x ^ j).wrapping_add(k as u16);
            if s & 0x100 != 0 {
                s ^= 0x1234 + 77 * k as u16;
            }
        }
        s
    };
    let mut s: u16 = 0;
    for i in 0..60u16 {
        let mut t = s.wrapping_mul(3);
        for k in 0..PURE {
            t = t.wrapping_add(pure(k, s.wrapping_add(i)));
        }
        s = t;
    }
    s
}

#[test]
fn auto_placement_keeps_drawing_in_main_memory() {
    let src = db_program();
    let b = kit_project("[compile]\norg = 0xB000\nbanks = [1]\n", &[("main.c", &src)]).unwrap_or_else(|e| panic!("{e}"));
    let map = b.build.bank_map.as_ref().expect("banked");
    eprintln!("{map}");
    let bank1 = map.banks.iter().find(|x| x.bank == 1).expect("bank 1");
    let names: Vec<&str> = bank1.functions.iter().map(|f| f.0.as_str()).collect();
    assert!(!names.contains(&"draw") && !names.contains(&"paint"), "{map}");
    assert!(names.iter().filter(|n| n.starts_with("pure")).count() > 5, "{map}");
    let kept: HashMap<&str, &str> = map.kept.iter().map(|(n, w)| (n.as_str(), w.as_str())).collect();
    assert!(kept.get("draw").is_some_and(|w| w.contains("calls hand-written db_flip") || w.contains("calls hand-written db_begin")), "{map}");
    assert_eq!(kept.get("paint"), Some(&"it is called from draw, which pages $C000 (db_begin): it may expect that bank there"), "{map}");
    let text = map.to_string();
    assert!(text.contains("kept in main memory by automatic placement: 2 functions"), "{text}");
    assert!(text.contains("    paint: it is called from draw, which pages $C000 (db_begin)"), "{text}");
    // Too big even so: the error says what placement kept out.
    let e = kit_project("[compile]\norg = 0xBA00\nbanks = [1]\n", &[("main.c", &src)]).unwrap_err();
    assert!(e.contains("automatic placement kept 2 functions in main memory: paint (it is called from draw"), "{e}");
    // It runs: the far calls in the loop, the drawing into bank 7.
    let mut m = Machine::new(Model::Spectrum128k);
    m.set_frame_skip(true);
    m.set_options(ZxOptions { tape_fast_load: true, tape_sound: false, tape_128_mode: Tape128Mode::Auto, ..Default::default() });
    m.load_file("banked.tap", b.output.file("banked.tap").unwrap()).unwrap();
    let done = sym(&b, "_done");
    let mut ok = false;
    for _ in 0..6000 {
        m.run_frame();
        if m.peek(done) == 0xA5 {
            ok = true;
            break;
        }
    }
    assert!(ok, "not done; PC {:04X}; {}", m.cpu().pc, m.paging_description());
    assert_eq!(peek16(&m, sym(&b, "_result")), db_expect());
    assert_eq!(m.peek(sym(&b, "_bad")), 0);
}

#[test]
fn explicit_banked_code_that_pages_c000_is_an_error() {
    // Directly.
    let e = kit_project("", &[("main.c", "#include \"kit.h\"\nvoid draw(void) __bank(1) { kit_db_begin(); kit_db_end(); }\nint main(void) { kit_init(); draw(); for (;;) {} }\n")]).unwrap_err();
    assert!(
        e.contains("draw (in bank 1) calls db_begin, which returns with another bank paged in at $C000: draw would return into that bank, not its code"),
        "{e}"
    );
    // Through a function in main memory.
    let e = kit_project(
        "",
        &[("main.c", "#include \"kit.h\"\n__attribute__((noinline)) void flip(void) { kit_db_other(); }\nvoid draw(void) __bank(3) { flip(); }\nint main(void) { kit_init(); draw(); for (;;) {} }\n")],
    )
    .unwrap_err();
    assert!(e.contains("draw (in bank 3) calls db_other (through flip, in main memory), which returns with another bank paged in"), "{e}");
    // Calling another banked function that pages is that function's error only.
    let e = kit_project(
        "",
        &[("main.c", "#include \"kit.h\"\nvoid low(void) __bank(4) { kit_page_c000(0); }\nvoid top(void) __bank(3) { low(); }\nint main(void) { kit_init(); top(); for (;;) {} }\n")],
    )
    .unwrap_err();
    assert!(e.contains("low (in bank 4) calls page_c000") && !e.contains("top (in bank 3)"), "{e}");
}

#[test]
fn banked_function_called_while_c000_is_paged_warns() {
    // (`draw` is inlined into main: `used` keeps its own copy, M12a)
    let src = "#include \"kit.h\"\nvoid hud(void) __bank(1) { kit_wait_frames(1); }\n__attribute__((used)) void draw(void) { kit_db_begin(); hud(); kit_db_end(); }\nint main(void) { kit_init(); draw(); for (;;) {} }\n";
    let b = kit_project("", &[("main.c", src)]).unwrap();
    assert!(
        b.build.warnings.iter().any(|w| w.contains("hud (bank 1) is called from draw, which pages $C000 (db_begin), and calls hand-written wait_frames")),
        "{:?}",
        b.build.warnings
    );
    // Not without the paging caller.
    let b = kit_project("", &[("main.c", &src.replace("kit_db_begin(); ", "").replace(" kit_db_end();", ""))]).unwrap();
    assert!(!b.build.warnings.iter().any(|w| w.contains("pages $C000 (")), "{:?}", b.build.warnings);
}

/// Each way main-memory code can read banked data.
#[test]
fn banked_data_read_from_main_memory() {
    let head = "const char name0[] __bank(1) = \"MOSS\";\nconst char name1[] __bank(1) = \"FERN\";\nunsigned char done;\n";
    let tail = "int main(void) { done = 0xA5; return get(1); }\n";
    // (`get` is inlined into main: `used` keeps its own copy, M12a)
    let build = |body: &str| project(MANIFEST_C, &[("main.c", &format!("{head}{}{tail}", body.replacen("unsigned char get(", "__attribute__((used)) unsigned char get(", 1)))]);
    // Array indexing and a pointer taken from the array: errors (M8).
    let e = build("unsigned char get(unsigned char i) { return name0[i]; }\n").unwrap_err();
    assert!(e.contains("get (in main memory) uses name0, which is in bank 1"), "{e}");
    let e = build("unsigned char get(unsigned char i) { const char *p = name1; return p[i]; }\n").unwrap_err();
    assert!(e.contains("get (in main memory) uses name1, which is in bank 1"), "{e}");
    // A banked table of pointers, and a banked struct's field: errors.
    let e = build("const char *const names[2] __bank(1) = { name0, name1 };\nunsigned char get(unsigned char i) { return names[i][0]; }\n").unwrap_err();
    assert!(e.contains("get (in main memory) uses names, which is in bank 1"), "{e}");
    let e = build("struct lv { unsigned char n; const char *name; };\nconst struct lv lvl __bank(1) = { 3, name0 };\nunsigned char get(unsigned char i) { return lvl.n + i; }\n").unwrap_err();
    assert!(e.contains("get (in main memory) uses lvl, which is in bank 1"), "{e}");
    // A string table in main memory (Glimmerwood 2's level_name): a warning.
    let w = |b: &ProjectBuild| b.build.warnings.join("\n");
    let b = build("const char *const names[2] = { name0, name1 };\nunsigned char get(unsigned char i) { return names[i][0]; }\n").unwrap();
    assert!(
        w(&b).contains("warning: names (in main memory) holds the address of name0, which is in bank 1, and get")
            && w(&b).contains("outside bank 1 read")
            && w(&b).contains("what it points to is there only while bank 1 is paged in"),
        "{}",
        w(&b)
    );
    // A struct field in main memory.
    let b = build("struct lv { unsigned char n; const char *name; };\nconst struct lv lvls[2] = { { 3, name0 }, { 4, name1 } };\nunsigned char get(unsigned char i) { return lvls[i].name[0]; }\n").unwrap();
    assert!(w(&b).contains("warning: lvls (in main memory) holds the address of name0, which is in bank 1, and get"), "{}", w(&b));
    // Read only by bank 1's code: no warning.
    let b = build("const char *const names[2] = { name0, name1 };\nunsigned char get(unsigned char i) __bank(1) { return names[i][0]; }\n").unwrap();
    assert!(!w(&b).contains("holds the address"), "{}", w(&b));
}

/// Stack arguments of banked functions (M8.1; Glimmerwood 2's `steer`
/// with five and `cell_relight_e` with four had to pass values through
/// globals): from main memory, from another bank, from the same bank (through
/// the stub), recursively (an IX frame), with a 32-bit argument, and
/// through a function pointer; both profiles, against the interpreter.
const STACK_ARGS_C: &str = r#"
unsigned result;
unsigned char done;
unsigned g5(unsigned char a, unsigned b, unsigned char c, unsigned d, unsigned char e) __bank(3) { return a * 3 + b * 5 + c * 7 + (d ^ e); }
unsigned long g4(unsigned long a, unsigned b, unsigned c, unsigned char d) __bank(3) { return a * 2 + b + (c ^ d); }
unsigned same(unsigned x) __bank(3) { return g5(x, x + 1, x + 2, x + 3, x + 4); }
unsigned other(unsigned x) __bank(4) { return g5(x, 2, 3, 4, 5) + (unsigned)g4(70000ul + x, 1, x, 3); }
unsigned rec(unsigned n, unsigned a, unsigned b, unsigned c) __bank(6) { if (n == 0) return a ^ b ^ c; return rec(n - 1, b, c, a + n) + 1; }
unsigned (*const fp)(unsigned char, unsigned, unsigned char, unsigned, unsigned char) = g5;
volatile unsigned char vin = 1;
int main(void) {
    unsigned s = 0;
    for (unsigned i = 0; i < 20; i++)
        s = s * 3 + g5(i, i * 3, i + vin, i ^ 7, 9) + same(i) + other(i) + rec(i & 7, i, 2 * i, 3) + fp(1, 2, 3, i, 5);
    result = s;
    done = 0xA5;
    return 0;
}
"#;

#[test]
fn banked_functions_take_stack_arguments() {
    for opt in ["", "[compile]\nopt = \"debug\"\n"] {
        let b = project(&format!("{MANIFEST_C}{opt}"), &[("main.c", STACK_ARGS_C)]).unwrap_or_else(|e| panic!("{e}"));
        let map = b.build.bank_map.as_ref().expect("banked");
        let in_bank = |f: &str, n: u8| map.banks.iter().any(|x| x.bank == n && x.functions.iter().any(|g| g.0 == f));
        assert!(in_bank("g5", 3) && in_bank("g4", 3) && in_bank("rec", 6), "{map}");
        // Same-bank calls of a function with stack arguments go through its stub.
        assert!(!b.build.asm.contains("call _g5__b"), "{opt}");
        let (_, it) = zxc_ir::interp::run(&b.build.module, "main", &[]).unwrap();
        let r = it.global_bytes("result").unwrap();
        let want = r[0] as u16 | (r[1] as u16) << 8;
        for model in [Model::Spectrum128k, Model::SpectrumPlus2A] {
            let mut m = Machine::new(model);
            m.set_frame_skip(true);
            m.set_options(ZxOptions { tape_fast_load: true, tape_sound: false, tape_128_mode: Tape128Mode::Auto, ..Default::default() });
            m.load_file("banked.tap", b.output.file("banked.tap").unwrap()).unwrap();
            let done = sym(&b, "_done");
            let mut ok = false;
            for _ in 0..3000 {
                m.run_frame();
                if m.peek(done) == 0xA5 {
                    ok = true;
                    break;
                }
            }
            assert!(ok, "{opt} {model:?}: not done; PC {:04X}; {}", m.cpu().pc, m.paging_description());
            assert_eq!(peek16(&m, sym(&b, "_result")), want, "{opt} {model:?}");
        }
    }
}
