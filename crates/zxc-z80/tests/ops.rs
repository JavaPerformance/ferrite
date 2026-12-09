//! Every operation at every width, with variable and constant operands,
//! compiled, run on the Z80 core and compared with the IR's reference
//! semantics. Both frame kinds (static and IX).

mod common;

use common::{Machine, Rng, samples};
use zxc_ir::{BinOp, CmpOp, Ty, eval_bin, eval_cmp};

const BINS: [BinOp; 13] = [
    BinOp::Add,
    BinOp::Sub,
    BinOp::Mul,
    BinOp::UDiv,
    BinOp::SDiv,
    BinOp::URem,
    BinOp::SRem,
    BinOp::And,
    BinOp::Or,
    BinOp::Xor,
    BinOp::Shl,
    BinOp::LShr,
    BinOp::AShr,
];

const CMPS: [CmpOp; 10] =
    [CmpOp::Eq, CmpOp::Ne, CmpOp::Ult, CmpOp::Ule, CmpOp::Ugt, CmpOp::Uge, CmpOp::Slt, CmpOp::Sle, CmpOp::Sgt, CmpOp::Sge];

const TYS: [Ty; 3] = [Ty::I8, Ty::I16, Ty::I32];

fn consts(t: Ty) -> Vec<u64> {
    let m = t.mask();
    vec![0, 1, 2, 3, 5, 7, 8, 10, 16, 100, 255, m, m - 1, m >> 1, (m >> 1) + 1, 0x1234 & m, 31, 33]
}

/// One function per (op, type) with variable operands, plus constant
/// right operands; compares through `ret` and through a branch.
fn module(t: Ty, bins: &[BinOp], cmps: &[CmpOp]) -> String {
    let mut s = String::new();
    {
        let tn = t.name();
        for &o in bins {
            let on = o.name();
            s += &format!("func @{on}_{tn}({tn}, {tn}) -> {tn} {{\nb0(%0: {tn}, %1: {tn}):\n  %2 = {on} {tn} %0, %1\n  ret %2\n}}\n");
            for (k, c) in consts(t).into_iter().enumerate() {
                s += &format!(
                    "func @{on}_{tn}_k{k}({tn}) -> {tn} {{\nb0(%0: {tn}):\n  %1 = const {tn} {c}\n  %2 = {on} {tn} %0, %1\n  ret %2\n}}\n"
                );
            }
        }
        for &o in cmps {
            let on = o.name();
            // Value result.
            s += &format!(
                "func @{on}_{tn}({tn}, {tn}) -> i8 {{\nb0(%0: {tn}, %1: {tn}):\n  %2 = cmp {on} %0, %1\n  %3 = zext i8 %2\n  ret %3\n}}\n"
            );
            // Branch on it.
            s += &format!(
                "func @{on}_{tn}_br({tn}, {tn}) -> i8 {{\nb0(%0: {tn}, %1: {tn}):\n  %2 = cmp {on} %0, %1\n  condbr %2, b1, b2\nb1:\n  %3 = const i8 1\n  ret %3\nb2:\n  %4 = const i8 0\n  ret %4\n}}\n"
            );
            for (k, c) in consts(t).into_iter().enumerate() {
                s += &format!(
                    "func @{on}_{tn}_k{k}({tn}) -> i8 {{\nb0(%0: {tn}):\n  %1 = const {tn} {c}\n  %2 = cmp {on} %0, %1\n  condbr %2, b1, b2\nb1:\n  %3 = const i8 1\n  ret %3\nb2:\n  %4 = const i8 0\n  ret %4\n}}\n"
                );
                s += &format!(
                    "func @{on}_{tn}_kl{k}({tn}) -> i8 {{\nb0(%0: {tn}):\n  %1 = const {tn} {c}\n  %2 = cmp {on} %1, %0\n  %3 = zext i8 %2\n  ret %3\n}}\n"
                );
            }
        }
    }
    s
}

static CHECKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn run_all(ix: bool) {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut fails = Vec::new();
    for t in TYS {
        for (bins, cmps) in [(&BINS[..7], &[][..]), (&BINS[7..], &[][..]), (&[][..], &CMPS[..5]), (&[][..], &CMPS[5..])] {
            run_group(ix, t, bins, cmps, &mut rng, &mut fails);
        }
    }
    let n = CHECKS.load(std::sync::atomic::Ordering::Relaxed);
    println!("ix={ix}: {n} checks");
    assert!(n > 10_000);
    assert!(fails.is_empty(), "{} failures (ix={ix}), first:\n{}", fails.len(), fails[..fails.len().min(30)].join("\n"));
}

