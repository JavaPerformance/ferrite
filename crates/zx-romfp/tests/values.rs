//! Known values that need no emulator (the bit-for-bit comparison with the
//! ROM running on the Z80 core is `crates/zx-basic/tests/romfp.rs`).

use zx_romfp::*;

#[test]
fn small_integers_round_trip() {
    for v in [-65535, -32768, -1, 0, 1, 255, 256, 32767, 65535] {
        let f = small_int(v);
        assert_eq!(f[0], 0, "{v} is in small form");
        assert_eq!(to_f64(f), v as f64);
        assert_eq!(from_f64(v as f64).unwrap(), f);
    }
}

#[test]
fn arithmetic_on_known_values() {
    let n = |x: f64| from_f64(x).unwrap();
    assert_eq!(add(small_int(2), small_int(3)).unwrap(), small_int(5));
    assert_eq!(sub(small_int(2), small_int(3)).unwrap(), small_int(-1));
    assert_eq!(mul(small_int(-7), small_int(6)).unwrap(), small_int(-42));
    assert_eq!(to_f64(div(n(1.0), n(4.0)).unwrap()), 0.25);
    assert_eq!(to_f64(add(n(1.5), n(2.25)).unwrap()), 3.75);
    assert_eq!(div(n(1.0), ZERO), Err(FpError::Overflow));
    assert_eq!(to_f64(negate(n(2.5))), -2.5);
}

#[test]
fn print_and_parse_like_the_rom() {
    let text = |x: Fp| String::from_utf8(print_fp(x)).unwrap();
    assert_eq!(text(small_int(-42)), "-42");
    assert_eq!(text(from_f64(0.5).unwrap()), "0.5");
    let (pi, len) = dec_to_fp(b"3.14159265", false).unwrap();
    assert_eq!(len, 10);
    assert_eq!(text(pi), "3.1415926"); // the ROM rounds DEC-TO-FP of 8 digits down here
    let (third, _) = dec_to_fp(b"0.1", false).unwrap();
    assert_eq!(text(third), "0.1");
}
