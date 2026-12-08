//! The ZX Spectrum ROM's 5-byte floating-point arithmetic, bit-exact.
//!
//! The Z80 parts of the ROM's calculator (addition, multiplication,
//! division, truncation, normalisation, the series generator, ...) are
//! ported instruction by instruction; the parts that the ROM itself writes
//! in calculator code (SIN, COS, INT, LN's and EXP's series, ...) are run
//! by interpreting the literal bytes straight out of the 48K ROM image.
//! The tests compare every operation with the real ROM running on the Z80
//! emulator (in `crates/zx-basic/tests/romfp.rs`).
//!
//! Split out of `zx-basic` (which re-exports it as `zx_basic::romfp`) so
//! that the Ferrite compilers and debug tools can use it without LLVM.
//!
//! Number format: `[exponent, m1, m2, m3, m4]`, value
//! `0.1m...m * 2^(exponent-128)` with the sign in bit 7 of m1 (the leading
//! 1 bit is implied); exponent 0 means a "small integer"
//! `[0, sign 00/FF, lo, hi, 0]` (two's complement when negative).

#![forbid(unsafe_code)]

pub type Fp = [u8; 5];

pub static ROM: &[u8; 16384] = include_bytes!("../../../roms/48.rom");

/// Error reports the calculator can raise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpError {
    /// 6 Number too big.
    Overflow,
    /// A Invalid argument.
    Invalid,
    /// B Integer out of range.
    Range,
}

pub type FpResult<T> = Result<T, FpError>;

pub const ZERO: Fp = [0; 5];

// ------------------------------------------------------------ conversions

/// Exact value of a 5-byte number.
pub fn to_f64(n: Fp) -> f64 {
    if n[0] == 0 {
        let v = n[2] as i32 | (n[3] as i32) << 8;
        return if n[1] == 0xFF { (v - 65536) as f64 } else { v as f64 };
    }
    let m = ((n[1] as u32 | 0x80) << 24) | (n[2] as u32) << 16 | (n[3] as u32) << 8 | n[4] as u32;
    let v = m as f64 * 2f64.powi(n[0] as i32 - 128 - 32);
    if n[1] & 0x80 != 0 { -v } else { v }
}

/// Small integer form of `v` (-65535..=65535).
pub fn small_int(v: i32) -> Fp {
    debug_assert!((-65535..=65535).contains(&v));
    if v < 0 {
        let f = (v + 65536) as u32;
        [0, 0xFF, f as u8, (f >> 8) as u8, 0]
    } else {
        [0, 0, v as u8, (v >> 8) as u8, 0]
    }
}

/// Nearest 5-byte number to `x` (integers in range in small form).
/// Values beyond the ROM's range give `Overflow`; tiny ones flush to 0.
pub fn from_f64(x: f64) -> FpResult<Fp> {
    if x == 0.0 {
        return Ok(ZERO);
    }
    if !x.is_finite() {
        return Err(FpError::Overflow);
    }
    if x.fract() == 0.0 && x.abs() <= 65535.0 {
        return Ok(small_int(x as i32));
    }
    let neg = x < 0.0;
    let a = x.abs();
    // a = m * 2^e, 0.5 <= m < 1
    let bits = a.to_bits();
    let mut e = ((bits >> 52) & 0x7FF) as i32;
    let mut frac = bits & ((1u64 << 52) - 1);
    if e == 0 {
        return Ok(ZERO); // f64 subnormal: far below the ROM's range
    }
    frac |= 1u64 << 52; // 53-bit significand, value frac * 2^(e-1075)
    e -= 1022; // a = (frac / 2^53) * 2^e
    // Round the 53-bit significand to 32 bits (nearest, ties to even).
    let shift = 21;
    let mut m = frac >> shift;
    let rem = frac & ((1u64 << shift) - 1);
    let half = 1u64 << (shift - 1);
    if rem > half || (rem == half && m & 1 == 1) {
        m += 1;
    }
    if m == 1u64 << 32 {
        m >>= 1;
        e += 1;
    }
    let exp = e + 128;
    if exp > 255 {
        return Err(FpError::Overflow);
    }
    if exp < 1 {
        return Ok(ZERO);
    }
    let m = m as u32;
    let m1 = ((m >> 24) as u8 & 0x7F) | if neg { 0x80 } else { 0 };
    Ok([exp as u8, m1, (m >> 16) as u8, (m >> 8) as u8, m as u8])
}

/// The largest magnitude the ROM can hold, (1 - 2^-32) * 2^127.
pub const MAX: f64 = 1.7014118342085131e38;

// ------------------------------------------------------------ helpers

/// INT-FETCH: sign byte and magnitude of a small integer.
fn int_fetch(n: &Fp) -> (u8, u16) {
    let c = n[1];
    let (e, carry) = {
        let a = n[2] ^ c;
        let (r, b) = a.overflowing_sub(c);
        (r, b)
    };
    let a = n[3].wrapping_add(c).wrapping_add(carry as u8) ^ c;
    (c, (a as u16) << 8 | e as u16)
}

/// INT-STORE.
fn int_store(c: u8, de: u16) -> Fp {
    let (lo, carry) = ((de as u8) ^ c).overflowing_sub(c);
    let hi = ((de >> 8) as u8).wrapping_add(c).wrapping_add(carry as u8) ^ c;
    [0, c, lo, hi, 0]
}

/// RE-STACK: small integers to full floating-point form.
pub fn re_stack(n: &mut Fp) {
    if n[0] != 0 {
        return;
    }
    let (c, de) = int_fetch(n);
    n[4] = 0;
    n[3] = 0;
    let (mut d, mut e) = ((de >> 8) as u8, de as u8);
    let mut b: u8 = 0x91;
    if d == 0 {
        if e == 0 {
            // zero: exponent 0, bytes 2 and 3 zero
            n[2] = 0;
            n[1] = 0;
            n[0] = 0;
            return;
        }
        d = e;
        e = 0;
        b = 0x89;
    }
    let mut hl = (d as u16) << 8 | e as u16;
    loop {
        b = b.wrapping_sub(1);
        let carry = hl & 0x8000 != 0;
        hl <<= 1;
        if carry {
            break;
        }
    }
    // RRC C: sign bit to carry, then RR H, RR L
    let sign = c & 1 != 0;
    let carry_l = hl & 1 != 0;
    let _ = carry_l;
    hl = (hl >> 1) | if sign { 0x8000 } else { 0 };
    n[2] = hl as u8;
    n[1] = (hl >> 8) as u8;
    n[0] = b;
}

/// TEST-ZERO: the first four bytes are zero.
#[inline]
pub fn is_zero(n: &Fp) -> bool {
    n[0] | n[1] | n[2] | n[3] == 0
}

/// Sign: negative ("less than zero" test: bit 7 of the second byte).
#[inline]
pub fn is_neg(n: &Fp) -> bool {
    n[1] & 0x80 != 0
}

// ------------------------------------------------------------ registers

