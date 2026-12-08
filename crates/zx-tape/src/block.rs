//! The format-independent block representation the generator plays.

/// The time base of TZX/PZX timings: T-states of a 3.5 MHz Z80.
pub(crate) const T35: u32 = 3_500_000;

/// Standard ROM timings (SA-BYTES / LD-BYTES).
pub(crate) const ROM_PILOT: u16 = 2168;
pub(crate) const ROM_SYNC1: u16 = 667;
pub(crate) const ROM_SYNC2: u16 = 735;
pub(crate) const ROM_ZERO: u16 = 855;
pub(crate) const ROM_ONE: u16 = 1710;
pub(crate) const ROM_PILOT_HEADER: u16 = 8063;
pub(crate) const ROM_PILOT_DATA: u16 = 3223;

/// A pilot tone, two sync pulses and data bits (two equal pulses per bit,
/// most significant bit first), then a pause: TAP blocks and TZX 0x10, 0x11
/// and 0x14 (which has no pilot and no sync).
#[derive(Clone, Debug)]
pub(crate) struct DataBlock {
    pub pilot: u16,
    pub pilot_count: u16,
    pub sync1: u16,
    pub sync2: u16,
    pub zero: u16,
    pub one: u16,
    /// Bits used in the last byte (1..=8).
    pub used_bits: u8,
    pub pause_ms: u16,
    /// Pilot tone and sync pulses present (false for TZX 0x14).
    pub has_leader: bool,
    /// Timings the ROM loader accepts: the block can be trap-loaded.
    pub rom: bool,
    pub data: Vec<u8>,
}

impl DataBlock {
    /// A block with the timings SA-BYTES produces (TAP, TZX 0x10).
    pub fn standard(data: Vec<u8>, pause_ms: u16) -> Self {
        let header = data.first().is_none_or(|&f| f < 0x80);
        DataBlock {
            pilot: ROM_PILOT,
            pilot_count: if header {
                ROM_PILOT_HEADER
            } else {
                ROM_PILOT_DATA
            },
            sync1: ROM_SYNC1,
            sync2: ROM_SYNC2,
            zero: ROM_ZERO,
            one: ROM_ONE,
            used_bits: 8,
            pause_ms,
            has_leader: true,
            rom: !data.is_empty(),
            data,
        }
    }

    pub fn total_bits(&self) -> u64 {
        match self.data.len() {
            0 => 0,
            n => (n as u64 - 1) * 8 + self.used_bits as u64,
        }
    }

    #[inline]
    pub fn bit(&self, i: u64) -> bool {
        bit_at(&self.data, i)
    }
}

#[inline]
pub(crate) fn bit_at(data: &[u8], i: u64) -> bool {
    data[(i >> 3) as usize] & (0x80 >> (i & 7)) != 0
}

/// Pulses of alternating level, lengths in units of `1 / rate` seconds: CSW
/// files, TZX 0x18 and WAV files (converted to edges at load time).
#[derive(Clone, Debug)]
pub(crate) struct RleBlock {
    /// Time base of `pulses` in Hz.
    pub rate: u32,
    pub pause_ms: u16,
    /// Level of the first pulse; `None` (TZX 0x18) = the current level.
    pub initial: Option<bool>,
    pub pulses: Vec<u32>,
}

/// One symbol of a TZX 0x19 alphabet.
#[derive(Clone, Debug)]
pub(crate) struct Symbol {
    /// Bits 0-1: 0 = opposite of the current level, 1 = same level,
    /// 2 = force low, 3 = force high.
    pub flags: u8,
    /// Pulse lengths, cut at the first zero after the first pulse.
    pub pulses: Vec<u16>,
}

/// TZX 0x19 generalized data block.
#[derive(Clone, Debug)]
pub(crate) struct GdbBlock {
    pub pause_ms: u16,
    pub pilot_syms: Vec<Symbol>,
    /// Pilot/sync stream: (symbol, repetitions).
    pub prle: Vec<(u8, u16)>,
    pub data_syms: Vec<Symbol>,
    /// Number of data symbols.
    pub totd: u32,
    /// Bits per data symbol.
    pub nb: u8,
    pub data: Vec<u8>,
}

impl GdbBlock {
    #[inline]
    pub fn symbol(&self, s: u64) -> usize {
        let start = s * self.nb as u64;
        let mut v = 0usize;
        for k in 0..self.nb as u64 {
            v = v << 1 | bit_at(&self.data, start + k) as usize;
        }
        v
    }
}

/// PZX DATA block.
#[derive(Clone, Debug)]
pub(crate) struct PzxData {
    pub initial: bool,
    pub bits: u32,
    pub tail: u16,
    pub s0: Vec<u16>,
    pub s1: Vec<u16>,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug)]
