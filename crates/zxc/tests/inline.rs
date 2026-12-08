//! The inliner's promises about what stays (M7): an empty function that
//! stays in the program keeps its calls, so a test harness or a
//! breakpoint can stop at it (Kit's `finished()` sentinel). BASIC's
//! `SUB f / END SUB` is not literally empty until simplified.

use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};

fn release() -> Options {
    Options { profile: Profile::Release, ..Options::default() }
}

/// Runs until the program reaches `stop` or ends; whether it got there.
fn reaches(b: &Build, stop: &str) -> bool {
    let at = b.symbol(stop).unwrap_or_else(|| panic!("no symbol {stop}"));
    let mut s = Session::new(b, None, false);
    for _ in 0..200_000 {
        if s.pc() == at {
            return true;
        }
        if s.done() {
            return false;
        }
        s.step();
    }
    false
}

#[test]
fn empty_basic_sub_keeps_its_call() {
    let src = "DIM a AS UByte\nSUB finished\nEND SUB\n\na = 3\nfinished()\nDO\nLOOP\n";
    let b = zxc::build_basic(&[SourceFile::new("prog.bas", src)], &[], &|_, _| None, &release())
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(reaches(&b, "_finished"), "the call of the empty SUB was removed:\n{}", b.asm);
}

#[test]
fn empty_c_function_keeps_its_call_unless_static() {
    let src = "volatile unsigned char a;\nvoid finished(void) {}\nstatic void gone(void) {}\n\
               int main(void) { a = 3; gone(); finished(); for (;;) {} }\n";
    let b = zxc::build_c(&[SourceFile::new("prog.c", src)], &[], &|_, _| None, &release()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(reaches(&b, "_finished"), "the call of the empty function was removed:\n{}", b.asm);
    // A file-local one may go: nothing outside can stop at it.
    assert!(b.symbol("_gone").is_none(), "the static empty function stayed:\n{}", b.asm);
}

/// `noinline` (M7.1): C `__attribute__((noinline))` (GCC's spelling, on
/// the prototype or the definition) and zxc's `__noinline`, BASIC
/// `#pragma zxc_noinline` before a SUB or FUNCTION: the function keeps
/// its calls; without it, the same function called once is inlined.
#[test]
fn noinline_keeps_the_call() {
    let run = |b: &Build| zxc::run::run(b, 1_000_000).bc;
    let c = |attr: &str| {
        format!(
            "{attr}\nstatic unsigned char add1(unsigned char x) {{ return x + 1; }}\n\
             volatile unsigned char a = 41;\nint main(void) {{ return add1(a); }}\n"
        )
    };
    for (attr, kept) in [
        ("", false),
        ("static unsigned char add1(unsigned char x) __attribute__((noinline));", true),
        ("static __attribute__((__noinline__)) unsigned char add1(unsigned char x);", true),
        ("static __noinline unsigned char add1(unsigned char x);", true),
    ] {
        let b = zxc::build_c(&[SourceFile::new("prog.c", &c(attr))], &[], &|_, _| None, &release()).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(b.symbol("_add1").is_some(), kept, "{attr}:\n{}", b.asm);
        assert_eq!(b.asm.contains("call _add1") || b.asm.contains("jp _add1"), kept, "{attr}:\n{}", b.asm);
        assert_eq!(run(&b), 42, "{attr}");
    }
    // On the definition itself, after the declarator.
    let src = "unsigned char add1(unsigned char x) __noinline { return x + 1; }\n\
               volatile unsigned char a = 41;\nint main(void) { return add1(a) + add1(a); }\n";
    let b = zxc::build_c(&[SourceFile::new("prog.c", src)], &[], &|_, _| None, &release()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(b.asm.contains("call _add1"), "{}", b.asm);
    assert_eq!(run(&b), 84);
    let e = zxc::build_c(&[SourceFile::new("prog.c", "__noinline int x;\nint main(void) { return x; }\n")], &[], &|_, _| None, &release()).err().expect("built");
    assert!(e.join("\n").contains("noinline is for functions"), "{e:?}");
    // BASIC.
    for (pragma, kept) in [("", false), ("#pragma zxc_noinline\n", true)] {
        let src = format!("DIM a AS UByte = 41\n{pragma}FUNCTION add1(x AS UByte) AS UByte\n    RETURN x + 1\nEND FUNCTION\nPOKE 30000, add1(a)\n");
        let b = zxc::build_basic(&[SourceFile::new("prog.bas", &src)], &[], &|_, _| None, &release()).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(b.asm.contains("call _add1"), kept, "{pragma}:\n{}", b.asm);
        assert!(b.warnings.is_empty(), "{:?}", b.warnings);
    }
}
