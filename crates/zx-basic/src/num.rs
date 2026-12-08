//! Numeric semantics shared by the compiled code's runtime calls and the
//! evaluator (VAL, READ, INPUT): the fast f64 versions with the ROM's
//! range and domain rules, and the exact versions using the ROM's
//! 5-byte arithmetic.

use crate::romfp::{self, FpError};
use crate::rt::{E_INT_RANGE, E_INVALID_ARG, E_NUMBER_TOO_BIG};

pub type R<T> = Result<T, u8>;

pub const MAX: f64 = romfp::MAX;

#[inline]
pub fn check(x: f64) -> R<f64> {
    if x.abs() <= MAX { Ok(x) } else { Err(E_NUMBER_TOO_BIG) }
}

pub fn fe(e: FpError) -> u8 {
    match e {
        FpError::Overflow => E_NUMBER_TOO_BIG,
        FpError::Invalid => E_INVALID_ARG,
        FpError::Range => E_INT_RANGE,
    }
}

/// Function codes shared with the code generator.
pub mod op {
    pub const ADD: u32 = 0;
    pub const SUB: u32 = 1;
    pub const MUL: u32 = 2;
    pub const DIV: u32 = 3;
    pub const POW: u32 = 4;
    pub const EQ: u32 = 5;
    pub const NE: u32 = 6;
    pub const LT: u32 = 7;
    pub const GT: u32 = 8;
    pub const LE: u32 = 9;
    pub const GE: u32 = 10;
    pub const AND: u32 = 11;
    pub const OR: u32 = 12;

    pub const SIN: u32 = 0;
    pub const COS: u32 = 1;
    pub const TAN: u32 = 2;
    pub const ASN: u32 = 3;
    pub const ACS: u32 = 4;
    pub const ATN: u32 = 5;
    pub const LN: u32 = 6;
    pub const EXP: u32 = 7;
    pub const INT: u32 = 8;
    pub const SQR: u32 = 9;
    pub const SGN: u32 = 10;
    pub const ABS: u32 = 11;
    pub const NEG: u32 = 12;
    pub const NOT: u32 = 13;
}

/// x ** y with the ROM's rules (fast mode).
pub fn pow(x: f64, y: f64) -> R<f64> {
    if x == 0.0 {
        if y == 0.0 {
            return Ok(1.0);
        }
        if y > 0.0 {
            return Ok(0.0);
        }
        return Err(E_NUMBER_TOO_BIG);
    }
    if x < 0.0 {
        return Err(E_INVALID_ARG);
    }
    check(x.powf(y))
}

pub fn binary(o: u32, x: f64, y: f64) -> R<f64> {
    let b = |c: bool| if c { 1.0 } else { 0.0 };
    match o {
        op::ADD => check(x + y),
        op::SUB => check(x - y),
        op::MUL => check(x * y),
        op::DIV => {
            if y == 0.0 {
                Err(E_NUMBER_TOO_BIG)
            } else {
                check(x / y)
            }
        }
        op::POW => pow(x, y),
        op::EQ => Ok(b(x == y)),
        op::NE => Ok(b(x != y)),
        op::LT => Ok(b(x < y)),
        op::GT => Ok(b(x > y)),
        op::LE => Ok(b(x <= y)),
        op::GE => Ok(b(x >= y)),
        op::AND => Ok(if y != 0.0 { x } else { 0.0 }),
        op::OR => Ok(if y != 0.0 { 1.0 } else { x }),
        _ => Err(E_INVALID_ARG),
    }
}

pub fn unary(o: u32, x: f64) -> R<f64> {
    match o {
        op::SIN => Ok(x.sin()),
        op::COS => Ok(x.cos()),
        op::TAN => {
            let c = x.cos();
            if c == 0.0 { Err(E_NUMBER_TOO_BIG) } else { check(x.sin() / c) }
        }
        op::ASN => {
            if x.abs() > 1.0 { Err(E_INVALID_ARG) } else { Ok(x.asin()) }
        }
        op::ACS => {
            if x.abs() > 1.0 { Err(E_INVALID_ARG) } else { Ok(x.acos()) }
        }
        op::ATN => Ok(x.atan()),
        op::LN => {
            if x <= 0.0 { Err(E_INVALID_ARG) } else { Ok(x.ln()) }
        }
        op::EXP => {
            let r = x.exp();
            if r.abs() > MAX { Err(E_NUMBER_TOO_BIG) } else { Ok(r) }
        }
        op::INT => Ok(x.floor()),
        op::SQR => {
            if x < 0.0 {
                Err(E_INVALID_ARG)
            } else {
                Ok(x.sqrt())
            }
        }
        op::SGN => Ok(if x > 0.0 {
            1.0
        } else if x < 0.0 {
            -1.0
        } else {
            0.0
        }),
        op::ABS => Ok(x.abs()),
        op::NEG => Ok(-x),
        op::NOT => Ok(if x == 0.0 { 1.0 } else { 0.0 }),
        _ => Err(E_INVALID_ARG),
    }
}

// ------------------------------------------------ exact (ROM) mode

fn to(x: f64) -> R<romfp::Fp> {
    romfp::from_f64(x).map_err(fe)
}

/// The ROM's binary operation on values that are exact 5-byte numbers.
pub fn binary_exact(o: u32, x: f64, y: f64) -> R<f64> {
    let lit = match o {
        op::ADD => 0x0F,
        op::SUB => 0x03,
        op::MUL => 0x04,
        op::DIV => 0x05,
        op::POW => 0x06,
        op::EQ => 0x0E,
        op::NE => 0x0B,
        op::LT => 0x0D,
        op::GT => 0x0C,
        op::LE => 0x09,
        op::GE => 0x0A,
        op::AND => 0x08,
        op::OR => 0x07,
        _ => return Err(E_INVALID_ARG),
    };
    let r = romfp::binop(lit, to(x)?, to(y)?).map_err(fe)?;
    Ok(romfp::to_f64(r))
}

pub fn unary_exact(o: u32, x: f64) -> R<f64> {
    let lit = match o {
        op::SIN => 0x1F,
        op::COS => 0x20,
        op::TAN => 0x21,
        op::ASN => 0x22,
        op::ACS => 0x23,
        op::ATN => 0x24,
        op::LN => 0x25,
        op::EXP => 0x26,
        op::INT => 0x27,
        op::SQR => 0x28,
        op::SGN => 0x29,
        op::ABS => 0x2A,
        op::NEG => 0x1B,
        op::NOT => 0x30,
        _ => return Err(E_INVALID_ARG),
    };
    let r = romfp::func(lit, to(x)?).map_err(fe)?;
    Ok(romfp::to_f64(r))
}

/// The number as PRINT and STR$ show it.
pub fn to_text(x: f64) -> Vec<u8> {
    match romfp::from_f64(x) {
        Ok(f) => romfp::print_fp(f),
        Err(_) => b"?".to_vec(),
    }
}
