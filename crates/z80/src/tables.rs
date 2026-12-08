//! Flag lookup tables, evaluated at compile time.

use crate::flags::{H, N, P, S, X, Y, Z};

const fn sz53(v: u8) -> u8 {
    (v & (S | Y | X)) | if v == 0 { Z } else { 0 }
}

/// P/V set for even parity.
pub(crate) const fn parity(v: u8) -> u8 {
    if v.count_ones() & 1 == 0 { P } else { 0 }
}

const fn build(kind: u8) -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let v = i as u8;
        t[i] = match kind {
            // S, Z, Y, X from the value
            0 => sz53(v),
            // ... plus parity
            1 => sz53(v) | parity(v),
            // flags (except C) of an INC whose result is v
            2 => sz53(v) | if v & 0x0F == 0 { H } else { 0 } | if v == 0x80 { P } else { 0 },
            // flags (except C) of a DEC whose result is v
            _ => {
                sz53(v) | N | if v & 0x0F == 0x0F { H } else { 0 } | if v == 0x7F { P } else { 0 }
            }
        };
        i += 1;
    }
    t
}

pub(crate) static SZ53: [u8; 256] = build(0);
pub(crate) static SZ53P: [u8; 256] = build(1);
pub(crate) static INC: [u8; 256] = build(2);
pub(crate) static DEC: [u8; 256] = build(3);