/// The register file used by the ported routines. Alternate registers have
/// a trailing `x`.
#[derive(Default, Clone, Copy)]
#[allow(dead_code)]
struct Regs {
    a: u8,
    b: u8,
    c: u8,
    d: u8,
    e: u8,
    h: u8,
    l: u8,
    bx: u8,
    cx: u8,
    dx: u8,
    ex: u8,
    hx: u8,
    lx: u8,
    cf: bool,
    zf: bool,
    sf: bool,
}

impl Regs {
    /// FETCH-TWO: M1-M5 in H', B', C', C, B; N1-N5 in L', D', E', D, E.
    fn fetch_two(m: &Fp, n: &Fp) -> Regs {
        Regs {
            hx: m[0],
            bx: m[1],
            cx: m[2],
            c: m[3],
            b: m[4],
            lx: n[0],
            dx: n[1],
            ex: n[2],
            d: n[3],
            e: n[4],
            ..Default::default()
        }
    }

    fn mant(&self) -> u32 {
        (self.dx as u32) << 24 | (self.ex as u32) << 16 | (self.d as u32) << 8 | self.e as u32
    }

    fn set_mant(&mut self, m: u32) {
        self.dx = (m >> 24) as u8;
        self.ex = (m >> 16) as u8;
        self.d = (m >> 8) as u8;
        self.e = m as u8;
    }

    /// ADD-BACK: increment D'E'DE; returns the zero flag (wrapped).
    fn add_back(&mut self) -> bool {
        let m = self.mant().wrapping_add(1);
        self.set_mant(m);
        // The ROM's flag is the zero flag of the last INC it did.
        if self.e != 0 {
            return false;
        }
        if self.d != 0 {
            return false;
        }
        if self.ex != 0 {
            return false;
        }
        self.dx == 0
    }

    /// SHIFT-FP: shift L'D'E'DE right `a` places (arithmetic), adding back
    /// the last bit lost; zero if too far or if the add-back ripples.
    fn shift_fp(&mut self, a: u8) {
        if a == 0 {
            return;
        }
        if a >= 0x21 {
            self.addend_0();
            return;
        }
        let mut carry = false;
        for _ in 0..a {
            // SRA L'
            let l = self.lx;
            let c0 = l & 1 != 0;
            self.lx = (l >> 1) | (l & 0x80);
            // RR D', E', D, E
            let m = self.mant();
            let c1 = m & 1 != 0;
            let m = (m >> 1) | if c0 { 0x8000_0000 } else { 0 };
            self.set_mant(m);
            carry = c1;
        }
        if !carry {
            return;
        }
        if !self.add_back() {
            return;
        }
        self.addend_0();
    }

    /// ADDEND-0 / ZEROS-4/5 with A = 0.
    fn addend_0(&mut self) {
        self.lx = 0;
        self.set_mant(0);
    }
}

// ------------------------------------------------------------ add / sub

/// PREP-ADD: returns the exponent; the number becomes a 5-byte two's
/// complement value with a sign byte 00/FF in place of the exponent.
fn prep_add(n: &mut Fp) -> u8 {
    let a = n[0];
    n[0] = 0;
    if a == 0 {
        return 0;
    }
    let neg = n[1] & 0x80 != 0;
    n[1] |= 0x80;
    if !neg {
        return a;
    }
    let mut carry = 1u16;
    for i in (0..5).rev() {
        let v = (!n[i]) as u16 + carry;
        n[i] = v as u8;
        carry = v >> 8;
    }
    a
}

/// The ROM's addition. `x` (first) receives the result.
pub fn add(x: Fp, y: Fp) -> FpResult<Fp> {
    let mut x = x;
    let mut y = y;
    if x[0] | y[0] == 0 {
        // Both small integers: 17-bit two's complement sum.
        let vx = x[2] as u32 | (x[3] as u32) << 8;
        let vy = y[2] as u32 | (y[3] as u32) << 8;
        let s = vx + vy;
        let c1 = s > 0xFFFF;
        let hl = s as u16;
        let sum = y[1] as u16 + x[1] as u16 + c1 as u16;
        let a = sum as u8;
        // RRCA
        let carry = a & 1 != 0;
        let a = a.rotate_right(1);
        let r = a as u16 + carry as u16;
        let a2 = r as u8;
        let c2 = r > 0xFF;
        if a2 == 0 {
            let sign = if c2 { 0xFF } else { 0 };
            return Ok([0, sign, hl as u8, (hl >> 8) as u8, x[4]]);
        }
        // overflow: full addition
    }
    re_stack(&mut x);
    re_stack(&mut y);
    let ex = prep_add(&mut x);
    let ey = prep_add(&mut y);
    // HL -> larger exponent (augend), DE -> addend
    let (big, small, a, b) = if ey >= ex { (&y, &x, ey, ex) } else { (&x, &y, ex, ey) };
    let mut r = Regs::fetch_two(big, small);
    r.shift_fp(a.wrapping_sub(b));
    let mut exp = a;
    // Add: (H' B' C' C B) + (L' D' E' D E)
    let lo = ((r.c as u32) << 8 | r.b as u32) + ((r.d as u32) << 8 | r.e as u32);
    let c1 = lo > 0xFFFF;
    let hi = ((r.bx as u32) << 8 | r.cx as u32) + ((r.dx as u32) << 8 | r.ex as u32) + c1 as u32;
    let c2 = hi > 0xFFFF;
    let s = r.hx as u16 + r.lx as u16 + c2 as u16;
    let sa = s as u8;
    r.lx = sa;
    r.dx = (hi >> 8) as u8;
    r.ex = hi as u8;
    r.d = (lo >> 8) as u8;
    r.e = lo as u8;
    let shift = ((sa >> 1) ^ sa) & 1 != 0;
    if shift {
        r.shift_fp(1);
        exp = exp.wrapping_add(1);
        if exp == 0 {
            return Err(FpError::Overflow);
        }
    }
    // TEST-NEG
    let sign = r.lx & 0x80;
    let mut res = [exp, sign, 0, 0, 0];
    if sign != 0 {
        let m = r.mant();
        let nm = (!m).wrapping_add(1);
        if m == 0 {
            // carry out of the negation: 0.5 and exponent + 1
            res[0] = res[0].wrapping_add(1);
            if res[0] == 0 {
                return Err(FpError::Overflow);
            }
            r.set_mant(0x8000_0000);
        } else {
            r.set_mant(nm);
        }
    }
    r.a = 0;
    r.cf = false;
    normalise(&mut res, &mut r)?;
    Ok(res)
}

/// The ROM's subtraction x - y.
pub fn sub(x: Fp, y: Fp) -> FpResult<Fp> {
    add(x, negate(y))
}

// ------------------------------------------------------------ normalise

