//! The Kit's maths module (games/kit/maths.asm) against Rust models:
//! every input of the one-byte and two-byte routines, 100,000 random
//! inputs (plus edge cases) for the wider ones. Exact results, or within
//! the error the routine's comment states. The T-states of every call
//! are collected and must lie within the routine's `;@ cost`.
//!
//! Calls run on a flat, uncontended Z80 (ferrite_games::kit_support), split
//! over 8 threads.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::sync::OnceLock;

use ferrite_games::kit_support::{self, Cpu, Rng};

const PROGRAM: &str = "
        org $8000
MX_QSQ  equ $C000
MX_SIN  equ $C400
        include \"maths.asm\"
";

/// The program with the tables built (mx_init run once).
fn cpu() -> Cpu {
    static C: OnceLock<Cpu> = OnceLock::new();
    C.get_or_init(|| {
        let mut c = Cpu::new(&kit_support::assemble(PROGRAM));
        let t = c.call_sym("mx_init");
        eprintln!("mx_init: {t} T");
        c
    })
    .clone()
}

/// The declared cost range of a routine (from its contract).
fn cost(name: &str) -> (u64, u64) {
    static C: OnceLock<BTreeMap<String, (u64, u64)>> = OnceLock::new();
    let all = C.get_or_init(|| {
        let text = std::fs::read_to_string(ferrite_games::games_dir().join("kit/maths.asm")).unwrap();
        let d = zxc_contract::parse_source(&text);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        d.contracts.iter().filter_map(|c| c.cost.as_ref().map(|k| (c.name.clone(), (k.min as u64, k.max as u64)))).collect()
    });
    all[name]
}

/// Run `n` cases of `routine`: `setup` sets the registers for case i,
/// `check` returns an error for a wrong result. Asserts the results and
/// that the T-states stay within the contract; returns (min, max) T.
fn sweep(
    routine: &str,
    n: u32,
    setup: impl Fn(&mut Cpu, u32) + Sync,
    check: impl Fn(&Cpu, u32) -> Result<(), String> + Sync,
) -> (u64, u64) {
    let c = cpu();
    let at = c.sym(routine);
    let parts = kit_support::parallel(&c, n, |c, range| {
        let (mut lo, mut hi) = (u64::MAX, 0);
        let mut errs = Vec::new();
        for i in range {
            setup(c, i);
            let t = c.call(at);
            lo = lo.min(t);
            hi = hi.max(t);
            if let Err(e) = check(c, i)
                && errs.len() < 5
            {
                errs.push(e);
            }
        }
        (lo, hi, errs)
    });
    let lo = parts.iter().map(|p| p.0).min().unwrap();
    let hi = parts.iter().map(|p| p.1).max().unwrap();
    let errs: Vec<String> = parts.into_iter().flat_map(|p| p.2).collect();
    assert!(errs.is_empty(), "{routine}: {}", errs.join("\n"));
    let (cmin, cmax) = cost(routine);
    eprintln!("{routine:<14} {n:>7} cases  {lo:>5}..{hi:<5} T  (contract {cmin}..{cmax})");
    if lo < cmin || hi > cmax {
        BAD.lock().unwrap().push(format!("{routine}: measured {lo}..{hi} T, contract {cmin}..{cmax}"));
    }
    (lo, hi)
}

