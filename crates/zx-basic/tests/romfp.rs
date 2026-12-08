//! The 5-byte arithmetic, PRINT-FP and DEC-TO-FP against the real ROM
//! routines run on the Z80 core.
#[path = "common/oracle.rs"]
#[allow(dead_code)]
mod oracle;

use zx_basic::romfp::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn rand_fp(r: &mut Rng) -> Fp {
    match r.below(6) {
        0 => small_int(r.below(131071) as i32 - 65535),
        1 => small_int(r.below(21) as i32 - 10),
        2 | 3 => {
            let e = if r.below(2) == 0 { (0x70 + r.below(0x30)) as u8 } else { (1 + r.below(255)) as u8 };
            let m = r.next() as u32;
            [e, (m >> 24) as u8, (m >> 16) as u8, (m >> 8) as u8, m as u8]
        }
        4 => {
            let v = (r.below(2_000_000) as f64 - 1_000_000.0) / [1.0, 10.0, 100.0, 1000.0, 7.0][r.below(5) as usize];
            from_f64(v).unwrap()
        }
        _ => {
            let e = (0x80 + r.below(0x20)) as u8;
            let m = (r.next() as u32) & 0xFFFF_0000;
            [e, (m >> 24) as u8, (m >> 16) as u8, (m >> 8) as u8, m as u8]
        }
    }
}

fn code(e: FpError) -> u8 {
    match e {
        FpError::Overflow => 5,
        FpError::Invalid => 9,
        FpError::Range => 10,
    }
}

#[test]
fn binary_ops_match_rom() {
    let mut o = oracle::Oracle::new();
    let mut r = Rng(0x1234_5678_9abc_def1);
    for lit in [0x0Fu8, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E] {
        let n = if lit == 0x06 { 300 } else { 1500 };
        for _ in 0..n {
            let x = rand_fp(&mut r);
            let y = if r.below(5) == 0 { x } else { rand_fp(&mut r) };
            let want = o.calc(&[x, y], &[lit]).map(|s| s[0]);
            let got = binop(lit, x, y).map_err(code);
            assert_eq!(want, got, "literal {lit:02X} on {x:02X?} {y:02X?}");
        }
    }
}

#[test]
fn functions_match_rom() {
    let mut o = oracle::Oracle::new();
    let mut r = Rng(0x0bad_cafe_1234_5678);
    for lit in [0x27u8, 0x3A, 0x1B, 0x2A, 0x29, 0x1F, 0x20, 0x21, 0x24, 0x22, 0x23, 0x25, 0x26, 0x28, 0x3D, 0x30] {
        for _ in 0..300 {
            let mut x = rand_fp(&mut r);
            if matches!(lit, 0x22 | 0x23) && r.below(2) == 0 {
                x = from_f64((r.below(2001) as f64 - 1000.0) / 1000.0).unwrap();
            }
            if lit == 0x26 && r.below(2) == 0 {
                x = from_f64((r.below(2001) as f64 - 1000.0) / 10.0).unwrap();
            }
            let want = o.calc(&[x], &[lit]).map(|s| s[0]);
            let mut c = Calc::new();
            c.push(x);
            let got = c.op_lit(lit).map(|_| c.pop()).map_err(code);
            assert_eq!(want, got, "literal {lit:02X} on {x:02X?}");
        }
    }
}

#[test]
fn print_fp_matches_rom() {
    let mut o = oracle::Oracle::new();
    let mut r = Rng(42);
    let mut samples = Vec::new();
    for k in -45..45 {
        samples.push(from_f64(10f64.powi(k)).unwrap_or(ZERO));
        samples.push(from_f64(-1.5 * 10f64.powi(k)).unwrap_or(ZERO));
    }
    for _ in 0..3000 {
        samples.push(rand_fp(&mut r));
    }
    for x in samples {
        let want = o.print_fp(x).unwrap();
        assert_eq!(String::from_utf8_lossy(&want), String::from_utf8_lossy(&print_fp(x)), "{x:02X?}");
    }
}

#[test]
fn dec_to_fp_matches_rom() {
    let mut o = oracle::Oracle::new();
    let mut r = Rng(7);
    let mut texts: Vec<String> = ["0", "1", ".5", "0.1", "3.14159265", "1E10", "1e-5", "65535", "65536", "1.5E+3", "2.E3", "1E38", "1E-38"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    for _ in 0..1500 {
        let a = r.below(100000);
        let b = r.below(100000);
        let e = r.below(70) as i64 - 35;
        texts.push(match r.below(4) {
            0 => format!("{a}"),
            1 => format!("{a}.{b}"),
            2 => format!("{a}.{b}E{e}"),
            _ => format!(".{b}e{e}"),
        });
    }
    for t in texts {
        let want = o.dec_to_fp(t.as_bytes());
        let got = dec_to_fp(t.as_bytes(), false).map_err(code);
        assert_eq!(want, got, "{t}");
    }
}