/// TEST-NORM .. OFLOW-CLR: `res[0]` holds the exponent, bit 7 of `res[1]`
/// the sign; D'E'DE the mantissa, A the fifth byte, CF from the caller.
fn normalise(res: &mut Fp, r: &mut Regs) -> FpResult<()> {
    if r.cf {
        // Underflow (or near underflow).
        let near = res[0] == 0;
        near_zero_or_zero(res, r, near);
        return finish(res, r);
    }
    // NORMALISE
    let mut found = false;
    for _ in 0..32 {
        if r.dx & 0x80 != 0 {
            found = true;
            break;
        }
        // RLCA; RL E; RL D; RL E'; RL D'
        let c = r.a & 0x80 != 0;
        r.a = r.a.rotate_left(1);
        let m = r.mant();
        let m = (m << 1) | c as u32;
        r.set_mant(m);
        res[0] = res[0].wrapping_sub(1);
        if res[0] == 0 {
            near_zero_or_zero(res, r, true);
            return finish(res, r);
        }
    }
    if !found {
        near_zero_or_zero(res, r, false);
        return finish(res, r);
    }
    // NORML-NOW: RLA, carry = bit 7 of A
    if r.a & 0x80 != 0 && r.add_back() {
        r.dx = 0x80;
        res[0] = res[0].wrapping_add(1);
        if res[0] == 0 {
            return Err(FpError::Overflow);
        }
    }
    finish(res, r)
}

/// NEAR-ZERO (`near` = the 2^-128 case is possible) / ZERO-RSLT.
fn near_zero_or_zero(res: &mut Fp, r: &mut Regs, near: bool) {
    let a = if near { 0x80 & r.dx } else { 0 };
    // ZEROS-4/5: L'=0, D'=A, E'=0, DE=0
    r.lx = 0;
    r.dx = a;
    r.ex = 0;
    r.d = 0;
    r.e = 0;
    let a = a.rotate_left(1);
    res[0] = a;
    if a & 1 == 0 {
        // zero: second byte zero too
        res[1] = 0;
    }
}

/// OFLOW-CLR: transfer D'E'DE to the result with the sign bit.
fn finish(res: &mut Fp, r: &Regs) -> FpResult<()> {
    let sign = res[1] & 0x80;
    res[1] = (r.dx & 0x7F) | sign;
    res[2] = r.ex;
    res[3] = r.d;
    res[4] = r.e;
    Ok(())
}

// ------------------------------------------------------------ multiply

/// HL=HL*DE: None on overflow.
fn hl_mul(hl: u16, de: u16) -> Option<u16> {
    let p = hl as u32 * de as u32;
    // The ROM detects overflow as soon as a doubling or addition carries,
    // i.e. exactly when the product exceeds 16 bits.
    if p > 0xFFFF { None } else { Some(p as u16) }
}

/// PREP-M/D: `None` if zero; otherwise sets the true numeric bit and
/// returns the updated sign accumulator.
fn prep_md(n: &mut Fp, a: u8) -> Option<u8> {
    if is_zero(n) {
        return None;
    }
    let a = a ^ n[1];
    n[1] |= 0x80;
    Some(a)
}

/// The exponent arithmetic shared by multiplication and division
/// (MAKE-EXPT / DIVN-EXPT .. OFLW2-CLR), then normalisation.
fn md_exponent(mut r: Regs, mut res: Fp, a_in: u8, cf_in: bool, sf_in: bool, fifth: u8) -> FpResult<Fp> {
    let mut a = a_in;
    let mut cf = cf_in;
    // RLA
    let nc = a & 0x80 != 0;
    a = (a << 1) | cf as u8;
    cf = nc;
    // CCF
    cf = !cf;
    // RRA
    let nc = a & 1 != 0;
    a = (a >> 1) | if cf { 0x80 } else { 0 };
    cf = nc;
    if sf_in {
        // JP P not taken
        if !cf {
            return Err(FpError::Overflow);
        }
        cf = false; // AND A
    }
    // OFLW1-CLR: INC A
    a = a.wrapping_add(1);
    if a == 0 && !cf && r.dx & 0x80 != 0 {
        return Err(FpError::Overflow);
    }
    res[0] = a;
    r.a = fifth;
    r.cf = cf;
    normalise(&mut res, &mut r)?;
    Ok(res)
}

/// The ROM's multiplication.
pub fn mul(x: Fp, y: Fp) -> FpResult<Fp> {
    let mut x = x;
    let mut y = y;
    if x[0] | y[0] == 0 {
        let (c1, v1) = int_fetch(&x);
        let (c2, v2) = int_fetch(&y);
        let c = c1 ^ c2;
        if let Some(p) = hl_mul(v1, v2) {
            let c = if p == 0 { 0 } else { c };
            return Ok(int_store(c, p));
        }
    }
    re_stack(&mut x);
    re_stack(&mut y);
    let Some(a) = prep_md(&mut x, 0) else { return Ok(x) };
    let Some(a) = prep_md(&mut y, a) else {
        // ZERO-RSLT with HL -> first number
        let mut res = x;
        let mut r = Regs::default();
        near_zero_or_zero(&mut res, &mut r, false);
        finish(&mut res, &r)?;
        return Ok(res);
    };
    // FETCH-TWO reads M2 then stores the sign of the result there.
    let r0 = Regs::fetch_two(&x, &y);
    x[1] = a;
    let n = r0.mant();
    let mut acc: u32 = 0;
    // multiplier B'C'CA = M2 M3 M4 M5
    let mut m: u32 = (r0.bx as u32) << 24 | (r0.cx as u32) << 16 | (r0.c as u32) << 8 | r0.b as u32;
    let mut c = false;
    // STRT-MLT
    let out = m & 1 != 0;
    m = (m >> 1) | ((c as u32) << 31);
    c = out;
    for _ in 0..32 {
        if c {
            let (s, o) = acc.overflowing_add(n);
            acc = s;
            c = o;
        }
        let out = acc & 1 != 0;
        acc = (acc >> 1) | ((c as u32) << 31);
        c = out;
        let out = m & 1 != 0;
        m = (m >> 1) | ((c as u32) << 31);
        c = out;
    }
    let mut r = r0;
    r.set_mant(acc);
    r.lx = 0;
    let fifth = (m >> 24) as u8;
    // Exponents: LD A,B; ADD A,C
    let (b, cc) = (r0.hx, r0.lx);
    let s = b as u16 + cc as u16;
    let mut a = s as u8;
    let mut cf = s > 0xFF;
    if a == 0 {
        cf = false; // AND A
    }
    // MAKE-EXPT: DEC A; CCF
    a = a.wrapping_sub(1);
    let sf = a & 0x80 != 0;
    cf = !cf;
    let res = [0, x[1], 0, 0, 0];
    md_exponent(r, res, a, cf, sf, fifth)
}

