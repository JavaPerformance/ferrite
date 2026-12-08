//! The turbo loader: pulse timings and the constants of `src/asm/turbo.asm`.
//!
//! The loader samples EAR every [`SAMPLE`] T-states. Between the sample that
//! sees one edge and the first sample of the next wait there is some fixed
//! work (the "gaps" below, counted from the instruction timings of
//! `turbo.asm`). A bit is two edges; the number of samples it takes is
//! `(bit length - gap - GAP_EDGE) / SAMPLE + 2` on average (the detection of
//! each edge is up to one sample late, which averages out between the two
//! ends). The thresholds are put half way between a zero and a one; the
//! first bit of a data byte starts later (the byte is stored first), so its
//! count starts higher by the difference in gaps.

use std::fmt;

/// T-states per EAR sample in the edge loops
/// (`INC B / RET Z / IN A,(C) / XOR H / AND $40 / JR Z`).
pub const SAMPLE: f64 = 44.0;
/// Edge 1 of a bit seen -> first sample for edge 2.
const GAP_EDGE: f64 = 65.0;
/// Edge 2 seen -> first sample of the next bit (same byte).
const GAP_BIT: f64 = 103.0;
/// Edge 2 of the last bit seen -> first sample of the next data byte.
const GAP_FIRST: f64 = 179.0;
/// End of the second sync pulse seen -> first sample of the flag byte.
const GAP_FLAG: f64 = 155.0;
/// Pilot edge seen -> next sample (pilot loop).
const GAP_PILOT: f64 = 144.0;
/// Sync loop.
const GAP_SYNC: f64 = 136.0;
/// Longest stretch without a sample while bits are read (the checksum's
/// first bit): a half pulse must be longer than this plus a sample.
const MAX_GAP: f64 = 191.0;
/// Pilot edges in a row that start the sync search.
const PILOT_EDGES: u32 = 128;

/// Border colours while loading (0-7): pilot edges alternate between the
/// first two, data edges between the last two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stripes {
    pub pilot: (u8, u8),
    pub data: (u8, u8),
}

impl Stripes {
    /// The ROM loader's colours: red/cyan pilot, blue/yellow data.
    pub const ROM: Stripes = Stripes { pilot: (2, 5), data: (1, 6) };
}

/// Pulse timings of the turbo blocks (T-states at 3.5 MHz, per half pulse,
/// as in TZX block 0x11) and the loader's look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turbo {
    pub pilot: u16,
    pub sync1: u16,
    pub sync2: u16,
    pub zero: u16,
    pub one: u16,
    /// Pilot pulses before each block (the loader needs 128 in a row).
    pub pilot_pulses: u16,
    /// Pause after each turbo block, ms.
    pub pause_ms: u16,
    /// Border stripes while loading; `None` keeps the border colour.
    pub stripes: Option<Stripes>,
}

impl Turbo {
    /// ROM timings scaled down by `factor` (pilot pulse kept at 2168 for
    /// a clear pilot), with ROM-style stripes.
    pub fn speed(factor: f64) -> Turbo {
        let s = |t: f64| (t / factor).round() as u16;
        Turbo {
            pilot: 2168,
            sync1: s(667.0),
            sync2: s(735.0),
            zero: s(855.0),
            one: 2 * s(855.0),
            pilot_pulses: 1000,
            pause_ms: 50,
            stripes: Some(Stripes::ROM),
        }
    }

    /// Twice ROM speed (about 340 bytes per second).
    pub fn x2() -> Turbo {
        Turbo::speed(2.0)
    }

    /// Three times ROM speed (about 510 bytes per second).
    pub fn x3() -> Turbo {
        Turbo::speed(3.0)
    }

    pub fn with_stripes(mut self, on: bool) -> Turbo {
        self.stripes = on.then_some(Stripes::ROM);
        self
    }

    /// Average speed in bytes per second (as many ones as zeros).
    pub fn bytes_per_second(&self) -> f64 {
        3_500_000.0 / (8.0 * (self.zero as f64 + self.one as f64))
    }

    /// Speed relative to the ROM loader.
    pub fn factor(&self) -> f64 {
        (855.0 + 1710.0) / (self.zero as f64 + self.one as f64)
    }

