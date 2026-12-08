//! A constant BEEP calls the ROM's BEEPER with the parameters the
//! compiler worked out (`zx_romfp::beep`, no calculator at run time): the
//! same DE and HL as the ROM's BEEP command gives BEEPER for the same
//! values at run time, over the range of pitches and durations; a zero
//! duration makes no sound.

use zxc::run::Session;
use zxc::{Options, SourceFile};

const BEEPER: u16 = 0x03B5;

/// DE and HL at each call of BEEPER (each skipped: a RET at once).
fn beeper_calls(src: &str) -> Vec<(u16, u16)> {
    let b = zxc::build_basic(&[SourceFile::new("beep.bas", src)], &[], &|_, _| None, &Options::default())
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let mut s = Session::new(&b, None, true);
    let mut out = Vec::new();
    while !s.done() && s.steps < 20_000_000 {
        s.step();
        if s.pc() == BEEPER {
            let (de, hl, sp) = {
                let c = s.machine.cpu();
                (c.de, c.hl, c.sp)
            };
            out.push((de, hl));
            let ret = s.machine.peek(sp) as u16 | (s.machine.peek(sp.wrapping_add(1)) as u16) << 8;
            let c = s.machine.cpu_mut();
            c.sp = sp.wrapping_add(2);
            c.pc = ret;
        }
    }
    assert!(s.done(), "the program did not return");
    out
}

#[test]
fn constant_beeps_match_the_roms_beep() {
    let cases = [(1, -60), (1, -37), (2, -1), (1, 0), (3, 7), (1, 30), (2, 45), (1, 69), (0, 12)];
    let mut constant = String::new();
    let mut variable = String::from("DIM d AS UByte\nDIM p AS Byte\n");
    for (d, p) in cases {
        constant.push_str(&format!("BEEP {d}, {p}\n"));
        variable.push_str(&format!("d = {d}: p = {p}: BEEP d, p\n"));
    }
    // Fractions (constant only: the run-time BEEP takes integers here).
    constant.push_str("BEEP 0.01, 30\nBEEP 0.25, 12.5\n");
    let a = beeper_calls(&constant);
    let b = beeper_calls(&variable);
    assert_eq!(a.len(), cases.len() - 1 + 2, "BEEP 0 makes no sound: {a:?}");
    assert_eq!(a[..b.len()], b[..], "constant vs ROM BEEP");
    let fp = |x: f64| zx_romfp::from_f64(x).unwrap();
    assert_eq!(a[a.len() - 2], (14, 265));
    assert_eq!(Some(a[a.len() - 1]), zx_romfp::beep(fp(0.25), fp(12.5)).unwrap());
}