/// The ROM's division x / y.
pub fn div(x: Fp, y: Fp) -> FpResult<Fp> {
    let mut x = x;
    let mut y = y;
    re_stack(&mut x);
    re_stack(&mut y);
    let Some(a) = prep_md(&mut y, 0) else { return Err(FpError::Overflow) };
    let Some(a) = prep_md(&mut x, a) else { return Ok(x) };
    let r0 = Regs::fetch_two(&x, &y);
    x[1] = a;
    let dv = r0.mant(); // divisor D'E'DE
    // dividend H'L'HL = M2 M3 M4 M5
    let mut rem: u32 = (r0.bx as u32) << 24 | (r0.cx as u32) << 16 | (r0.c as u32) << 8 | r0.b as u32;
    // quotient B'C'CA
    let mut q: u32 = 0;
    let mut cf = false;
    let mut b: u8 = 0xDF;
    let mut pushed: Vec<bool> = Vec::with_capacity(2);
    // State machine over the ROM's labels.
    #[derive(Clone, Copy)]
    enum L {
        DivLoop,
        DivStart,
        SubnOnly,
        NoRstore,
        CountOne,
    }
    let mut lab = L::DivStart;
    loop {
        match lab {
            L::DivLoop => {
                // shift quotient left with carry in
                q = (q << 1) | cf as u32;
                // DIV-34TH: rem <<= 1
                let out = rem & 0x8000_0000 != 0;
                rem <<= 1;
                cf = out;
                lab = if cf { L::SubnOnly } else { L::DivStart };
            }
            L::DivStart => {
                let (r1, b1) = rem.overflowing_sub(dv);
                let (r2, b2) = r1.overflowing_sub(cf as u32);
                let borrow = b1 || b2;
                if borrow {
                    // restore: add back (the subtraction is undone exactly)
                    rem = r2.wrapping_add(dv).wrapping_add(cf as u32);
                    cf = false;
                    lab = L::CountOne;
                } else {
                    rem = r2;
                    lab = L::NoRstore;
                }
            }
            L::SubnOnly => {
                rem = rem.wrapping_sub(dv);
                lab = L::NoRstore;
            }
            L::NoRstore => {
                cf = true;
                lab = L::CountOne;
            }
            L::CountOne => {
                b = b.wrapping_add(1);
                if b & 0x80 != 0 {
                    lab = L::DivLoop;
                    continue;
                }
                pushed.push(cf);
                if b == 0 {
                    lab = L::DivStart;
                    continue;
                }
                break;
            }
        }
    }
    let mut r = r0;
    r.set_mant(q);
    // B' gets the 34th then the 33rd bit rotated in from the top.
    let mut bx = (q >> 24) as u8;
    let bit34 = pushed[1];
    let bit33 = pushed[0];
    bx = (bx >> 1) | if bit34 { 0x80 } else { 0 };
    bx = (bx >> 1) | if bit33 { 0x80 } else { 0 };
    let fifth = bx;
    // LD A,B; SUB C
    let (e1, e2) = (r0.hx, r0.lx);
    let a = e1.wrapping_sub(e2);
    let cf = e1 < e2;
    let sf = a & 0x80 != 0;
    let res = [0, x[1], 0, 0, 0];
    md_exponent(r, res, a, cf, sf, fifth)
}

// ------------------------------------------------------------ unary

/// Unary minus.
pub fn negate(n: Fp) -> Fp {
    if is_zero(&n) {
        return n;
    }
    neg_test(n, 0)
}

/// ABS.
pub fn abs(n: Fp) -> Fp {
    neg_test(n, 0xFF)
}

fn neg_test(mut n: Fp, b: u8) -> Fp {
    if n[0] != 0 {
        let a = (b & 0x80) | n[1];
        // RLA; CCF; RRA: complement bit 7
        n[1] = a ^ 0x80;
        return n;
    }
    let (c, de) = int_fetch(&n);
    let c = !(b | c);
    int_store(c, de)
}

/// SGN.
pub fn sgn(n: Fp) -> Fp {
    if is_zero(&n) {
        return n;
    }
    let c = if n[1] & 0x80 != 0 { 0xFF } else { 0 };
    int_store(c, 1)
}

/// The ROM's 'truncate' (towards zero).
pub fn truncate(mut n: Fp) -> Fp {
    let a = n[0];
    if a == 0 {
        return n;
    }
    if a < 0x81 {
        n[0] = 0;
        nil_bytes(&mut n, 0x20);
        return n;
    }
    if a == 0x91 {
        // The test for -65536 (91 80 00 00 00 becomes 00 FF 00 00 00).
        let t = (0x80 & n[3]) | n[2];
        let minus_65536 = t == 0 && (0x80 ^ n[1]) == 0;
        if minus_65536 {
            n[0] = 0;
            n[1] = 0xFF;
            nil_bytes(&mut n, 0x18);
            return n;
        }
        return x_large(n, a);
    }
    if a > 0x91 {
        return x_large(n, a);
    }
    // T-SMALL: exponent &81..&90, the result is a small integer.
    let shifts = 0x90 - a;
    let c: u8 = if n[1] & 0x80 != 0 { 0xFF } else { 0 };
    let v = (((n[1] | 0x80) as u16) << 8 | n[2] as u16) >> shifts;
    int_store(c, v)
}

fn x_large(mut n: Fp, a: u8) -> Fp {
    let r = a.wrapping_sub(0xA0);
    if r & 0x80 == 0 {
        return n;
    }
    let bits = r.wrapping_neg();
    nil_bytes(&mut n, bits);
    n
}

/// NIL-BYTES: clear the last `bits` bits of the mantissa.
fn nil_bytes(n: &mut Fp, bits: u8) {
    let mut i = 4usize;
    let bytes = bits >> 3;
    for _ in 0..bytes {
        n[i] = 0;
        i = i.wrapping_sub(1);
    }
    let rest = bits & 7;
    if rest != 0 {
        let mask = 0xFFu8 << rest;
        n[i] &= mask;
    }
}

// ------------------------------------------------------------ FP-TO-BC etc

/// FP-TO-BC: the rounded magnitude (None if it does not fit 16 bits) and
/// the sign (true = negative).
pub fn fp_to_bc(n: Fp) -> FpResult<(Option<u16>, bool)> {
    let mut v = n;
    if v[0] != 0 {
        v = add(v, HALF)?;
        v = int(v)?;
    }
    let (c, de) = int_fetch(&v);
    let neg = c & 0x80 != 0;
    Ok((if v[0] != 0 { None } else { Some(de) }, neg))
}

/// FP-TO-A: the rounded magnitude 0..255 (None if larger) and the sign.
pub fn fp_to_a(n: Fp) -> FpResult<(Option<u8>, bool)> {
    let (bc, neg) = fp_to_bc(n)?;
    Ok((bc.filter(|v| v >> 8 == 0).map(|v| v as u8), neg))
}

