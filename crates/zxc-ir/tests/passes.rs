//! Each pass: IR in, IR out, verified; the interpreter gives the same
//! results before and after on many inputs; debugify finds no dropped
//! locations.

use zxc_ir::interp;
use zxc_ir::parse::module as parse;
use zxc_ir::passes::{self, debugify, mem2reg, simplify};
use zxc_ir::*;

/// sum of i*k for i in 0..n, with locals in slots as a frontend emits them.
const LOOP: &str = r#"file 0 "t.c" c
type 0 {"kind":"int","name":"int","size":2,"signed":true}
global @last: size 2 align 1 sym "_last" = zero
func @f(i16, i16) -> i16 @0:1:1 {
  slot $0 size 2 align 1 "n"
  slot $1 size 2 align 1 "k"
  slot $2 size 2 align 1 "i"
  slot $3 size 2 align 1 "s"
  var !0 "i" type 0 scope 0 line 2
  var !1 "s" type 0 scope 0 line 2
b0(%0: i16, %1: i16):
  %2 = slotaddr $0 @0:1:1
  store %2, %0 @0:1:1
  %3 = slotaddr $1 @0:1:1
  store %3, %1 @0:1:1
  %4 = slotaddr $2 @0:2:3
  dbg.declare !0, $2 @0:2:3
  %5 = slotaddr $3 @0:2:3
  dbg.declare !1, $3 @0:2:3
  stmt @0:3:3
  %6 = const i16 0 @0:3:9
  store %5, %6 @0:3:3
  store %4, %6 @0:3:3
  br b1 @0:4:3
b1:
  stmt @0:4:3
  %7 = load i16 %4 @0:4:10
  %8 = load i16 %2 @0:4:14
  %9 = cmp slt %7, %8 @0:4:12
  condbr %9, b2, b3 @0:4:3
b2:
  stmt @0:5:5
  %10 = load i16 %5 @0:5:9
  %11 = load i16 %4 @0:5:13
  %12 = load i16 %3 @0:5:17
  %13 = mul i16 %11, %12 @0:5:15
  %14 = add i16 %10, %13 @0:5:11
  store %5, %14 @0:5:5
  %15 = const i16 1 @0:4:20
  %16 = add i16 %11, %15 @0:4:20
  store %4, %16 @0:4:20
  %17 = const i16 0 @0:5:5
  %18 = cmp ne %17, %17 @0:5:5
  condbr %18, b4, b1 @0:5:5
b4:
  br b1 @0:5:5
b3:
  stmt @0:7:3
  %19 = load i16 %5 @0:7:10
  %20 = addr @last @0:7:3
  store %20, %19 @0:7:3
  ret %19 @0:7:3
}
"#;

fn results(m: &Module, args: &[(u64, u64)]) -> Vec<(Option<u64>, Vec<u8>)> {
    args.iter()
        .map(|&(a, b)| {
            let (r, it) = interp::run(m, "f", &[a, b]).unwrap();
            (r, it.global_bytes("last").unwrap().to_vec())
        })
        .collect()
}

fn inputs() -> Vec<(u64, u64)> {
    let mut v = vec![(0, 0), (1, 1), (10, 3), (0xFFFF, 7), (300, 0x7FFF)];
    let mut x: u64 = 0x1234_5678;
    for _ in 0..40 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.push((x % 200, (x >> 20) & 0xFFFF));
    }
    v
}