    /// The loader constants, or why these timings cannot work.
    pub fn constants(&self) -> Result<Constants, TurboError> {
        let (z, o) = (self.zero as f64, self.one as f64);
        let bits = |total: f64, gap: f64| (total - gap - GAP_EDGE) / SAMPLE + 2.0;
        let n0 = bits(2.0 * z, GAP_BIT);
        let n1 = bits(2.0 * o, GAP_BIT);
        if z < MAX_GAP + SAMPLE + 10.0 {
            return Err(TurboError(format!(
                "zero pulse {} T is too short (the loader needs more than {} T)",
                self.zero,
                (MAX_GAP + SAMPLE + 10.0) as u32
            )));
        }
        if n1 - n0 < 6.0 {
            return Err(TurboError(format!(
                "zero ({}) and one ({}) pulses are too close to tell apart",
                self.zero, self.one
            )));
        }
        let mid = (n0 + n1) / 2.0;
        let timeout = (n1 + (n1 / 2.0).max(6.0)).ceil();
        let first_adj = ((GAP_FIRST - GAP_BIT) / SAMPLE).round();
        let flag_adj = ((GAP_FLAG - GAP_BIT) / SAMPLE).round();
        if timeout + first_adj > 250.0 {
            return Err(TurboError(format!("pulses too long for the turbo loader ({} T)", self.one)));
        }
        let bit = 256.0 - timeout - first_adj;
        let edge = |p: f64, gap: f64| ((p - gap) / SAMPLE + 1.0).max(1.0);
        let np = edge(self.pilot as f64, GAP_PILOT);
        let n_one = edge(o, GAP_PILOT);
        let ns = edge(self.sync1 as f64, GAP_SYNC);
        if (self.sync1 as f64 + self.sync2 as f64) < GAP_SYNC + 2.0 * SAMPLE + 40.0 {
            return Err(TurboError("sync pulses too short".into()));
        }
        if np < n_one.max(ns) + 8.0 {
            return Err(TurboError(format!(
                "pilot pulse {} T must be clearly longer than the one ({}) and sync ({}) pulses",
                self.pilot, self.one, self.sync1
            )));
        }
        if (self.pilot_pulses as u32) < PILOT_EDGES + 64 {
            return Err(TurboError(format!("at least {} pilot pulses needed", PILOT_EDGES + 64)));
        }
        let ptimeout = (np * 1.6).ceil().min(250.0);
        if np + 4.0 > ptimeout {
            return Err(TurboError(format!("pilot pulse {} T is too long", self.pilot)));
        }
        let p0 = 256.0 - ptimeout;
        let (pc, dc) = match self.stripes {
            Some(s) => (s.pilot, s.data),
            None => ((0, 0), (0, 0)),
        };
        Ok(Constants {
            bit: bit as u8,
            first: (bit + first_adj) as u8,
            flag: (bit + flag_adj) as u8,
            thresh: (bit + mid.floor()) as u8,
            pilot_b0: p0 as u8,
            pilot_lo: (p0 + ((np + n_one.max(ns)) / 2.0).round()) as u8,
            sync_hi: (p0 + ((np + ns) / 2.0).round()) as u8,
            pilot_n: PILOT_EDGES as u8,
            pilot_colours: pc,
            data_colours: dc,
            zero_samples: n0,
            one_samples: n1,
        })
    }
}

/// The loader's timing constants for one set of pulse timings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constants {
    pub bit: u8,
    pub first: u8,
    pub flag: u8,
    pub thresh: u8,
    pub pilot_b0: u8,
    pub pilot_lo: u8,
    pub sync_hi: u8,
    pub pilot_n: u8,
    pub pilot_colours: (u8, u8),
    pub data_colours: (u8, u8),
    /// Expected samples for a zero / one bit.
    pub zero_samples: f64,
    pub one_samples: f64,
}

impl Constants {
    /// `EQU` lines for `turbo.asm`. `border` (0-7) is used when there are
    /// no stripes.
    pub fn equs(&self, border: u8) -> String {
        let (p0, p1) = if self.pilot_colours == (0, 0) { (border, border) } else { self.pilot_colours };
        let (d0, d1) = if self.data_colours == (0, 0) { (border, border) } else { self.data_colours };
        format!(
            "TB_BIT equ {}\nTB_FIRST equ {}\nTB_FLAG equ {}\nTB_THRESH equ {}\nTB_PILOT_B0 equ {}\n\
             TB_PILOT_LO equ {}\nTB_SYNC_HI equ {}\nTB_PILOT_N equ {}\nTB_PILOT_C0 equ {}\n\
             TB_PILOT_STRIPE equ {}\nTB_DATA_C0 equ {}\nTB_DATA_C1 equ {}\nTB_DATA_STRIPE equ {}\n",
            self.bit,
            self.first,
            self.flag,
            self.thresh,
            self.pilot_b0,
            self.pilot_lo,
            self.sync_hi,
            self.pilot_n,
            p0,
            0x40 | (p0 ^ p1),
            d0,
            d1,
            0x40 | (d0 ^ d1),
        )
    }
}

/// Turbo timings the loader cannot handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurboError(pub String);

impl fmt::Display for TurboError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Source of the turbo loader (labels `tload`, `tbyte`, `tedge`); needs the
/// `EQU`s from [`Constants::equs`].
pub const TURBO_LOADER: &str = include_str!("asm/turbo.asm");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_valid() {
        for t in [Turbo::x2(), Turbo::x3(), Turbo::speed(1.0), Turbo::speed(3.4)] {
            let c = t.constants().unwrap();
            eprintln!("{:.1}x zero {} one {}: {c:?}", t.factor(), t.zero, t.one);
            assert!(c.bit < c.thresh && c.thresh < 255 && c.first > c.bit, "{t:?}: {c:?}");
            assert!(c.pilot_b0 < c.sync_hi && c.sync_hi <= c.pilot_lo, "{t:?}: {c:?}");
        }
        assert!(Turbo::speed(5.0).constants().is_err());
        assert!((Turbo::x3().factor() - 3.0).abs() < 0.01);
    }
}