/// The ROM's BEEP command (03F8) up to its jump to BEEPER (03B5), for a
/// duration and a pitch, bit-exact: `Ok(Some((de, hl)))` are BEEPER's DE
/// (the number of cycles less one) and HL (the timing value), `Ok(None)` a
/// beep of no cycles (the ROM returns without sound), `Err(Range)` the
/// ROM's report B (a pitch outside -60..127 or making a number that does
/// not fit, a duration of 11 seconds or more, negative values). A compiler
/// works out a constant BEEP with it and calls BEEPER directly.
pub fn beep(duration: Fp, pitch: Fp) -> FpResult<Option<(u16, u16)>> {
    let mut c = Calc::new();
    c.push(duration);
    c.push(pitch);
    // duplicate, int, st-mem-0, subtract, stk-data, multiply, stk-one,
    // addition: duration, 1 + 0.0577 * the fraction of the pitch.
    c.exec(0x03F9)?;
    // The pitch's integer part: a small integer -128..127.
    let i = c.mem_get(0);
    let b = i[2];
    let ext = if b & 0x80 != 0 { 0xFF } else { 0 };
    if i[0] != 0 || i[1] != ext || i[3] != ext {
        return Err(FpError::Range);
    }
    // ADD A,$3C: positive, or overflowed past 127 (pitches up to 127).
    let a = b.wrapping_add(0x3C);
    let overflow = (b ^ a) & (0x3C ^ a) & 0x80 != 0;
    if a & 0x80 != 0 && !overflow {
        return Err(FpError::Range);
    }
    let octave = (a / 12).wrapping_sub(5);
    let semitone = (a % 12) as usize;
    // The semitone's frequency (the table at 046E), times the fraction's
    // factor, its exponent moved by the octave.
    let at = 0x046E + 5 * semitone;
    let mut n = [0; 5];
    n.copy_from_slice(&ROM[at..at + 5]);
    c.push(n);
    c.exec(0x0439)?;
    let mut f = c.pop();
    f[0] = f[0].wrapping_add(octave);
    c.push(f);
    // st-mem-0, delete, duplicate: duration, duration.
    c.exec(0x043F)?;
    // FIND-INT1: the duration in whole seconds, below 11.
    match fp_to_a(c.pop())? {
        (Some(d), false) if d < 11 => {}
        _ => return Err(FpError::Range),
    }
    // duration * f, 437500 / f - 30.125.
    c.exec(0x044B)?;
    let find_int2 = |n: Fp| match fp_to_bc(n)? {
        (Some(v), false) => Ok(v),
        _ => Err(FpError::Range),
    };
    let hl = find_int2(c.pop())?;
    let cycles = find_int2(c.pop())?;
    Ok((cycles != 0).then(|| (cycles - 1, hl)))
}

pub const HALF: Fp = [0x80, 0, 0, 0, 0];
pub const ONE: Fp = [0, 0, 1, 0, 0];
pub const TEN: Fp = [0, 0, 10, 0, 0];

// ------------------------------------------------------------ calculator

/// The calculator: its stack, memory area (mem-0 .. mem-5) and BREG.
pub struct Calc {
    pub stack: Vec<Fp>,
    pub mem: [u8; 30],
    breg: u8,
}

impl Default for Calc {
    fn default() -> Self {
        Calc::new()
    }
}

impl Calc {
    pub fn new() -> Calc {
        Calc { stack: Vec::with_capacity(16), mem: [0; 30], breg: 0 }
    }

    #[inline]
    pub fn push(&mut self, n: Fp) {
        self.stack.push(n);
    }

    #[inline]
    pub fn pop(&mut self) -> Fp {
        self.stack.pop().expect("calculator stack underflow")
    }

    #[inline]
    fn top(&mut self) -> &mut Fp {
        self.stack.last_mut().expect("calculator stack empty")
    }

    fn mem_get(&self, i: usize) -> Fp {
        let mut n = [0; 5];
        n.copy_from_slice(&self.mem[i * 5..i * 5 + 5]);
        n
    }

    fn mem_set(&mut self, i: usize, n: Fp) {
        self.mem[i * 5..i * 5 + 5].copy_from_slice(&n);
    }

    /// Run calculator literals from ROM address `pc` up to and including
    /// end-calc; returns the address after the end-calc.
    pub fn exec(&mut self, mut pc: usize) -> FpResult<usize> {
        loop {
            let lit = ROM[pc];
            pc += 1;
            match lit {
                0x00 => {
                    // jump-true (pops the condition)
                    let v = self.pop();
                    if v[2] != 0 {
                        pc = jump(pc);
                    } else {
                        pc += 1;
                    }
                }
                0x33 => pc = jump(pc),
                0x34 => {
                    let (n, next) = stk_data(pc);
                    self.push(n);
                    pc = next;
                }
                0x35 => {
                    self.breg = self.breg.wrapping_sub(1);
                    if self.breg != 0 {
                        pc = jump(pc);
                    } else {
                        pc += 1;
                    }
                }
                0x38 => return Ok(pc),
                0x80..=0x9F => pc = self.series(lit & 0x1F, pc)?,
                _ => self.op_lit(lit)?,
            }
        }
    }

    /// Like `exec` but stops (without running it) at the literal at
    /// address `stop`.
    pub fn exec_until(&mut self, mut pc: usize, stop: usize) -> FpResult<()> {
        while pc != stop {
            let lit = ROM[pc];
            pc += 1;
            match lit {
                0x00 => {
                    let v = self.pop();
                    if v[2] != 0 {
                        pc = jump(pc);
                    } else {
                        pc += 1;
                    }
                }
                0x33 => pc = jump(pc),
                0x34 => {
                    let (n, next) = stk_data(pc);
                    self.push(n);
                    pc = next;
                }
                0x38 => return Ok(()),
                0x80..=0x9F => pc = self.series(lit & 0x1F, pc)?,
                _ => self.op_lit(lit)?,
            }
        }
        Ok(())
    }

    /// One calculator operation (not the jumps, stk-data or series).
    pub fn op_lit(&mut self, lit: u8) -> FpResult<()> {
        match lit {
            0x01 => {
                let n = self.stack.len();
                self.stack.swap(n - 1, n - 2);
            }
            0x02 => {
                self.pop();
            }
            0x03..=0x05 | 0x07..=0x0F => {
                let y = self.pop();
                let x = self.pop();
                self.push(binop(lit, x, y)?);
            }
            0x06 => {
                let pc = self.exec(0x3852)?;
                self.after_power(pc)?;
            }
            0x1B => {
                let t = self.top();
                *t = negate(*t);
            }
            0x1F => drop(self.exec(0x37B6)?),
            0x20 => drop(self.exec(0x37AB)?),
            0x21 => drop(self.exec(0x37DB)?),
            0x22 => drop(self.exec(0x3834)?),
            0x23 => drop(self.exec(0x3844)?),
            0x24 => self.atn()?,
            0x25 => self.ln()?,
            0x26 => self.exp()?,
            0x27 => drop(self.exec(0x36B0)?),
            0x28 => {
                // SQR: falls into to-power after its end-calc
                let pc = self.exec(0x384B)?;
                if pc != 0x386D {
                    let pc = self.exec(0x3852)?;
                    self.after_power(pc)?;
                }
            }
            0x29 => {
                let t = self.top();
                *t = sgn(*t);
            }
            0x2A => {
                let t = self.top();
                *t = abs(*t);
            }
            0x30 => {
                let t = self.top();
                *t = if is_zero(t) { ONE } else { ZERO };
            }
            0x31 => {
                let t = *self.top();
                self.push(t);
            }
            0x32 => drop(self.exec(0x36A1)?),
            0x36 => {
                let t = self.top();
                *t = if is_neg(t) { ONE } else { ZERO };
            }
            0x37 => {
                let t = self.top();
                *t = if !is_zero(t) && !is_neg(t) { ONE } else { ZERO };
            }
            0x39 => drop(self.exec(0x3784)?),
            0x3A => {
                let t = self.top();
                *t = truncate(*t);
            }
            0x3D => re_stack(self.top()),
            0xA0..=0xBF => self.push(stk_const((lit & 0x1F) as usize)),
            0xC0..=0xDF => {
                let t = *self.top();
                self.mem_set((lit & 0x1F) as usize, t);
            }
            0xE0..=0xFF => {
                let v = self.mem_get((lit & 0x1F) as usize);
                self.push(v);
            }
            _ => return Err(FpError::Invalid),
        }
        Ok(())
    }