#[test]
fn mem2reg_then_simplify_keeps_results() {
    let m0 = parse(LOOP).unwrap();
    verify::module(&m0).unwrap();
    let want = results(&m0, &inputs());
    assert_eq!(want[2].0, Some(135)); // 3 * (0+..+9)

    let mut m = m0.clone();
    let n = mem2reg::run(&mut m.functions[0]);
    assert_eq!(n, 4);
    verify::module(&m).unwrap_or_else(|e| panic!("{e:?}\n{}", print::module(&m)));
    assert_eq!(results(&m, &inputs()), want);
    let f = &m.functions[0];
    assert!(f.blocks.iter().flat_map(|b| &b.insts).all(|i| !matches!(i.op, Op::Load(..) | Op::DbgDeclare(..))));
    // The loop header got parameters for i and s (and the others stay).
    assert!(f.blocks[1].params.len() >= 2);
    // Variables are followed through dbg.value.
    assert!(f.blocks.iter().flat_map(|b| &b.insts).any(|i| matches!(i.op, Op::DbgValue(VarId(0), DbgVal::Value(_)))));

    simplify::run(&mut m.functions[0]);
    verify::module(&m).unwrap_or_else(|e| panic!("{e:?}\n{}", print::module(&m)));
    assert_eq!(results(&m, &inputs()), want);
    let text = print::module(&m);
    assert!(!text.contains("cmp ne"), "constant compare folded:\n{text}");
    // Text round trip after the passes.
    assert_eq!(print::module(&parse(&text).unwrap()), text);
}

#[test]
fn debugify_is_clean_through_the_pipeline() {
    let mut m = parse(LOOP).unwrap();
    debugify::attach(&mut m);
    verify::module(&m).unwrap();
    passes::run(&mut m, &passes::Options::default());
    verify::module(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let errs = debugify::check(&m);
    assert!(errs.is_empty(), "{errs:?}\n{}", print::module(&m));
}

#[test]
fn folding_and_cfg_cleanup() {
    let src = r#"func @f(i16, i16) -> i16 {
b0(%0: i16, %1: i16):
  %2 = const i16 6
  %3 = const i16 7
  %4 = mul i16 %2, %3
  %5 = const i16 0
  %6 = add i16 %0, %5
  %7 = cmp eq %4, %4
  condbr %7, b1(%6), b2
b1(%8: i16):
  br b3(%8, %4)
b2:
  br b3(%1, %1)
b3(%9: i16, %10: i16):
  %11 = add i16 %9, %10
  ret %11
}
"#;
    let mut m = parse(src).unwrap();
    simplify::run(&mut m.functions[0]);
    verify::module(&m).unwrap();
    let text = print::module(&m);
    assert_eq!(m.functions[0].blocks.len(), 1, "{text}");
    assert!(text.contains("const i16 42"), "{text}");
    assert_eq!(interp::run(&m, "f", &[5, 9]).unwrap().0, Some(47));
}

/// Jump threading (M7): `a < b && b < 100` as a truth value that is then
/// tested (an inlined `int overlap(...)`): the edges passing 1 and 0 go to
/// the test's targets. Not when the value is also used after the test.
#[test]
fn threading_through_a_tested_truth_value() {
    let src = |tail: &str| {
        format!(
            "func @f(i16, i16) -> i16 {{
b0(%0: i16, %1: i16):
  %2 = cmp slt %0, %1
  condbr %2, b1, b2
b1:
  %3 = const i16 100
  %4 = cmp slt %1, %3
  condbr %4, b3, b2
b3:
  %5 = const i16 1
  br b4(%5)
b2:
  %6 = const i16 0
  br b4(%6)
b4(%7: i16):
  %8 = const i16 0
  %9 = cmp ne %7, %8
  condbr %9, b5, b6
b5:
{tail}
b6:
  ret %1
}}
"
        )
    };
    let cases = [(1, 2), (2, 1), (5, 99), (5, 100), (0xFFFF, 3), (7, 7)];
    for (tail, threads) in [("  ret %0", true), ("  %10 = add i16 %0, %7\n  ret %10", false)] {
        let m0 = parse(&src(tail)).unwrap();
        let want: Vec<_> = cases.iter().map(|&(a, b)| interp::run(&m0, "f", &[a, b]).unwrap().0).collect();
        let mut m = m0.clone();
        simplify::run(&mut m.functions[0]);
        verify::module(&m).unwrap_or_else(|e| panic!("{e:?}\n{}", print::module(&m)));
        let text = print::module(&m);
        assert_eq!(!text.contains("cmp ne"), threads, "{text}");
        let got: Vec<_> = cases.iter().map(|&(a, b)| interp::run(&m, "f", &[a, b]).unwrap().0).collect();
        assert_eq!(got, want, "{text}");
    }
}
