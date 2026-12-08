//! 128K banking, M10b (docs/compilers/PROGRESS.md, "M10b"):
//!
//! * hand-written routines that never page $C000-$FFFF nor use memory
//!   there (`;@ pages none`, or derived from their code) no longer keep
//!   their callers in main memory under automatic placement, nor give the
//!   "banked code calls hand-written routines" warning;
//! * pure C called from hand-written code (a callback) that dereferences
//!   a pointer it was given, and a banked function returning a pointer to
//!   its bank's data into main memory: warnings;
//! * the bank map's contention hint (hot banked code in a contended bank).

use std::collections::HashMap;

use zx_pack::Manifest;
use zxc::project::{ProjectBuild, build_project};

/// A Kit project (games/kit's modules `core` and `util`).
fn kit_project(manifest_extra: &str, files: &[(&str, &str)]) -> Result<ProjectBuild, String> {
    use zx_pack::include::{MANIFEST, read_manifest};
    let kit_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/kit");
    let manifest = format!(
        "name = \"banked\"\nsource = \"main.c\"\nmodel = \"128k\"\nformats = [\"tap\"]\n{manifest_extra}\n[kit]\npath = \"kit\"\nmodules = [\"core\", \"util\"]\n"
    );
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

fn project(manifest: &str, files: &[(&str, &str)]) -> Result<ProjectBuild, String> {
    let m = Manifest::parse(manifest).map_err(|e| e.to_string())?;
    let files: HashMap<String, Vec<u8>> = files.iter().map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())).collect();
    let read = |p: &str| files.get(p).cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, p.to_string()));
    build_project(&m, &read).map_err(|e| format!("{}\n{}", e.message, e.errors.iter().map(|x| x.message.clone()).collect::<Vec<_>>().join("\n")))
}

const PURE: usize = 40;

/// A Kit program too big for main memory from $B000: PURE functions that
/// call `call(k)` (a Kit or hand-written routine), and main.
fn program(call: &dyn Fn(usize) -> String, extra: &str) -> String {
    let mut s = format!("#include \"kit.h\"\nunsigned result;\n{extra}\n");
    for k in 0..PURE {
        s += &format!(
            "__attribute__((noinline)) unsigned work{k}(unsigned x)\n{{\n    unsigned s = {k};\n    for (unsigned char j = 0; j < 4; j++) {{\n        s = s * {m} + (x ^ j) + {k};\n        if (s & 0x100) s ^= 0x{h:04X};\n    }}\n    {c};\n    return s;\n}}\n",
            m = 3 + k % 5,
            h = 0x1234 + 77 * k,
            c = call(k)
        );
    }
    s += "int main(void)\n{\n    unsigned s = 0;\n    kit_init();\n    for (unsigned char i = 0; i < 4; i++) {\n        s = s * 3";
    for k in 0..PURE {
        s += &format!(" + work{k}(s + i)");
    }
    s += ";\n    }\n    result = s;\n    for (;;) {}\n}\n";
    s
}

fn banked(b: &ProjectBuild) -> Vec<String> {
    let map = b.build.bank_map.as_ref().expect("banked");
    map.banks.iter().flat_map(|x| x.functions.iter().map(|f| f.0.clone())).collect()
}

