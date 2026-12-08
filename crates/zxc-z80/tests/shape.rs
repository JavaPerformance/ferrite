//! The shape of generated code for small functions (regression guard for
//! code quality), and the line/debug records.

use zxc_ir::parse::module as parse;

fn asm(src: &str, o: &zxc_z80::Options) -> String {
    let m = parse(src).unwrap_or_else(|e| panic!("{e}"));
    zxc_ir::verify::module(&m).unwrap();
    let out = zxc_z80::compile(&m, o).unwrap();
    out.code.iter().map(|l| l.text()).collect::<Vec<_>>().join("\n")
}

#[test]
fn simple_shapes() {
    let o = zxc_z80::Options::default();
    let a = asm("func @add(i16, i16) -> i16 {\nb0(%0: i16, %1: i16):\n  %2 = add i16 %0, %1\n  ret %2\n}\n", &o);
    println!("{a}");
    assert_eq!(a, "_add:\n        add hl,de\n        ret");
    let a = asm("func @inc(i8) -> i8 {\nb0(%0: i8):\n  %1 = const i8 1\n  %2 = add i8 %0, %1\n  ret %2\n}\n", &o);
    assert_eq!(a, "_inc:\n        inc a\n        ret");
    // A counted loop: sum 0..n.
    let src = r#"func @sum(i16) -> i16 {
b0(%0: i16):
  %1 = const i16 0
  br b1(%1, %1)
b1(%2: i16, %3: i16):
  %4 = cmp ult %2, %0
  condbr %4, b2, b3
b2:
  %5 = add i16 %3, %2
  %6 = const i16 1
  %7 = add i16 %2, %6
  br b1(%7, %5)
b3:
  ret %3
}
"#;
    let a = asm(src, &o);
    println!("{a}");
    assert!(a.contains("jr "), "relaxed jumps:\n{a}");
}
