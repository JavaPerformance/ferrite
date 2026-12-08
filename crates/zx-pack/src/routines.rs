//! Z80 routines (Ferrite assembler source, see `src/asm/`) and their cost.
//!
//! * [`DZX0`]: forward ZX0 decompressor (`HL` = source, `DE` = destination).
//! * [`DZX0_BACK`]: backwards variant (`HL`, `DE` = last bytes).
//!
//! Both are assembled at any address with [`assemble_routine`]. They modify
//! their own code (the last offset lives in an instruction operand), so they
//! must run from RAM. [`dzx0_tstates`] gives the exact T-states a call takes
//! on uncontended memory (from the first instruction to the final `RET`),
//! from a model of the routines' control flow; the tests check it against
//! the emulated Spectrum.

use crate::zx0::{self, Error};

/// Source of the forward decompressor (label `dzx0`).
pub const DZX0: &str = include_str!("asm/dzx0.asm");
/// Source of the backwards decompressor (label `dzx0_back`).
pub const DZX0_BACK: &str = include_str!("asm/dzx0_back.asm");

/// Assemble one of the routine sources at `org`. Returns the bytes.
pub fn assemble_routine(source: &str, org: u16) -> Vec<u8> {
    let asm = z80_asm::assemble(&format!(" org {org}\n{source}")).unwrap_or_else(|e| panic!("routine: {e:?}"));
    asm.chunks.into_iter().next().map(|(_, b)| b).unwrap_or_default()
}

/// The forward decompressor assembled at `org`.
pub fn dzx0(org: u16) -> Vec<u8> {
    assemble_routine(DZX0, org)
}

/// The backwards decompressor assembled at `org`.
pub fn dzx0_back(org: u16) -> Vec<u8> {
    assemble_routine(DZX0_BACK, org)
}

/// Cost of one decompression.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    /// T-states from the routine's first instruction to its final `RET`
    /// (inclusive), with no contention and no interrupts.
    pub tstates: u64,
    pub output: usize,
}

impl Cost {
    pub fn per_byte(&self) -> f64 {
        self.tstates as f64 / self.output.max(1) as f64
    }
}

struct Model<'a> {
    data: &'a [u8],
    pos: usize,
    a: u8,
    t: u64,
    /// Elias "stop" flag value (1 forward, 0 backwards).
    stop: bool,
}

impl Model<'_> {
    fn byte(&mut self) -> Result<u8, Error> {
        let b = *self.data.get(self.pos).ok_or(Error::Truncated)?;
        self.pos += 1;
        Ok(b)
    }

    /// `add a,a / jr nz,skip / ld a,(hl) / inc hl / rla`.
    fn bit(&mut self) -> Result<bool, Error> {
        let carry = self.a & 0x80 != 0;
        self.a <<= 1;
        if self.a != 0 {
            self.t += 4 + 12;
            return Ok(carry);
        }
        let b = self.byte()?;
        self.t += 4 + 7 + 7 + 6 + 4;
        self.a = b << 1 | carry as u8;
        Ok(b & 0x80 != 0)
    }

    /// From `.flag`: flag bits and data bits until the stop flag.
    fn flag_loop(&mut self, mut v: u32, invert: bool) -> Result<u32, Error> {
        loop {
            if self.bit()? == self.stop {
                self.t += 11; // ret c / ret nc taken
                return Ok(v);
            }
            self.t += 5;
            v = self.more(v, invert)?;
            if v > 1 << 17 {
                return Err(Error::BadNumber);
            }
        }
    }

    /// `.more` up to its `jr .flag`.
    fn more(&mut self, v: u32, invert: bool) -> Result<u32, Error> {
        let d = self.bit()? != invert;
        self.t += 8 + 8 + 12;
        Ok(v << 1 | d as u32)
    }

    /// `ld bc,1`, the inline first flag and `call nc/c,.more`.
    fn length(&mut self) -> Result<u32, Error> {
        self.t += 10;
        if self.bit()? == self.stop {
            self.t += 10;
            Ok(1)
        } else {
            self.t += 17;
            let v = self.more(1, false)?;
            self.flag_loop(v, false)
        }
    }
}

fn ldir(n: u32) -> u64 {
    21 * n as u64 - 5
}

/// Exact T-states of [`DZX0`] (or [`DZX0_BACK`]) on `stream` (as stored in
/// memory), without contention or interrupts.
pub fn dzx0_tstates(stream: &[u8], backwards: bool) -> Result<Cost, Error> {
    let rev: Vec<u8>;
    let data = if backwards {
        rev = stream.iter().rev().copied().collect();
        &rev[..]
    } else {
        stream
    };
    let mut m = Model { data, pos: 0, a: 0x80, t: 10 + 20 + 7, stop: !backwards };
    let mut out = 0usize;
    let mut last = 1usize;
    enum S {
        Lit,
        Rep,
        New,
    }
    let mut s = S::Lit;
    loop {
        let len = match s {
            S::Lit => {
                let n = m.length()?;
                m.t += ldir(n);
                for _ in 0..n {
                    m.byte()?;
                }
                out += n as usize;
                if m.bit()? {
                    m.t += 12;
                    s = S::New;
                } else {
                    m.t += 7;
                    s = S::Rep;
                }
                continue;
            }
            S::Rep => m.length()?,
            S::New => {
                let msb = if backwards {
                    m.t += 10 + 17;
                    let v = m.flag_loop(1, false)?;
                    m.t += 4;
                    v
                } else {
                    m.t += 7 + 17;
                    let v = m.flag_loop(1, true)?;
                    m.t += 4;
                    v
                };
                if msb == 256 {
                    m.t += 11;
                    break;
                }
                if msb > 256 {
                    return Err(Error::BadNumber);
                }
                m.t += 5;
                let lsb = m.byte()? as usize;
                m.t += if backwards { 4 + 4 + 7 + 6 + 8 + 8 + 6 + 20 + 10 } else { 4 + 7 + 6 + 8 + 8 + 20 + 10 };
                last = if backwards { (msb as usize - 1) * 128 + (lsb >> 1) + 1 } else { msb as usize * 128 - (lsb >> 1) };
                // The first flag of Elias(length-1) is bit 0 of the LSB.
                let first = lsb & 1 != 0;
                let n = if first == m.stop {
                    m.t += 10;
                    1
                } else {
                    m.t += 17;
                    let v = m.more(1, false)?;
                    m.flag_loop(v, false)?
                };
                m.t += 6 + 12;
                n + 1
            }
        };
        if last > out {
            return Err(Error::BadOffset { offset: last, position: out });
        }
        // .copy
        m.t += 11 + 10 + 11 + ldir(len) + 10;
        out += len as usize;
        if m.bit()? {
            m.t += 7;
            s = S::New;
        } else {
            m.t += 12;
            s = S::Lit;
        }
    }
    Ok(Cost { tstates: m.t, output: out })
}

/// Sizes of the assembled routines, in bytes.
pub fn routine_sizes() -> (usize, usize) {
    (dzx0(0x8000).len(), dzx0_back(0x8000).len())
}

// Keep the format constants and the routines in step.
const _: () = assert!(zx0::MAX_LENGTH == 65535);
