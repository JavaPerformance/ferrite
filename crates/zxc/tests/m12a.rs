//! M12a: the runtime linked by routine (`rt-strip`) and compiled
//! functions nothing references left out of release builds (`dead-fns`):
//! what goes, what stays, both profiles, the debugger's view of the
//! runtime, and the switches.

mod common;

use common::*;
use zxc::{Options, Profile, SourceFile};

fn build_with(name: &str, text: &str, o: &Options) -> zxc::Build {
    zxc::build_c(&[SourceFile::new(name, text)], &[], &|_, _| None, o).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

#[test]
fn one_divide_links_one_divide() {
    let src = "unsigned v = 1000;\nint main(void) { return v / 7; }\n";
    for p in [Profile::Debug, Profile::Release] {
        let b = build("d.c", src, p).unwrap();
        assert_eq!(run_machine(&b, 1_000_000).unwrap(), 142, "{p:?}");
        assert!(b.symbol("__zxc_udiv16").is_some(), "{p:?}");
        for gone in ["__zxc_sdiv16", "__zxc_udiv32", "__zxc_sdiv32", "__zxc_neg32", "__zxc_l"] {
            assert!(b.symbol(gone).is_none(), "{p:?}: {gone} linked");
        }
        // The listing says what was left out; the scratch module is not
        // linked at all.
        assert!(b.asm.contains("; (unused) __zxc_sdiv32:") && b.asm.contains("; runtime: scratch (nothing used)"), "{}", b.asm);
        // The debugger: the routine linked is a function (skipped when
        // stepping) with lines in div.asm; the others are not there.
        let f = b.debug.function("__zxc_udiv16").expect("udiv16 in the debug info");
        assert!(f.skip);
        assert!(b.debug.function("__zxc_sdiv32").is_none());
        let div = b.debug.files.iter().position(|f| f.path == "zxc-rt/div.asm").expect("div.asm") as u32;
        assert!(b.debug.lines.iter().any(|l| l.file == div && l.start.addr == f.entry.addr));
        // Switched off: the whole module, as before.
        let o = Options { profile: p, opt: zxc::Opt::all().without("rt-strip"), ..Default::default() };
        let b0 = build_with("d.c", src, &o);
        assert!(b0.symbol("__zxc_sdiv32").is_some() && b0.symbol("__zxc_l").is_some());
        assert!(b0.image().iter().map(|(_, x)| x.len()).sum::<usize>() > b.image().iter().map(|(_, x)| x.len()).sum::<usize>() + 200);
    }
}

#[test]
fn routines_reached_through_the_runtime_stay() {
    // 32-bit signed division reaches the unsigned one and negation;
    // malloc's checked mode reaches the report (conditional assembly).
    let src = "#include <stdlib.h>\nlong a = -100000; long b = 7;\nint main(void) { char *p = malloc(10); p[3] = 4; long q = a / b; free(p); return (int)(q / 1000) + p[3]; }\n";
    for checks in [false, true] {
        for p in [Profile::Debug, Profile::Release] {
            let o = Options { profile: p, checks, ..Default::default() };
            let b = build_with("m.c", src, &o);
            assert_eq!(run_machine(&b, 2_000_000).unwrap() as i16, -14 + 4, "{p:?} checks {checks}");
            assert!(b.symbol("__zxc_udiv32").is_some() && b.symbol("__zxc_neg32").is_some(), "{p:?}");
            assert!(b.symbol("__zxc_udiv16").is_none() && b.symbol("__zxc_realloc").is_none(), "{p:?}");
            // (named in heap.asm's `IF __ZXC_CHECKS`: both branches'
            // names count, so it stays either way)
            assert!(b.symbol("__zxc_report").is_some(), "{p:?} checks {checks}");
        }
    }
}

const FNS: &str = "\
int twice(int x) { return x + x; }
int unused(int x) { return x * 3; }
int cb(int x) { return x + 1; }
int (*const table[1])(int) = { cb };
int named(void) { return 5; }
__attribute__((used)) int kept(int x) { return x - 1; }
int main(void) { return twice(4) + table[0](1); }
";

#[test]
fn unreferenced_functions_go_from_release_builds() {
    let asm = SourceFile::new("x.asm", ";@ use_named()\nuse_named:\n        jp _named\n");
    let b = zxc::build_c(&[SourceFile::new("f.c", FNS)], std::slice::from_ref(&asm), &|_, _| None, &opts(Profile::Release)).unwrap();
    assert_eq!(run_machine(&b, 1_000_000).unwrap(), 10);
    // twice is inlined and unused never called: gone. cb is in a table,
    // named is named by assembler, kept is `used`.
    for (f, there) in [("_twice", false), ("_unused", false), ("_cb", true), ("_named", true), ("_kept", true), ("_main", true)] {
        assert_eq!(b.symbol(f).is_some(), there, "release: {f}");
    }
    // Debug builds keep every function; so does `dead-fns` off.
    let d = zxc::build_c(&[SourceFile::new("f.c", FNS)], std::slice::from_ref(&asm), &|_, _| None, &opts(Profile::Debug)).unwrap();
    let o = Options { opt: zxc::Opt::all().without("dead-fns"), ..opts(Profile::Release) };
    let r0 = zxc::build_c(&[SourceFile::new("f.c", FNS)], std::slice::from_ref(&asm), &|_, _| None, &o).unwrap();
    for b in [&d, &r0] {
        assert_eq!(run_machine(b, 1_000_000).unwrap(), 10);
        for f in ["_twice", "_unused", "_cb", "_named", "_kept"] {
            assert!(b.symbol(f).is_some(), "{f}");
        }
    }
}

#[test]
fn basic_subs_and_zxc_used() {
    let src = "SUB never(k AS UBYTE)\n    POKE 30000, k\nEND SUB\n#pragma zxc_used\nSUB wanted(k AS UBYTE)\n    POKE 30001, k\nEND SUB\nFUNCTION one() AS UBYTE\n    RETURN 1\nEND FUNCTION\nPOKE 30002, one()\n";
    let o = Options { profile: Profile::Release, ..Default::default() };
    let b = zxc::build_basic(&[SourceFile::new("p.bas", src)], &[], &|_, _| None, &o).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let names: Vec<String> = b.module.functions.iter().map(|f| f.name.to_ascii_lowercase()).collect();
    assert!(!names.iter().any(|n| n.contains("never")), "{names:?}");
    assert!(names.iter().any(|n| n.contains("wanted")), "{names:?}");
    assert!(b.module.functions.iter().any(|f| f.attrs.used));
}
