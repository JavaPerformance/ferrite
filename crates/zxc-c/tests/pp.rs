//! The preprocessor on its own.
use zxc_c::pp::{Pp, spell};

fn pp_with(src: &str, files: &[(&str, &str)]) -> (String, Vec<String>) {
    let owned: Vec<(String, String)> = files.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let include = move |p: &str, _sys: bool| owned.iter().find(|f| f.0 == p).map(|f| f.1.clone());
    let builtin = |n: &str| zxc_c::headers::get(n);
    let mut pp = Pp::new(&include, &builtin);
    pp.run_file("main.c", src);
    let errs = pp.errors.iter().map(|d| d.to_string()).collect();
    (spell(&pp.out), errs)
}

fn pp(src: &str) -> String {
    let (s, e) = pp_with(src, &[]);
    assert!(e.is_empty(), "{e:?}");
    s
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn object_and_function_macros() {
    assert_eq!(norm(&pp("#define N 10\nint a[N];")), "int a[10];");
    assert_eq!(norm(&pp("#define MAX(a,b) ((a)>(b)?(a):(b))\nx = MAX(1, y+2);")), "x = ((1)>(y+2)?(1):(y+2));");
    assert_eq!(norm(&pp("#define S(x) #x\nS(a + \"b\")")), r#""a + \"b\"""#);
    assert_eq!(norm(&pp("#define C(a,b) a##b\nC(x, 1) C(, y) C(1,)")), "x1 y 1");
    assert_eq!(norm(&pp("#define V(...) f(0, __VA_ARGS__)\nV(1, 2)")), "f(0, 1, 2)");
    assert_eq!(norm(&pp("#define F(x) x\nF(F)(2)")), "F(2)");
    // Recursion stops (hide sets).
    assert_eq!(norm(&pp("#define f(x) x + f(x)\nf(1)")), "1 + f(1)");
    assert_eq!(norm(&pp("#define a b\n#define b a\na b")), "a b");
    // A function-like macro without ( is just a name.
    assert_eq!(norm(&pp("#define g(x) x\nint g;")), "int g;");
    assert_eq!(norm(&pp("#define N 1\n#undef N\nN")), "N");
    // Classic C99 example (6.10.3.5).
    let src = "#define x 3\n#define f(a) f(x * (a))\n#undef x\n#define x 2\n#define g f\n#define z z[0]\n#define h g(~\n#define m(a) a(w)\n#define w 0,1\n#define t(a) a\n#define p() int\n#define q(x) x\n#define r(x,y) x ## y\n#define str(x) # x\nf(y+1) + f(f(z)) % t(t(g)(0) + t)(1);\ng(x+(3,4)-w) | h 5) & m\n(f)^m(m);\np() i[q()] = { q(1), r(2,3), r(4,), r(,5), r(,) };\n";
    assert_eq!(
        norm(&pp(src)),
        norm("f(2 * (y+1)) + f(2 * (f(2 * (z[0])))) % f(2 * (0)) + t(1); f(2 * (2+(3,4)-0,1)) | f(2 * (~ 5)) & f(2 * (0,1))^m(0,1); int i[] = { 1, 23, 4, 5, };")
    );
}

#[test]
fn conditionals() {
    assert_eq!(norm(&pp("#if 1 + 2 * 3 == 7\na\n#else\nb\n#endif")), "a");
    assert_eq!(norm(&pp("#define X\n#ifdef X\na\n#endif\n#ifndef X\nb\n#endif")), "a");
    assert_eq!(norm(&pp("#if defined(Y) || defined X\na\n#elif 0\nb\n#elif 1\nc\n#else\nd\n#endif")), "c");
    assert_eq!(norm(&pp("#if -1 < 0u\na\n#else\nb\n#endif")), "b"); // unsigned arithmetic in #if
    assert_eq!(norm(&pp("#if 0\n#if garbage (\n#endif\n#else\nok\n#endif")), "ok");
    assert_eq!(norm(&pp("#if __ZXC__ && __Z80__ && __SIZEOF_INT__ == 2\nyes\n#endif")), "yes");
    assert_eq!(norm(&pp("#if UNDEFINED_NAME\nno\n#else\nyes\n#endif")), "yes");
    assert_eq!(norm(&pp("#if 0x10 == 16 && 010 == 8 && '\\n' == 10\nyes\n#endif")), "yes");
}

#[test]
fn include_line_file() {
    let (s, e) = pp_with("#include \"a.h\"\n#include <stdint.h>\nA uint8_t", &[("a.h", "#pragma once\n#define A 1\n"), ("x", "")]);
    assert!(e.is_empty(), "{e:?}");
    assert!(s.ends_with("1 uint8_t"), "{s}");
    let (s, e) = pp_with("#include \"inc/b.h\"\n", &[("inc/b.h", "#include \"c.h\"\n"), ("inc/c.h", "found")]);
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(norm(&s), "found");
    assert_eq!(norm(&pp("__LINE__\n\n__LINE__ __FILE__")), "1 3 \"main.c\"");
    assert_eq!(norm(&pp("#line 100\n__LINE__")), "100");
    let (_, e) = pp_with("#include \"missing.h\"\n", &[]);
    assert!(e[0].starts_with("main.c:1:"), "{e:?}");
    let (_, e) = pp_with("#define f(a, b) a\nf(1)\n#error boom\n", &[]);
    assert_eq!(e.len(), 2, "{e:?}");
    assert!(e[1].contains("boom"), "{e:?}");
}

#[test]
fn comments_and_splices() {
    assert_eq!(norm(&pp("a /* x\n y */ b // c\nd\\\ne")), "a b de");
    assert_eq!(norm(&pp("#define L(x) x \\\n + 1\nL(2)")), "2 + 1");
}

#[test]
fn pragmas() {
    let include = |_: &str, _: bool| None;
    let builtin = |n: &str| zxc_c::headers::get(n);
    let mut pp = Pp::new(&include, &builtin);
    pp.run_file("p.c", "#pragma once\n#pragma something odd\nx\n");
    assert!(pp.errors.is_empty());
    assert_eq!(pp.warnings.len(), 1, "{:?}", pp.warnings);
    assert_eq!(pp.warnings[0].to_string(), "p.c:2:2: warning: unknown #pragma 'something odd' ignored");
}