pub(crate) enum Block {
    /// TAP, TZX 0x10, 0x11, 0x14.
    Data(DataBlock),
    /// TZX 0x12.
    Tone { pulse: u16, count: u16 },
    /// TZX 0x13.
    Pulses(Vec<u16>),
    /// TZX 0x15: one bit per sample, 1 = high.
    Direct {
        tps: u16,
        pause_ms: u16,
        samples: u64,
        data: Vec<u8>,
    },
    /// CSW file, TZX 0x18, WAV file.
    Rle(RleBlock),
    /// TZX 0x19.
    Gdb(Box<GdbBlock>),
    /// TZX 0x20 (0 = stop the tape).
    Pause(u16),
    /// TZX 0x24 with its repeat count.
    LoopStart(u16),
    /// TZX 0x25.
    LoopEnd,
    /// TZX 0x23, relative.
    Jump(i16),
    /// TZX 0x26, relative offsets.
    Call(Vec<i16>),
    /// TZX 0x27.
    Return,
    /// TZX 0x2A, PZX STOP with flag 1.
    Stop48k,
    /// PZX STOP with flag 0.
    Stop,
    /// TZX 0x2B.
    SetLevel(bool),
    /// PZX PULS: (repeat count, duration).
    PzxPulses(Vec<(u32, u32)>),
    /// PZX DATA.
    PzxData(Box<PzxData>),
    /// PZX PAUS.
    PzxPause { dur: u32, level: bool },
    /// No signal: texts, groups, archive info, glue, unknown blocks...
    Info,
}

/// A run of blocks the ROM's LD-BYTES could read, delivered at once by a
/// ROM trap: a TAP/0x10/ROM-timed 0x11 block, or a PZX PULS (standard
/// pilot and sync) + DATA (+ PAUS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TrapUnit {
    pub data_block: usize,
    pub last_block: usize,
}

/// True if `v` is within `pct` percent of `nominal`.
pub(crate) fn near(v: u32, nominal: u32, pct: u32) -> bool {
    (v as i64 - nominal as i64).unsigned_abs() * 100 <= nominal as u64 * pct as u64
}

/// The ROM loader's tolerance as used for trap-loading turbo blocks: pilot,
/// zero and one within 10 % of the ROM values, the sync pulses within 20 %,
/// at least 256 pilot pulses and all 8 bits of the last byte used. (LD-BYTES
/// itself accepts more: it splits 0 from 1 at about 2200 T per bit pair.)
pub(crate) fn rom_timings(
    pilot: u16,
    pilot_count: u32,
    sync1: u16,
    sync2: u16,
    zero: u16,
    one: u16,
) -> bool {
    near(pilot as u32, ROM_PILOT as u32, 10)
        && pilot_count >= 256
        && near(sync1 as u32, ROM_SYNC1 as u32, 20)
        && near(sync2 as u32, ROM_SYNC2 as u32, 20)
        && near(zero as u32, ROM_ZERO as u32, 10)
        && near(one as u32, ROM_ONE as u32, 10)
}

pub(crate) fn find_traps(blocks: &[Block]) -> Vec<Option<TrapUnit>> {
    let mut traps = vec![None; blocks.len()];
    for (i, b) in blocks.iter().enumerate() {
        match b {
            Block::Data(d) if d.rom && !d.data.is_empty() => {
                traps[i] = Some(TrapUnit {
                    data_block: i,
                    last_block: i,
                });
            }
            Block::PzxPulses(p) if pzx_rom_leader(p) => {
                if let Some(Block::PzxData(d)) = blocks.get(i + 1)
                    && pzx_rom_data(d)
                {
                    let last = if matches!(blocks.get(i + 2), Some(Block::PzxPause { .. })) {
                        i + 2
                    } else {
                        i + 1
                    };
                    traps[i] = Some(TrapUnit {
                        data_block: i + 1,
                        last_block: last,
                    });
                }
            }
            _ => {}
        }
    }
    traps
}

/// A PZX PULS block that is a ROM pilot tone and the two sync pulses.
fn pzx_rom_leader(p: &[(u32, u32)]) -> bool {
    let n = p.len();
    if n < 3 {
        return false;
    }
    let (c1, s1) = p[n - 2];
    let (c2, s2) = p[n - 1];
    let pilot = &p[..n - 2];
    let count: u64 = pilot.iter().map(|&(c, _)| c as u64).sum();
    let pilot_len = pilot.iter().find(|&&(c, _)| c > 0).map_or(0, |&(_, d)| d);
    c1 == 1
        && c2 == 1
        && pilot.iter().all(|&(c, d)| c == 0 || d == pilot_len)
        && rom_timings(
            pilot_len.min(65535) as u16,
            count.min(u32::MAX as u64) as u32,
            s1.min(65535) as u16,
            s2.min(65535) as u16,
            ROM_ZERO,
            ROM_ONE,
        )
}

/// A PZX DATA block with ROM bit encodings and whole bytes.
fn pzx_rom_data(d: &PzxData) -> bool {
    d.bits >= 8
        && d.bits.is_multiple_of(8)
        && d.s0.len() == 2
        && d.s1.len() == 2
        && d.s0[0] == d.s0[1]
        && d.s1[0] == d.s1[1]
        && rom_timings(ROM_PILOT, 256, ROM_SYNC1, ROM_SYNC2, d.s0[0], d.s1[0])
}