/// Item 5a: `rand` and `bcd_add` (they never page nor use $C000-$FFFF)
/// no longer keep their callers in main memory; `db_begin` does; a game
/// routine marked `;@ pages none` is taken at its word, the same code
/// unmarked is not (it writes through a pointer it reads from memory).
#[test]
fn routines_that_never_page_let_their_callers_be_banked() {
    let manifest = "[compile]\norg = 0xB000\nbanks = [1]\n";
    // rand: every caller may go into the bank.
    let src = program(&|k| if k % 2 == 0 { "s += kit_rand()".into() } else { String::new() }, "");
    let b = kit_project(manifest, &[("main.c", &src)]).unwrap_or_else(|e| panic!("{e}"));
    let map = b.build.bank_map.as_ref().unwrap();
    assert!(map.kept.iter().all(|(_, w)| !w.contains("rand")), "{map}");
    assert!(banked(&b).iter().filter(|n| n.starts_with("work")).count() > 20, "{map}");
    assert!(!b.build.warnings.iter().any(|w| w.contains("calls hand-written routines")), "{:?}", b.build.warnings);
    // bcd_add the same.
    let src = program(&|k| if k % 3 == 0 { "kit_bcd_add(bcd_a, bcd_b, 2)".into() } else { String::new() }, "unsigned char bcd_a[2], bcd_b[2];");
    let b = kit_project(manifest, &[("main.c", &src)]).unwrap_or_else(|e| panic!("{e}"));
    assert!(b.build.bank_map.as_ref().unwrap().kept.is_empty(), "{}", b.build.bank_map.as_ref().unwrap());
    // db_begin pages: its callers stay.
    let src = program(&|k| if k == 5 { "kit_db_begin(); kit_db_end()".into() } else { String::new() }, "");
    let b = kit_project(manifest, &[("main.c", &src)]).unwrap_or_else(|e| panic!("{e}"));
    let map = b.build.bank_map.as_ref().unwrap();
    assert!(map.kept.iter().any(|(n, w)| n == "work5" && w.contains("db_begin")), "{map}");
    // A game routine: marked, it is believed; unmarked, its code is read.
    let asm = |mark: &str| {
        format!(
            "; poke_var: writes 0 where the pointer in `where` points.\n;@ poke_var()\n;@   clobbers AF HL\n{mark};@ var where:u16\npoke_var:\n        ld hl,(where)\n        xor a\n        ld (hl),a\n        ret\nwhere:  defw buf\nbuf:    defs 2\n"
        )
    };
    let src = program(&|k| if k % 4 == 0 { "poke_var()".into() } else { String::new() }, "#include \"asm.h\"");
    let with = |mark: &str| kit_project(&format!("sources = [\"poke.asm\"]\n{manifest}"), &[("main.c", &src), ("poke.asm", &asm(mark))]);
    let b = with(";@   pages none\n").unwrap_or_else(|e| panic!("{e}"));
    let map = b.build.bank_map.as_ref().unwrap();
    assert!(map.kept.is_empty(), "{map}");
    // (Unmarked, its callers stay in main memory, where they do not fit.)
    match with("") {
        Ok(b) => assert!(b.build.bank_map.as_ref().unwrap().kept.iter().any(|(_, w)| w.contains("hand-written poke_var"))),
        Err(e) => assert!(e.contains("(it calls hand-written poke_var, which may page $C000 or expect a bank there)"), "{e}"),
    }
}

const MANIFEST_C: &str = "name = \"banked\"\nsource = \"main.c\"\nmodel = \"128k\"\nformats = [\"tap\"]\n";

/// Item 5b: C that hand-written code calls (or that is called through a
/// pointer) and writes through a pointer it is given: banked by hand, a
/// warning; under automatic placement it stays in main memory.
#[test]
fn callbacks_using_given_pointers() {
    let src = "unsigned char cell;\n\
               void (*hook)(unsigned char *);\n\
               void mark(unsigned char *p) __bank(1) { *p = 7; }\n\
               void count(unsigned char n) __bank(1) { cell += n; }\n\
               int main(void) { hook = mark; hook(&cell); count(1); return cell; }\n";
    let b = project(MANIFEST_C, &[("main.c", src)]).unwrap_or_else(|e| panic!("{e}"));
    let w: Vec<&String> = b.build.warnings.iter().filter(|w| w.contains("uses memory through a pointer")).collect();
    assert_eq!(w.len(), 1, "{:?}", b.build.warnings);
    assert!(w[0].contains("mark (bank 1): it is called through a pointer (a callback) and uses memory through a pointer; it runs with bank 1 at $C000-$FFFF"), "{w:?}");
    // Named in hand-written code: the same; in main memory, nothing.
    let asm = "call_it:\n        ld hl,_cell\n        jp _mark\n";
    let src2 = "unsigned char cell;\nvoid mark(unsigned char *p) __bank(1) { *p = 7; }\nint main(void) { return cell; }\n";
    let b = project(&format!("{MANIFEST_C}sources = [\"cb.asm\"]\n"), &[("main.c", src2), ("cb.asm", asm)]).unwrap_or_else(|e| panic!("{e}"));
    assert!(b.build.warnings.iter().any(|w| w.contains("mark (bank 1): it is called from hand-written code and uses memory through a pointer")), "{:?}", b.build.warnings);
    let b = project(&format!("{MANIFEST_C}sources = [\"cb.asm\"]\n"), &[("main.c", &src2.replace(" __bank(1)", "")), ("cb.asm", asm)]).unwrap();
    assert!(!b.build.warnings.iter().any(|w| w.contains("uses memory through a pointer")), "{:?}", b.build.warnings);
}