/// Costs outside a contract (all sweeps of a test run first).
static BAD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn costs_hold() {
    let bad = std::mem::take(&mut *BAD.lock().unwrap());
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

fn hl(c: &Cpu) -> u16 {
    c.cpu.hl
}

fn random(n: u32, seed: u64) -> Vec<u64> {
    let mut r = Rng(seed);
    (0..n).map(|_| r.next_u64()).collect()
}

#[test]
fn multiply_bytes() {
    sweep(
        "mx_mul8s",
        65536,
        |c, i| {
            c.set_a(i as u8);
            c.cpu.de = (i >> 8) as u16 | 0x5A00;
        },
        |c, i| {
            let want = (i as u8 as i8 as i16) * ((i >> 8) as u8 as i8 as i16);
            let ok = hl(c) == want as u16 && c.cpu.ix == 0;
            if ok { Ok(()) } else { Err(format!("{} * {}: {:04X}", i as u8 as i8, (i >> 8) as u8 as i8, hl(c))) }
        },
    );
    sweep(
        "mx_mul8u",
        65536,
        |c, i| {
            c.set_a(i as u8);
            c.cpu.de = (i >> 8) as u16;
        },
        |c, i| {
            let want = (i & 255) * (i >> 8);
            if hl(c) as u32 == want { Ok(()) } else { Err(format!("{} * {}: {}", i & 255, i >> 8, hl(c))) }
        },
    );
    costs_hold();
}

#[test]
fn multiply_words() {
    let r = random(100_000, 1);
    let edge = [0u16, 1, 2, 0x7F, 0x80, 0xFF, 0x100, 0x7FFF, 0x8000, 0x8001, 0xFFFF];
    let word = |i: u32, k: u32| -> u16 {
        let n = edge.len() as u32;
        if i < n * n { edge[(if k == 0 { i % n } else { i / n }) as usize] } else { (r[i as usize % r.len()] >> (16 * k)) as u16 }
    };
    let n = 100_000;
    sweep(
        "mx_mul16x8u",
        n,
        |c, i| {
            c.cpu.bc = word(i, 0);
            c.set_a(word(i, 1) as u8);
        },
        |c, i| {
            let want = word(i, 0) as u32 * (word(i, 1) & 255) as u32;
            let got = (c.a() as u32) << 16 | hl(c) as u32;
            if got == want && c.cpu.bc == word(i, 0) { Ok(()) } else { Err(format!("{:04X} * {:02X}: {got:06X}", word(i, 0), word(i, 1) as u8)) }
        },
    );
    sweep(
        "mx_mul16",
        n,
        |c, i| {
            c.cpu.hl = word(i, 0);
            c.cpu.de = word(i, 1);
        },
        |c, i| {
            let want = word(i, 0) as u32 * word(i, 1) as u32;
            let got = (c.cpu.de as u32) << 16 | hl(c) as u32;
            if got == want { Ok(()) } else { Err(format!("{:04X} * {:04X}: {got:08X}", word(i, 0), word(i, 1))) }
        },
    );
    sweep(
        "mx_mulfx",
        n,
        |c, i| {
            c.cpu.hl = word(i, 0);
            c.cpu.de = word(i, 1);
        },
        |c, i| {
            let want = ((word(i, 0) as i16 as i32 * word(i, 1) as i16 as i32) >> 8) as u16;
            if hl(c) == want { Ok(()) } else { Err(format!("{} * {} / 256: {}", word(i, 0) as i16, word(i, 1) as i16, hl(c) as i16)) }
        },
    );
    sweep(
        "mx_mul16s8",
        n,
        |c, i| {
            c.cpu.hl = word(i, 0);
            c.cpu.de = word(i, 1) & 255;
        },
        |c, i| {
            let want = ((word(i, 0) as i16 as i32 * word(i, 1) as u8 as i8 as i32) >> 7) as u16;
            if hl(c) == want && c.cpu.de as u8 == word(i, 1) as u8 {
                Ok(())
            } else {
                Err(format!("{} * {} / 128: {}", word(i, 0) as i16, word(i, 1) as u8 as i8, hl(c) as i16))
            }
        },
    );
    costs_hold();
}

#[test]
fn divide() {
    // Every dividend by every divisor would be 16.7 million calls: every
    // dividend by 12 divisors, every divisor by 256 dividends, 100,000
    // random pairs.
    let ds = [1u8, 2, 3, 7, 10, 16, 100, 127, 128, 129, 200, 255];
    let r = random(100_000, 2);
    let pair = |i: u32| -> (u16, u8) {
        let a = 65536 * ds.len() as u32;
        if i < a {
            ((i % 65536) as u16, ds[(i / 65536) as usize])
        } else if i < a + 65536 {
            let j = i - a;
            ((j >> 8).wrapping_mul(257) as u16, (j as u8).max(1))
        } else {
            let v = r[(i - a - 65536) as usize];
            (v as u16, (v >> 16) as u8 | 1)
        }
    };
    let n = 65536 * ds.len() as u32 + 65536 + 100_000;
    sweep(
        "mx_div16_8",
        n,
        |c, i| {
            let (h, e) = pair(i);
            c.cpu.hl = h;
            c.cpu.de = e as u16 | 0x3300;
        },
        |c, i| {
            let (h, e) = pair(i);
            let ok = hl(c) == h / e as u16 && c.a() as u16 == h % e as u16 && c.cpu.de == e as u16 | 0x3300;
            if ok { Ok(()) } else { Err(format!("{h} / {e}: {} r {}", hl(c), c.a())) }
        },
    );
    let w = random(100_000, 3);
    let word2 = |i: u32| -> (u16, u16) {
        let v = w[i as usize];
        let shift = (v >> 40) as u32 % 16; // divisors of every size
        ((v >> 8) as u16, ((v as u16) >> shift).max(1))
    };
    sweep(
        "mx_div16",
        100_000,
        |c, i| {
            let (n, d) = word2(i);
            c.cpu.hl = n;
            c.cpu.de = d;
        },
        |c, i| {
            let (n, d) = word2(i);
            if hl(c) == n / d && c.cpu.de == n % d { Ok(()) } else { Err(format!("{n} / {d}: {} r {}", hl(c), c.cpu.de)) }
        },
    );
    let quad = |i: u32| -> (u32, u16) {
        let v = w[i as usize];
        let n = (v >> 3) as u32 >> ((v >> 50) as u32 % 32);
        let d = ((v >> 35) as u16 >> ((v >> 55) as u32 % 16)).max(1);
        (n, d)
    };
    sweep(
        "mx_div32_16",
        100_000,
        |c, i| {
            let (n, d) = quad(i);
            c.cpu.de = (n >> 16) as u16;
            c.cpu.hl = n as u16;
            c.cpu.bc = d;
        },
        |c, i| {
            let (n, d) = quad(i);
            let q = (c.cpu.de as u32) << 16 | hl(c) as u32;
            if q == n / d as u32 && c.cpu.bc as u32 == n % d as u32 { Ok(()) } else { Err(format!("{n} / {d}: {q} r {}", c.cpu.bc)) }
        },
    );
    costs_hold();
}

#[test]
fn square_root() {
    sweep(
        "mx_sqrt16",
        65536,
        |c, i| c.cpu.hl = i as u16,
        |c, i| {
            let want = (i as f64).sqrt().floor() as u8;
            if c.a() == want { Ok(()) } else { Err(format!("sqrt {i}: {}", c.a())) }
        },
    );
    // 32 bits: 100,000 random, every square and its neighbours at the
    // edges, the extremes.
    let r = random(100_000, 3);
    let mut edge: Vec<u32> = vec![0, 1, 2, 3, 4, 0xFFFF, 0x10000, 0xFFFF_FFFF, 0xFFFE_0001, 0xFFFE_0000, 0x4000_0000, 0x3FFF_FFFF];
    for k in [1u32, 255, 256, 257, 4095, 4096, 46340, 46341, 65534, 65535] {
        let q = k * k;
        edge.extend([q.wrapping_sub(1), q, q.wrapping_add(1)]);
    }
    let n = |i: u32| if (i as usize) < edge.len() { edge[i as usize] } else { (r[i as usize % r.len()] >> 16) as u32 >> (i % 17) };
    sweep(
        "mx_sqrt32",
        100_000 + edge.len() as u32,
        |c, i| {
            let v = n(i);
            c.cpu.de = (v >> 16) as u16;
            c.cpu.hl = v as u16;
            c.cpu.ix = 0x1234;
        },
        |c, i| {
            let v = n(i) as u64;
            let want = (v as f64).sqrt() as u64;
            let want = (want.saturating_sub(2)..=want + 2).filter(|q| q * q <= v).max().unwrap();
            if hl(c) as u64 == want && c.cpu.ix == 0x1234 { Ok(()) } else { Err(format!("sqrt32 {v}: {} (IX {:04X})", hl(c), c.cpu.ix)) }
        },
    );
    costs_hold();
}

/// mx_recip's model: the 8 bits after z's leading 1 pick
/// round(2^31 / (32832 + 128 k)); the shift is 31 minus the places z
/// moved.
fn recip(z: u16) -> (u16, u8) {
    let s = z.leading_zeros();
    let k = ((z as u32) << s >> 7) & 255;
    let m = 32832 + 128 * k;
    ((((1u64 << 31) + m as u64 / 2) / m as u64) as u16, 31 - s as u8)
}

#[test]
fn reciprocal() {
    let worst = std::sync::Mutex::new(0f64);
    sweep(
        "mx_recip",
        65535,
        |c, i| c.cpu.hl = i as u16 + 1,
        |c, i| {
            let z = i as u16 + 1;
            let (r, a) = recip(z);
            let rel = (hl(c) as f64 / (1u64 << c.a()) as f64) * z as f64 - 1.0;
            let mut w = worst.lock().unwrap();
            *w = w.max(rel.abs());
            if hl(c) == r && c.a() == a && hl(c) >= 32768 && rel.abs() <= 1.0 / 512.0 {
                Ok(())
            } else {
                Err(format!("1/{z}: {:04X} >> {} (model {r:04X} >> {a}, error {rel:.5})", hl(c), c.a()))
            }
        },
    );
    eprintln!("mx_recip: worst relative error {:.6} (2^-9 = {:.6})", worst.lock().unwrap(), 1.0 / 512.0);
    costs_hold();
}

/// The fx14 sine table as mx_init builds it: the rounded quarter wave,
/// mirrored.
fn sin14(a: u8) -> i16 {
    let q = |k: u32| (16384.0 * (2.0 * PI * k as f64 / 256.0).sin()).round() as i16;
    match a {
        0..=64 => q(a as u32),
        65..=128 => q(128 - a as u32),
        129..=192 => -q(a as u32 - 128),
        _ => -q(256 - a as u32),
    }
}

fn sin8(a: u8) -> i8 {
    let s = sin14(a) as i32;
    let m = ((s.abs() + 64) >> 7).min(127);
    (if s < 0 { -m } else { m }) as i8
}

#[test]
fn sine_and_cosine() {
    for a in 0..=255u8 {
        let e = (sin14(a) as f64 - 16384.0 * (2.0 * PI * a as f64 / 256.0).sin()).abs();
        assert!(e <= 0.5, "fx14 table at {a}: {e}");
        let e = (sin8(a) as f64 - 128.0 * (2.0 * PI * a as f64 / 256.0).sin()).abs();
        assert!(e <= 1.0, "s0.7 at {a}: {e}");
    }
    let byte = |c: &mut Cpu, i: u32| c.set_a(i as u8);
    sweep("mx_sin", 256, byte, |c, i| if c.a() as i8 == sin8(i as u8) { Ok(()) } else { Err(format!("sin {i}: {}", c.a() as i8)) });
    sweep("mx_cos", 256, byte, |c, i| {
        if c.a() as i8 == sin8((i as u8).wrapping_add(64)) { Ok(()) } else { Err(format!("cos {i}: {}", c.a() as i8)) }
    });
    sweep("mx_sin14", 256, byte, |c, i| if hl(c) as i16 == sin14(i as u8) { Ok(()) } else { Err(format!("sin14 {i}: {}", hl(c) as i16)) });
    sweep("mx_cos14", 256, byte, |c, i| {
        if hl(c) as i16 == sin14((i as u8).wrapping_add(64)) { Ok(()) } else { Err(format!("cos14 {i}: {}", hl(c) as i16)) }
    });
    // The interpolated sine: the model exactly, and within 2 of the
    // true value (the table's rounding, the chord, the result's rounding).
    let model = |a: u16| -> i16 {
        let s0 = sin14((a >> 8) as u8) as i32;
        let s1 = sin14(((a >> 8) as u8).wrapping_add(1)) as i32;
        let d = s1 - s0;
        let q = (d.abs() * (a & 255) as i32 + 128) >> 8;
        (s0 + if d < 0 { -q } else { q }) as i16
    };
    let worst = std::sync::Mutex::new(0f64);
    for (name, off) in [("mx_sin16", 0u16), ("mx_cos16", 16384)] {
        sweep(
            name,
            65536,
            |c, i| c.cpu.hl = i as u16,
            |c, i| {
                let a = (i as u16).wrapping_add(off);
                let e = (hl(c) as i16 as f64 - 16384.0 * (2.0 * PI * a as f64 / 65536.0).sin()).abs();
                let mut w = worst.lock().unwrap();
                *w = w.max(e);
                if hl(c) as i16 == model(a) && e <= 2.0 { Ok(()) } else { Err(format!("{name} {i}: {} (error {e:.2})", hl(c) as i16)) }
            },
        );
    }
    eprintln!("mx_sin16: worst error {:.3} (of 16384)", worst.lock().unwrap());
    costs_hold();
}

/// Angle difference, in units of 1/256 turn, on the circle.
fn ang_err(got: u8, exact: f64) -> f64 {
    let d = (got as f64 - exact).rem_euclid(256.0);
    d.min(256.0 - d)
}

fn exact_angle(dx: f64, dy: f64) -> f64 {
    (dy.atan2(dx) * 128.0 / PI).rem_euclid(256.0)
}

#[test]
fn angles_and_lengths() {
    let worst = std::sync::Mutex::new(0f64);
    sweep(
        "mx_atan2",
        65536,
        |c, i| {
            c.set_a(i as u8);
            c.cpu.de = (i >> 8) as u16 | 0x7700;
        },
        |c, i| {
            let (dx, dy) = (i as u8 as i8 as f64, (i >> 8) as u8 as i8 as f64);
            if c.cpu.de != (i >> 8) as u16 | 0x7700 {
                return Err(format!("atan2 {dx} {dy}: DE changed"));
            }
            if dx == 0.0 && dy == 0.0 {
                return if c.a() == 0 { Ok(()) } else { Err(format!("atan2 0 0: {}", c.a())) };
            }
            let e = ang_err(c.a(), exact_angle(dx, dy));
            let mut w = worst.lock().unwrap();
            *w = w.max(e);
            if e < 1.0 { Ok(()) } else { Err(format!("atan2 {dx} {dy}: {} (exact {:.2})", c.a(), exact_angle(dx, dy))) }
        },
    );
    eprintln!("mx_atan2: worst error {:.3} (of 256 per turn)", worst.lock().unwrap());
    // The octant helper: every (x, y) pair of bytes.
    let worst = std::sync::Mutex::new(0f64);
    sweep(
        "mx_atan_oct",
        65536,
        |c, i| c.cpu.bc = i as u16,
        |c, i| {
            let (x, y) = ((i >> 8) as f64, (i & 0xFF) as f64);
            if x == 0.0 && y == 0.0 {
                return if c.a() == 0 { Ok(()) } else { Err(format!("atan_oct 0 0: {}", c.a())) };
            }
            let e = ang_err(c.a(), exact_angle(x, y));
            let mut w = worst.lock().unwrap();
            *w = w.max(e);
            if e < 1.0 && c.a() <= 64 { Ok(()) } else { Err(format!("atan_oct {x} {y}: {} (exact {:.2})", c.a(), exact_angle(x, y))) }
        },
    );
    eprintln!("mx_atan_oct: worst error {:.3}", worst.lock().unwrap());
    let r = random(100_000, 4);
    let vec16 = |i: u32| -> (i16, i16) {
        let v = r[i as usize];
        let s = (v >> 60) as u32; // components of every size
        ((v as i16) >> s, ((v >> 16) as i16) >> ((v >> 56) as u32 % 16))
    };
    let worst = std::sync::Mutex::new(0f64);
    sweep(
        "mx_atan2_16",
        100_000,
        |c, i| {
            let (x, y) = vec16(i);
            c.cpu.hl = x as u16;
            c.cpu.de = y as u16;
        },
        |c, i| {
            let (x, y) = vec16(i);
            if c.cpu.de != y as u16 {
                return Err(format!("atan2_16 {x} {y}: DE changed"));
            }
            if x == 0 && y == 0 {
                return if c.a() == 0 { Ok(()) } else { Err(format!("atan2_16 0 0: {}", c.a())) };
            }
            let e = ang_err(c.a(), exact_angle(x as f64, y as f64));
            let mut w = worst.lock().unwrap();
            *w = w.max(e);
            if e < 1.0 { Ok(()) } else { Err(format!("atan2_16 {x} {y}: {} (exact {:.2})", c.a(), exact_angle(x as f64, y as f64))) }
        },
    );
    eprintln!("mx_atan2_16: worst error {:.3}", worst.lock().unwrap());
    let est = |a: u32, b: u32| {
        let (mx, mn) = (a.max(b), a.min(b));
        mx + (mn >> 2) + (mn >> 3)
    };
    sweep(
        "mx_dist",
        65536,
        |c, i| {
            c.set_a(i as u8);
            c.cpu.de = (i >> 8) as u16;
        },
        |c, i| {
            let (dx, dy) = ((i as u8 as i8 as i32).unsigned_abs(), ((i >> 8) as u8 as i8 as i32).unsigned_abs());
            if c.a() as u32 == est(dx, dy) { Ok(()) } else { Err(format!("dist {dx} {dy}: {}", c.a())) }
        },
    );
    sweep(
        "mx_dist16",
        100_000,
        |c, i| {
            let (x, y) = vec16(i);
            c.cpu.hl = x as u16;
            c.cpu.de = y as u16;
        },
        |c, i| {
            let (x, y) = vec16(i);
            let want = est((x as i32).unsigned_abs(), (y as i32).unsigned_abs());
            if hl(c) as u32 == want { Ok(()) } else { Err(format!("dist16 {x} {y}: {}", hl(c))) }
        },
    );
    // The stated accuracy of max + 3/8 min.
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for a in 0..=128u32 {
        for b in 1..=128u32 {
            let r = est(a, b) as f64 / ((a * a + b * b) as f64).sqrt();
            if a.max(b) >= 16 {
                lo = lo.min(r);
                hi = hi.max(r);
            }
        }
    }
    eprintln!("mx_dist: {:.1} % .. {:+.1} % for lengths of 16 and more", (lo - 1.0) * 100.0, (hi - 1.0) * 100.0);
    costs_hold();
}

/// MX_TRIG 0 leaves the trig routines and their table out.
#[test]
fn without_trig() {
    let a = kit_support::assemble("        org $8000\nMX_QSQ equ $C000\nMX_SIN equ $C400\nMX_TRIG equ 0\n        include \"maths.asm\"\n");
    assert!(a.symbol("mx_sin").is_none() && a.symbol("mx_mul8s").is_some());
    let mut c = Cpu::new(&a);
    let t = c.call_sym("mx_init");
    eprintln!("mx_init without trig: {t} T");
    c.set_a(-5i8 as u8);
    c.cpu.de = 7;
    c.call_sym("mx_mul8s");
    assert_eq!(c.cpu.hl as i16, -35);
    costs_hold();
}