    /// After the to-power literals: 0x385A continues with EXP.
    fn after_power(&mut self, pc: usize) -> FpResult<()> {
        if pc == 0x385A { self.exp() } else { Ok(()) }
    }

    /// The series generator; `pc` points at its constants. Returns the
    /// address after them.
    fn series(&mut self, count: u8, mut pc: usize) -> FpResult<usize> {
        self.breg = count;
        // 344D: dup, add, st-mem-0, delete, stk-zero, st-mem-2
        let z = self.pop();
        let z2 = add(z, z)?;
        self.mem_set(0, z2);
        self.push(ZERO);
        self.mem_set(2, ZERO);
        loop {
            // 3453: dup get0 mult get2 st1 sub
            self.exec(0x3453)?;
            let (c, next) = stk_data(pc);
            pc = next;
            self.push(c);
            // 3460: add, exchange, st-mem-2, delete, dec-jr-nz
            let y = self.pop();
            let x = self.pop();
            let s = add(x, y)?;
            let br = self.pop();
            self.push(s);
            self.push(br);
            self.mem_set(2, br);
            self.pop();
            self.breg = self.breg.wrapping_sub(1);
            if self.breg == 0 {
                break;
            }
        }
        // 3466: get-mem-1, subtract
        let m1 = self.mem_get(1);
        let x = self.pop();
        self.push(sub(x, m1)?);
        Ok(pc)
    }

    fn exp(&mut self) -> FpResult<()> {
        self.exec(0x36C5)?;
        // FP-TO-A on N (deleting it), then adjust the exponent of 2**W.
        let n = self.pop();
        let (r, neg) = fp_to_a(n)?;
        let t = self.top();
        if !neg {
            let Some(a) = r else { return Err(FpError::Overflow) };
            let (e, c) = a.overflowing_add(t[0]);
            if c {
                return Err(FpError::Overflow);
            }
            t[0] = e;
        } else {
            match r {
                Some(a) if a < t[0] => t[0] -= a,
                _ => *t = ZERO,
            }
        }
        Ok(())
    }

    fn ln(&mut self) -> FpResult<()> {
        let pc = self.exec(0x3714)?;
        if pc == 0x371A {
            return Err(FpError::Invalid);
        }
        let t = self.top();
        let a = t[0];
        t[0] = 0x80;
        self.push(small_int(a as i32));
        let pc = self.exec(0x3726)?;
        if pc == 0x373B {
            let t = self.top();
            t[0] = t[0].wrapping_add(1);
            self.exec(0x373D)?;
        }
        Ok(())
    }

    fn atn(&mut self) -> FpResult<()> {
        re_stack(self.top());
        if self.top()[0] < 0x81 {
            self.push(ZERO);
            self.exec(0x37FA)?;
        } else {
            self.exec(0x37EB)?;
        }
        Ok(())
    }

    /// E-TO-FP: last value * 10^m.
    pub fn e_to_fp(&mut self, m: i8) -> FpResult<()> {
        let neg = m < 0;
        let mut a = m.unsigned_abs();
        self.mem_set(0, if neg { ONE } else { ZERO });
        self.push(TEN);
        loop {
            let carry = a & 1 != 0;
            a >>= 1;
            if carry {
                let p = *self.top();
                self.mem_set(1, p);
                self.pop();
                let x = self.pop();
                let r = if neg { div(x, p)? } else { mul(x, p)? };
                self.push(r);
                let p = self.mem_get(1);
                self.push(p);
            }
            if a == 0 {
                break;
            }
            let p = self.pop();
            self.push(mul(p, p)?);
        }
        self.pop();
        Ok(())
    }
}

fn jump(pc: usize) -> usize {
    let off = ROM[pc] as i8 as isize;
    (pc as isize + off) as usize
}

/// STK-DATA: decode a constant at `pc`; returns it and the next address.
pub fn stk_data(pc: usize) -> (Fp, usize) {
    stk_data_from(&ROM[..], pc)
}

fn stk_data_from(bytes: &[u8], mut pc: usize) -> (Fp, usize) {
    let first = bytes[pc];
    let count = ((first & 0xC0) >> 6) as usize + 1;
    let mut e = first & 0x3F;
    if e == 0 {
        pc += 1;
        e = bytes[pc];
    }
    let mut n = [0u8; 5];
    n[0] = e.wrapping_add(0x50);
    for i in 0..count {
        n[1 + i] = bytes[pc + 1 + i];
    }
    (n, pc + 1 + count)
}

/// The table of constants (zero, one, half, pi/2, ten).
pub fn stk_const(i: usize) -> Fp {
    let mut pc = 0x32C5;
    for _ in 0..i {
        let (_, next) = stk_data(pc);
        pc = next;
    }
    stk_data(pc).0
}

/// Binary numeric operations by literal: subtract, multiply, divide, OR,
/// AND, the comparisons and addition.
pub fn binop(lit: u8, x: Fp, y: Fp) -> FpResult<Fp> {
    match lit {
        0x03 => sub(x, y),
        0x04 => mul(x, y),
        0x05 => div(x, y),
        0x06 => power(x, y),
        0x07 => Ok(if is_zero(&y) { x } else { ONE }),
        0x08 => Ok(if is_zero(&y) { ZERO } else { x }),
        0x09..=0x0E => compare(lit, x, y),
        0x0F => add(x, y),
        _ => Err(FpError::Invalid),
    }
}

/// Numeric comparisons (literals &09..&0E) by subtraction like the ROM.
fn compare(op: u8, x: Fp, y: Fp) -> FpResult<Fp> {
    let mut a = op.wrapping_sub(8);
    if a & 4 == 0 {
        a = a.wrapping_sub(1);
    }
    let carry = a & 1 != 0;
    a = a.rotate_right(1);
    let (x, y) = if carry { (y, x) } else { (x, y) };
    // numeric: RRCA again, carry set for equal / not equal
    let c1 = a & 1 != 0;
    a = a.rotate_right(1);
    let _ = a;
    let mut v = sub(x, y)?;
    // END-TESTS
    if c1 {
        v = if is_zero(&v) { ONE } else { ZERO };
    }
    if !c1 {
        v = if !is_zero(&v) && !is_neg(&v) { ONE } else { ZERO };
    }
    let c2 = a & 1 != 0;
    if !c2 {
        v = if is_zero(&v) { ONE } else { ZERO };
    }
    Ok(v)
}

// ------------------------------------------------------------ functions

pub fn int(n: Fp) -> FpResult<Fp> {
    let mut c = Calc::new();
    c.push(n);
    c.exec(0x36B0)?;
    Ok(c.pop())
}

/// Apply a function literal (&1F SIN .. &28 SQR, &06 power needs two).
pub fn func(lit: u8, n: Fp) -> FpResult<Fp> {
    let mut c = Calc::new();
    c.push(n);
    c.op_lit(lit)?;
    Ok(c.pop())
}

pub fn power(x: Fp, y: Fp) -> FpResult<Fp> {
    let mut c = Calc::new();
    c.push(x);
    c.push(y);
    c.op_lit(0x06)?;
    Ok(c.pop())
}