/// Item 5b under automatic placement: such a callback is kept in main
/// memory, with the reason in the bank map.
#[test]
fn auto_placement_keeps_callbacks_using_given_pointers() {
    let extra = "unsigned char cell;\nvoid (*hook)(unsigned char *);\n__attribute__((noinline)) void mark(unsigned char *p) { *p = 7; }\n";
    let src = program(&|k| if k == 0 { "hook = mark; hook(&cell)".into() } else { String::new() }, extra);
    let b = kit_project("[compile]\norg = 0xB000\nbanks = [1]\n", &[("main.c", &src)]).unwrap_or_else(|e| panic!("{e}"));
    let map = b.build.bank_map.as_ref().expect("banked");
    assert!(
        map.kept.iter().any(|(n, w)| n == "mark" && w.starts_with("it is called through a pointer (a callback) and uses memory through a pointer")),
        "{map}"
    );
    assert!(banked(&b).iter().filter(|n| n.starts_with("work")).count() > 20, "{map}");
}

/// Item 5c: a banked function returning a pointer into its bank's data
/// to main memory: a warning; the same call from its own bank: none.
#[test]
fn banked_pointer_returned_to_main_memory() {
    let src = "const unsigned char tbl[4] __bank(1) = {1, 2, 3, 4};\n\
               const unsigned char *get(unsigned char i) __bank(1) { return &tbl[i]; }\n\
               unsigned char use(void) __bank(1) { return *get(2); }\n\
               int main(void) { const unsigned char *p = get(1); return use() + (p != 0); }\n";
    let b = project(MANIFEST_C, &[("main.c", src)]).unwrap_or_else(|e| panic!("{e}"));
    let w: Vec<&String> = b.build.warnings.iter().filter(|w| w.contains("returns a pointer")).collect();
    assert_eq!(w.len(), 1, "{:?}", b.build.warnings);
    assert!(w[0].contains("get (bank 1) returns a pointer into tbl (bank 1) to main, outside bank 1"), "{w:?}");
    let only_bank = src.replace("const unsigned char *p = get(1); return use() + (p != 0);", "return use();");
    let b = project(MANIFEST_C, &[("main.c", &only_bank)]).unwrap_or_else(|e| panic!("{e}"));
    assert!(!b.build.warnings.iter().any(|w| w.contains("returns a pointer")), "{:?}", b.build.warnings);
}

const STACK_ARGS_DBG: &str = "unsigned result;
unsigned char done;
unsigned g5(unsigned char a, unsigned b, unsigned char c, unsigned d, unsigned char e) __bank(3)
{
    unsigned r = a * 3 + b * 5;
    return r + c * 7 + (d ^ e);
}
volatile unsigned char vin = 1;
int main(void) {
    result = g5(11, 2222, 33, 4444, 54 + vin);
    done = 0xA5;
    return 0;
}
";