fn run_group(ix: bool, t: Ty, bins: &[BinOp], cmps: &[CmpOp], rng: &mut Rng, fails: &mut Vec<String>) {
    let text = module(t, bins, cmps);
    let m = zxc_ir::parse::module(&text).unwrap_or_else(|e| panic!("{e}"));
    zxc_ir::verify::module(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let o = zxc_z80::Options { ix_frames: ix, ..Default::default() };
    let mut mc = Machine::new(&m, &o);
    {
        let tn = t.name();
        let xs = samples(t, rng, 12);
        let ys = samples(t, rng, 6);
        for &o in bins {
            let name = format!("{}_{tn}", o.name());
            for &x in &xs {
                for &y in &ys {
                    let want = eval_bin(o, t, x, y);
                    let (got, _) = mc.call(&m, &name, &[x, y]);
                    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if got != Some(want) {
                        fails.push(format!("{name}({x:#x}, {y:#x}) = {got:x?}, want {want:#x}"));
                    }
                }
            }
            for (k, c) in consts(t).into_iter().enumerate() {
                let name = format!("{}_{tn}_k{k}", o.name());
                for &x in &xs {
                    let want = eval_bin(o, t, x, c);
                    let (got, _) = mc.call(&m, &name, &[x]);
                    if got != Some(want) {
                        fails.push(format!("{name}({x:#x}) [k={c:#x}] = {got:x?}, want {want:#x}"));
                    }
                }
            }
        }
        for &o in cmps {
            for &x in &xs {
                for &y in xs.iter().chain(&ys) {
                    let want = eval_cmp(o, t, x, y) as u64;
                    for name in [format!("{}_{tn}", o.name()), format!("{}_{tn}_br", o.name())] {
                        let (got, _) = mc.call(&m, &name, &[x, y]);
                        if got != Some(want) {
                            fails.push(format!("{name}({x:#x}, {y:#x}) = {got:x?}, want {want}"));
                        }
                    }
                }
                for (k, c) in consts(t).into_iter().enumerate() {
                    let name = format!("{}_{tn}_k{k}", o.name());
                    let want = eval_cmp(o, t, x, c) as u64;
                    let (got, _) = mc.call(&m, &name, &[x]);
                    if got != Some(want) {
                        fails.push(format!("{name}({x:#x}) [k={c:#x}] = {got:x?}, want {want}"));
                    }
                    let name = format!("{}_{tn}_kl{k}", o.name());
                    let want = eval_cmp(o, t, c, x) as u64;
                    let (got, _) = mc.call(&m, &name, &[x]);
                    if got != Some(want) {
                        fails.push(format!("{name}({x:#x}) [k={c:#x} on the left] = {got:x?}, want {want}"));
                    }
                }
            }
        }
    }
}

#[test]
fn ops_static_frames() {
    run_all(false);
}

#[test]
fn ops_ix_frames() {
    run_all(true);
}

/// A right shift alone rounds odd negative dividends down. Both the
/// sign correction and the low byte's incoming carry matter on the Z80.
#[test]
fn signed_halves_round_toward_zero_and_keep_live_dividends() {
    for (ty, width) in [(Ty::I8, 8u32), (Ty::I16, 16u32)] {
        let text = format!("func @half({ty}) -> {ty} {{\nb0(%0: {ty}):\n  %1 = const {ty} 2\n  %2 = sdiv {ty} %0, %1\n  ret %2\n}}\n\nfunc @keep({ty}) -> {ty} {{\nb0(%0: {ty}):\n  %1 = const {ty} 2\n  %2 = sdiv {ty} %0, %1\n  %3 = xor {ty} %2, %0\n  ret %3\n}}\n", ty = ty.name());
        let m = zxc_ir::parse::module(&text).unwrap();
        let mut opts = zxc_z80::Options::default();
        opts.next.signed_half = true;
        let mut mc = Machine::new(&m, &opts);
        assert!(!mc.out.runtime.contains("__zxc_sdiv16"));
        let mask = (1u64 << width) - 1;
        for bits in 0..=mask {
            let signed = ((bits as i32) << (32 - width)) >> (32 - width);
            let wanted = ((signed / 2) as u64) & mask;
            assert_eq!(mc.call(&m, "half", &[bits]).0, Some(wanted), "signed {width}-bit {signed}");
            if width == 8 || bits & 255 <= 1 || bits & 255 >= 254 {
                assert_eq!(mc.call(&m, "keep", &[bits]).0, Some(wanted ^ bits), "live {width}-bit {signed}");
            }
        }
        opts.next.signed_half = false;
        let mut baseline = Machine::new(&m, &opts);
        assert!(baseline.out.runtime.contains("__zxc_sdiv16"));
        for bits in [0, 1, 2, 3, mask / 2, mask / 2 + 1, mask - 2, mask] {
            assert_eq!(baseline.call(&m, "half", &[bits]).0, mc.call(&m, "half", &[bits]).0);
        }
    }
}