// ------------------------------------------------------------ DEC-TO-FP

/// DEC-TO-FP on text (digits, '.', 'E'): returns the number and the number
/// of bytes consumed. `bin`: the text follows a BIN token.
pub fn dec_to_fp(text: &[u8], bin: bool) -> FpResult<(Fp, usize)> {
    let mut i = 0;
    let skip = |i: &mut usize| {
        while *i < text.len() && text[*i] == b' ' {
            *i += 1;
        }
    };
    if bin {
        let mut de: u32 = 0;
        skip(&mut i);
        while i < text.len() && (text[i] == b'0' || text[i] == b'1') {
            de = de << 1 | (text[i] - b'0') as u32;
            if de > 0xFFFF {
                return Err(FpError::Overflow);
            }
            i += 1;
            skip(&mut i);
        }
        return Ok((small_int(de as i32), i));
    }
    let digit = |i: usize| -> Option<u8> { text.get(i).filter(|c| c.is_ascii_digit()).map(|c| c - b'0') };
    let mut c = Calc::new();
    if text.get(i) == Some(&b'.') {
        i += 1;
        if digit(i).is_none() {
            return Err(FpError::Invalid);
        }
        c.push(ZERO);
        frac_part(&mut c, text, &mut i)?;
    } else {
        // INT-TO-FP
        c.push(ZERO);
        while let Some(d) = digit(i) {
            let v = c.pop();
            let v = add(small_int(d as i32), mul(v, TEN)?)?;
            c.push(v);
            i += 1;
        }
        if text.get(i) == Some(&b'.') {
            i += 1;
            if digit(i).is_some() {
                frac_part(&mut c, text, &mut i)?;
            }
        }
    }
    // E-FORMAT
    if matches!(text.get(i), Some(b'E') | Some(b'e')) {
        let save = i;
        let mut j = i + 1;
        let mut neg = false;
        match text.get(j) {
            Some(b'+') => j += 1,
            Some(b'-') => {
                neg = true;
                j += 1
            }
            _ => {}
        }
        if digit(j).is_none() {
            // the ROM reports C Nonsense in BASIC here
            let _ = save;
            return Err(FpError::Invalid);
        }
        let mut m = Calc::new();
        m.push(ZERO);
        while let Some(d) = digit(j) {
            let v = m.pop();
            m.push(add(small_int(d as i32), mul(v, TEN)?)?);
            j += 1;
        }
        let mv = m.pop();
        let a = match fp_to_a(mv)?.0 {
            Some(a) if a < 0x80 => a as i8,
            _ => return Err(FpError::Overflow),
        };
        c.e_to_fp(if neg { -a } else { a })?;
        i = j;
    }
    Ok((c.pop(), i))
}

fn frac_part(c: &mut Calc, text: &[u8], i: &mut usize) -> FpResult<()> {
    c.mem_set(0, ONE);
    while let Some(d) = text.get(*i).filter(|c| c.is_ascii_digit()).map(|c| c - b'0') {
        let n = c.mem_get(0);
        let n10 = div(n, TEN)?;
        c.mem_set(0, n10);
        let v = c.pop();
        let v = add(v, mul(small_int(d as i32), n10)?)?;
        c.push(v);
        *i += 1;
    }
    Ok(())
}

// ------------------------------------------------------------ PRINT-FP

/// PRINT-FP: the characters the ROM prints for `x`.
pub fn print_fp(x: Fp) -> Vec<u8> {
    let mut out = Vec::with_capacity(14);
    if print_fp_inner(x, &mut out).is_err() {
        // Cannot happen for numbers the ROM can hold.
        out.clear();
        out.push(b'?');
    }
    out
}

const M3: usize = 15; // mem-3 (5CA1): the print buffer
const M4: usize = 20; // mem-4 (5CA6)
const M5: usize = 25; // mem-5 (5CAB): digit count, digits before the decimal

fn print_fp_inner(x: Fp, out: &mut Vec<u8>) -> FpResult<()> {
    let mut c = Calc::new();
    let mut x = x;
    if is_neg(&x) {
        x = abs(x);
        out.push(b'-');
    } else if is_zero(&x) {
        out.push(b'0');
        return Ok(());
    }
    for b in &mut c.mem[15..30] {
        *b = 0;
    }
    // PF-LOOP
    loop {
        let i = int(x)?;
        let f = sub(x, i)?;
        c.mem_set(2, f);
        if i[0] == 0 {
            let (_, de) = int_fetch(&i);
            let (d, e) = ((de >> 8) as u8, de as u8);
            if d != 0 {
                return pf_bits(&mut c, (de as u32) << 16, 16, out);
            }
            if e != 0 {
                return pf_bits(&mut c, (e as u32) << 24, 8, out);
            }
            // PF-SMALL: a pure fraction
            let a = f[0].wrapping_sub(0x7E);
            let n = log2a(a as i8)?;
            c.mem[M5 + 1] = c.mem[M5 + 1].wrapping_sub(n);
            c.push(f);
            c.e_to_fp(n as i8)?;
            let y = c.pop();
            let i2 = int(y)?;
            c.mem_set(1, i2);
            let f2 = sub(y, i2)?;
            let a = fp_to_a(i2)?.0.unwrap_or(0);
            c.mem[M3] = a;
            let cnt = if a == 0 { 0 } else { 1 };
            c.mem[M5] = cnt;
            c.mem[M5 + 1] = c.mem[M5 + 1].wrapping_add(cnt);
            return pf_fractn(&mut c, f2, out);
        }
        // PF-LARGE
        let e = i[0].wrapping_sub(0x80);
        if e < 0x1C {
            // PF-MEDIUM: the integer's bits are the top e bits of its mantissa
            let mant = ((i[1] as u32 | 0x80) << 24) | (i[2] as u32) << 16 | (i[3] as u32) << 8 | i[4] as u32;
            return pf_bits(&mut c, mant, e, out);
        }
        let n = log2a(e as i8)?;
        let n7 = n.wrapping_sub(7);
        c.mem[M5 + 1] = c.mem[M5 + 1].wrapping_add(n7);
        c.push(i);
        c.e_to_fp((n7 as i8).wrapping_neg())?;
        x = c.pop();
    }
}

/// LOG(2^A): INT (A * log10 2) (its magnitude, as FP-TO-A gives it).
fn log2a(a: i8) -> FpResult<u8> {
    let v = if a < 0 { [0, 0xFF, a as u8, 0xFF, 0] } else { [0, 0, a as u8, 0, 0] };
    let log2: Fp = [0x7F, 0x1A, 0x20, 0x9A, 0x85]; // stk-data EF 1A 20 9A 85
    let p = mul(v, log2)?;
    let i = int(p)?;
    Ok(fp_to_a(i)?.0.unwrap_or(0))
}