/// Item 5d: the debugger's view of a banked function with stack
/// arguments (2 bytes further up, past the trampoline's return entry):
/// its parameters read right, and the call stack steps over the far
/// return entry to main at the call's line.
#[test]
fn debugger_sees_banked_stack_arguments() {
    use zx::{Machine, Model, Options as ZxOptions, Tape128Mode};
    use zxc_debug::{Addr, Regs};
    for opt in ["[compile]\nopt = \"debug\"\n", ""] {
        let b = project(&format!("{MANIFEST_C}{opt}"), &[("main.c", STACK_ARGS_DBG)]).unwrap_or_else(|e| panic!("{e}"));
        let d = &b.build.debug;
        let bps: Vec<u16> = d.breakpoints("main.c", 5).iter().map(|a| a.addr).collect();
        assert!(!bps.is_empty() && bps.iter().all(|&a| a >= 0xC000), "{opt}: {bps:04X?}");
        let mut m = Machine::new(Model::Spectrum128k);
        m.set_options(ZxOptions { tape_fast_load: true, tape_sound: false, tape_128_mode: Tape128Mode::Auto, ..Default::default() });
        m.load_file("banked.tap", b.output.file("banked.tap").unwrap()).unwrap();
        let mut hit = false;
        for _ in 0..40_000_000u32 {
            m.step_instruction();
            if bps.contains(&m.cpu().pc) && m.peek(0xC000) == 0x5A && m.peek(0xC001) == 3 {
                hit = true;
                break;
            }
        }
        assert!(hit, "{opt}: g5 not reached");
        let c = m.cpu();
        let regs = Regs { af: c.af, bc: c.bc, de: c.de, hl: c.hl, ix: c.ix, iy: c.iy, sp: c.sp, pc: c.pc };
        let mem = |a: u16| m.peek(a);
        let frames = d.unwind(&regs, &mem);
        let names: Vec<&str> = frames.iter().filter_map(|f| f.function.as_deref()).collect();
        assert_eq!(names, ["g5", "main"], "{opt}");
        assert_eq!(frames[1].line, 10, "{opt}: the return address in main maps to the call's line");
        for (name, want) in [("a", 11u16), ("b", 2222), ("c", 33), ("d", 4444), ("e", 55)] {
            let v = d.variable_at(name, Addr::flat(regs.pc)).unwrap_or_else(|| panic!("{opt}: no {name}"));
            match d.read_variable(v, &regs, &mem) {
                Some(x) => assert_eq!(u16::from_le_bytes([x[0], *x.get(1).unwrap_or(&0)]), want, "{opt}: {name}"),
                // (Release: a parameter in a register may be gone; never a wrong value.)
                None => assert!(opt.is_empty(), "{opt}: {name} unknown"),
            }
        }
    }
}

/// Item 5e: the bank map's contention hint: hot banked code (called in a
/// loop or through a pointer, and what it calls) in bank 1 (contended on the 128K/+2), with
/// the uncontended banks' room; none for code called once, nor for hot
/// code in bank 4.
#[test]
fn bank_map_hints_at_contended_hot_code() {
    let src = |hot: u8| {
        format!(
            "unsigned char t;\n\
             __attribute__((noinline)) void inner(void) __bank({hot}) {{ t += 3; }}\n\
             void step(void) __bank({hot}) {{ t++; inner(); }}\n\
             void once(void) __bank(3) {{ t = 1; }}\n\
             int main(void) {{ once(); for (unsigned char i = 0; i < 10; i++) step(); return t; }}\n"
        )
    };
    let b = project(MANIFEST_C, &[("main.c", &src(1))]).unwrap_or_else(|e| panic!("{e}"));
    let map = b.build.bank_map.as_ref().unwrap();
    let h = map.contention_hint().unwrap_or_else(|| panic!("no hint\n{map}"));
    assert!(h.contains("is in a bank the 128K and +2 contend"), "{h}");
    assert!(h.contains("bank 1: inner, step (") || h.contains("bank 1: step, inner ("), "{h}");
    assert!(!h.contains("once") && !h.contains("bank 3:"), "{h}");
    assert!(h.contains("Not contended there: bank 4 unused by compiled code (16382 bytes), bank 6 unused by compiled code (16382 bytes) (it all fits in bank 4)"), "{h}");
    assert!(map.to_string().contains(&h), "{map}");
    let b = project(MANIFEST_C, &[("main.c", &src(4))]).unwrap_or_else(|e| panic!("{e}"));
    let map = b.build.bank_map.as_ref().unwrap();
    assert_eq!(map.contention_hint(), None, "{map}");
}