/// PF-BITS: shift `b` bits of the integer (left aligned in `mant`) into
/// mem-4 as BCD, then repack the digits one per byte into mem-3.
fn pf_bits(c: &mut Calc, mant: u32, b: u8, out: &mut Vec<u8>) -> FpResult<()> {
    let mut m = mant;
    for _ in 0..b {
        let mut carry = m & 0x8000_0000 != 0;
        m <<= 1;
        for k in (0..5).rev() {
            let (r, cy) = adc_daa(c.mem[M4 + k], carry);
            c.mem[M4 + k] = r;
            carry = cy;
        }
    }
    let mut a: u8 = 0;
    let mut hl = M4;
    let mut de = M3;
    rld(&mut a, &mut c.mem[hl]);
    let mut leading = true;
    for bb in (1..=9u8).rev() {
        rld(&mut a, &mut c.mem[hl]);
        if a != 0 || !leading {
            c.mem[de] = a;
            de += 1;
            c.mem[M5] = c.mem[M5].wrapping_add(1);
            c.mem[M5 + 1] = c.mem[M5 + 1].wrapping_add(1);
            leading = false;
        }
        if bb & 1 == 1 {
            hl += 1;
        }
    }
    if c.mem[M5] >= 9 {
        c.mem[M5] -= 1;
        let carry = 4 < c.mem[M4 + 3];
        return pf_round(c, carry, out);
    }
    let f = c.mem_get(2);
    pf_fractn(c, f, out)
}

/// PF-FRACTN: fraction digits until there are 8, then round.
fn pf_fractn(c: &mut Calc, f: Fp, out: &mut Vec<u8>) -> FpResult<()> {
    let mut r = Regs::fetch_two(&[0; 5], &f);
    let sh = 0x80u8.wrapping_sub(r.lx);
    r.lx = 0;
    r.dx |= 0x80;
    r.shift_fp(sh);
    let mut m = r.mant();
    loop {
        if c.mem[M5] >= 8 {
            let carry = m & 0x8000_0000 != 0;
            return pf_round(c, carry, out);
        }
        let p = m as u64 * 10;
        let digit = (p >> 32) as u8;
        m = p as u32;
        let idx = c.mem[M5] as usize;
        c.mem[M3 + idx] = digit;
        c.mem[M5] = c.mem[M5].wrapping_add(1);
    }
}

/// PF-ROUND, then the printing itself.
fn pf_round(c: &mut Calc, carry: bool, out: &mut Vec<u8>) -> FpResult<()> {
    let n = c.mem[M5] as usize;
    let mut hl = M3 + n;
    let mut b = n as u8;
    let mut cy = carry;
    let mut rippled = true;
    while b > 0 {
        hl -= 1;
        let a = c.mem[hl].wrapping_add(cy as u8);
        c.mem[hl] = a;
        if a != 0 && a != 10 {
            rippled = false;
            break;
        }
        cy = a == 10;
        b -= 1;
    }
    if rippled {
        c.mem[hl] = 1;
        b = 1;
        c.mem[M5 + 1] = c.mem[M5 + 1].wrapping_add(1);
    }
    c.mem[M5] = b;
    let cdig = c.mem[M5];
    let bdec = c.mem[M5 + 1];
    let digits: [u8; 15] = c.mem[M3..M3 + 15].try_into().unwrap();
    if !(9..0xFC).contains(&bdec) {
        if bdec == 0 {
            out.push(b'0');
        }
        pf_e_sbrn(&digits, cdig, bdec, out);
    } else {
        let d = bdec.wrapping_sub(1) as i8;
        pf_e_sbrn(&digits, cdig, 1, out);
        out.push(b'E');
        out.push(if d < 0 { b'-' } else { b'+' });
        out.extend_from_slice((d as i16).unsigned_abs().to_string().as_bytes());
    }
    Ok(())
}

/// PF-E-SBRN: `c` digits to print (more are zeros), `b` before the point
/// (negative: leading zeros after it).
fn pf_e_sbrn(digits: &[u8], c: u8, b: u8, out: &mut Vec<u8>) {
    let mut c = c;
    let mut idx = 0usize;
    let mut next_digit = |c: &mut u8| -> u8 {
        if *c == 0 {
            0
        } else {
            *c -= 1;
            idx += 1;
            digits[idx - 1]
        }
    };
    let neg = 0u8.wrapping_sub(b);
    let mut bb;
    if neg & 0x80 != 0 {
        bb = b;
        loop {
            out.push(b'0' + next_digit(&mut c));
            bb = bb.wrapping_sub(1);
            if bb == 0 {
                break;
            }
        }
    } else {
        bb = neg;
    }
    // PF-DC-OUT
    if c == 0 {
        return;
    }
    bb = bb.wrapping_add(1);
    let mut ch = b'.';
    loop {
        out.push(ch);
        ch = b'0';
        bb = bb.wrapping_sub(1);
        if bb == 0 {
            break;
        }
    }
    bb = c;
    loop {
        out.push(b'0' + next_digit(&mut c));
        bb = bb.wrapping_sub(1);
        if bb == 0 {
            break;
        }
    }
}

/// ADC A,A then DAA (flags: carry in, returns result and carry out).
fn adc_daa(a: u8, carry: bool) -> (u8, bool) {
    let sum = a as u16 + a as u16 + carry as u16;
    let r = sum as u8;
    let c = sum > 0xFF;
    let h = ((a & 0x0F) + (a & 0x0F) + carry as u8) > 0x0F;
    // DAA after addition (N=0)
    let mut corr = 0u8;
    let mut cout = c;
    if h || (r & 0x0F) > 9 {
        corr |= 0x06;
    }
    if c || r > 0x99 {
        corr |= 0x60;
        cout = true;
    }
    (r.wrapping_add(corr), cout)
}

/// RLD: A's low nibble <- (HL) high nibble, (HL) <- (HL) << 4 | A low.
fn rld(a: &mut u8, m: &mut u8) {
    let hi = *m >> 4;
    *m = (*m << 4) | (*a & 0x0F);
    *a = (*a & 0xF0) | hi;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(x: f64) -> Fp {
        from_f64(x).unwrap()
    }

    /// BEEP's BEEPER parameters: near the textbook formulas (the ROM's
    /// semitone table and rounding), silence and report B at the edges.
    #[test]
    fn beep_parameters() {
        assert_eq!(beep(fp(0.01), small_int(30)), Ok(Some((14, 265))));
        for p in -60..=69 {
            let f = 261.63 * 2f64.powf(p as f64 / 12.0);
            let (de, hl) = beep(ONE, small_int(p)).unwrap().unwrap();
            assert!((de as f64 + 1.0 - f).abs() <= 1.0, "{p}: {de} vs {f}");
            let want = 437500.0 / f - 30.125;
            assert!((hl as f64 - want).abs() <= 1.0 + want * 1e-4, "{p}: {hl} vs {want}");
        }
        let (de, _) = beep(fp(0.5), fp(12.5)).unwrap().unwrap();
        assert!((de as f64 + 1.0 - 0.5 * 261.63 * 2f64.powf(12.5 / 12.0)).abs() <= 1.0);
        assert_eq!(beep(ZERO, small_int(10)), Ok(None));
        assert_eq!(beep(ONE, small_int(-61)), Err(FpError::Range));
        assert_eq!(beep(ONE, small_int(128)), Err(FpError::Range));
        assert_eq!(beep(small_int(11), small_int(0)), Err(FpError::Range));
        assert_eq!(beep(fp(-1.0), small_int(0)), Err(FpError::Range));
    }
}
