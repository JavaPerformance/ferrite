//! The signal generator: walks the blocks (following TZX flow control) and
//! emits *segments*, a level held for a duration. The EAR level changes
//! where two consecutive segments differ. The generator is a small `Clone`
//! value without heap data, so the player can look ahead on a copy.
//!
//! Level rules (TZX terms; see the README):
//! - `cur` is the level the next ordinary pulse is played at; every pulse
//!   toggles it. It starts low.
//! - `last` is the level actually output by the most recent pulse; the 0x19
//!   polarity flags are relative to it ("opposite" = make an edge).
//! - A pause first holds `cur` for 1 ms if it is high, then low; afterwards
//!   `cur` is low, so the next pulse continues the low level (no edge).
//! - Direct recordings and CSW data leave `cur` at the last level played.
//! - When the tape stops or ends the output becomes `cur`, so the last
//!   pulse of a block is terminated by an edge: if that pulse was low
//!   (`cur` high), the high level is held for 1 ms first (as a pause does:
//!   "the last edge is finished by at least 1 ms of the opposite level"),
//!   then the tape stops low (a stopped tape gives no signal). Without that,
//!   a block whose last pulse is low followed by the end of the tape or a
//!   stop point lost its final edge and a loader could not read the last
//!   bit.

use crate::Tape;
use crate::block::{Block, DataBlock, GdbBlock, PzxData, RleBlock, T35, bit_at};

/// Segment flag: first segment of its block.
pub(crate) const FIRST: u8 = 1;
/// Segment flag: part of a pause (silence between blocks).
pub(crate) const PAUSE: u8 = 2;

/// Maximum nesting of loops and of calls.
const NEST: usize = 16;
/// Consecutive state changes without output after which the tape is
/// considered to be in an endless zero-time loop (e.g. a jump to itself).
const IDLE_LIMIT: u32 = 1 << 21;

/// A segment in CPU T-states, or a stop/end point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ev {
    Seg { level: bool, dur: u64, flags: u8 },
    Stop,
    End,
}

/// A segment in source units (`base` Hz), or a stop/end point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Raw {
    Seg {
        level: bool,
        dur: u64,
        base: u32,
        flags: u8,
    },
    Stop,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Enter,
    Done,
    /// Pause start (ms).
    Pause1(u16),
    /// Low part of a pause (T-states).
    Pause2(u64),
    Pilot(u32),
    Sync1,
    Sync2,
    /// Bit index, second pulse of the bit.
    Bits(u64, bool),
    Tone(u32),
    Pulses(usize),
    Direct(u64),
    Rle(usize),
    /// PRLE entry, repetition, pulse.
    GdbPilot(usize, u32, u16),
    /// Symbol, pulse.
    GdbData(u64, u16),
    /// Entry, repetition.
    PzxPuls(usize, u32),
    /// Bit, pulse.
    PzxBits(u64, u16),
    PzxTail,
    PzxPause,
}

#[derive(Clone, Debug)]
pub(crate) struct Gen {
    /// Block being played (== number of blocks at the end).
    pub block: usize,
    st: St,
    /// Level of the next ordinary pulse; also the idle output level.
    pub cur: bool,
    /// Level of the most recent non-empty pulse.
    last: bool,
    /// Level of the first pulse of the current RLE block.
    rle_level: bool,
    /// The next segment is the first of its block.
    first: bool,
    /// (first block of the loop body, repetitions left).
    loops: [(u32, u16); NEST],
    nloops: usize,
    /// (call block, index of the sequence being played).
    calls: [(u32, u16); NEST],
    ncalls: usize,
    pub is_48k: bool,
    /// A stop point was reached right after a low pulse: the closing 1 ms
    /// high segment has been given, the stop comes next.
    held_stop: bool,
    idle: u32,
    /// CPU clock in mHz.
    cpu_milli: u64,
    /// Denominator of the time scaling (source rate in mHz) and the
    /// fractional CPU T-state carried between segments, in 1/den units.
    den: u64,
    frac: u64,
}

impl Gen {
    pub fn new(cpu_milli: u64, is_48k: bool) -> Self {
        Gen {
            block: 0,
            st: St::Enter,
            cur: false,
            last: false,
            rle_level: false,
            first: false,
            loops: [(0, 0); NEST],
            nloops: 0,
            calls: [(0, 0); NEST],
            ncalls: 0,
            is_48k,
            held_stop: false,
            idle: 0,
            cpu_milli,
            den: T35 as u64 * 1000,
            frac: 0,
        }
    }

    /// Pilot pulses still to come after the current one, while a data
    /// block's pilot tone plays (`None` elsewhere, the last pilot pulse
    /// included).
    pub(crate) fn pilot_left(&self) -> Option<u32> {
        match self.st {
            St::Pilot(left) => Some(left),
            _ => None,
        }
    }

    /// Between two bits of a data block (a standard, turbo, pure data or
    /// PZX DATA block): how many have been played.
    pub(crate) fn bits_played(&self) -> Option<u64> {
        match self.st {
            St::Bits(i, false) | St::PzxBits(i, 0) => Some(i),
            _ => None,
        }
    }

    /// The current block's signal has ended (its pause, if any, is next).
    pub(crate) fn signal_over(&self) -> bool {
        matches!(self.st, St::Pause1(_) | St::Pause2(_) | St::Done)
    }

    /// Position at the start of `block` with a fresh signal state.
    pub fn seek(&mut self, block: usize) {
        *self = Gen {
            block,
            ..Gen::new(self.cpu_milli, self.is_48k)
        };
    }

    pub fn cpu_milli(&self) -> u64 {
        self.cpu_milli
    }

    pub fn set_cpu_milli(&mut self, m: u64) {
        self.cpu_milli = m;
    }

    /// Next segment in CPU T-states.
    pub fn next(&mut self, t: &Tape) -> Ev {
        match self.next_raw(t) {
            Raw::Seg {
                level,
                dur,
                base,
                flags,
            } => Ev::Seg {
                level,
                dur: self.scale(dur, base),
                flags,
            },
            Raw::Stop => Ev::Stop,
            Raw::End => Ev::End,
        }
    }

    /// Exact rational scaling `dur * cpu_hz / base` with the remainder
    /// carried to the next segment, so edge times never drift.
    fn scale(&mut self, dur: u64, base: u32) -> u64 {
        let den = base as u64 * 1000;
        if den != self.den {
            self.frac = (self.frac as u128 * den as u128 / self.den as u128) as u64;
            self.den = den;
        }
        if self.cpu_milli == den {
            return dur;
        }
        let total = dur as u128 * self.cpu_milli as u128 + self.frac as u128;
        self.frac = (total % den as u128) as u64;
        (total / den as u128).min(u64::MAX as u128) as u64
    }

    /// Next segment in source units. Never returns a zero-length segment.
    pub fn next_raw(&mut self, t: &Tape) -> Raw {
        if std::mem::take(&mut self.held_stop) {
            return Raw::Stop;
        }
        loop {
            if let Some(r) = self.step(t) {
                self.idle = 0;
                if matches!(r, Raw::Stop | Raw::End) && self.cur && !self.last {
                    // Finish the last pulse (see the level rules above).
                    self.cur = false;
                    self.last = true;
                    self.held_stop = r == Raw::Stop;
                    let first = std::mem::replace(&mut self.first, false);
                    let seg = self.seg(true, T35 as u64 / 1000, T35, PAUSE);
                    self.first = first;
                    return seg;
                }
                return r;
            }
            self.idle += 1;
            if self.idle > IDLE_LIMIT {
                self.block = t.blocks.len();
                self.st = St::Enter;
                self.idle = 0;
                return Raw::End;
            }
        }
    }

    /// Run to the end of the current block (including its pause), without
    /// producing time, so that the generator is at the start of whatever
    /// block follows.
    pub fn finish_block(&mut self, t: &Tape) {
        let b = self.block;
        let mut guard: u64 = 0;
        while self.block == b && b < t.blocks.len() {
            self.step(t);
            guard += 1;
            if guard > 1 << 36 {
                self.block = t.blocks.len();
                self.st = St::Enter;
            }
        }
    }

    /// Run to the end of the current block's signal, stopping where its
    /// pause (if any) begins, without producing time.
    pub fn finish_signal(&mut self, t: &Tape) {
        let b = self.block;
        let mut guard: u64 = 0;
        while self.block == b
            && b < t.blocks.len()
            && !matches!(self.st, St::Pause1(_) | St::Pause2(_) | St::Done)
        {
            self.step(t);
            guard += 1;
            if guard > 1 << 36 {
                self.block = t.blocks.len();
                self.st = St::Enter;
            }
        }
    }

    fn next_block(&mut self) {
        self.block += 1;
        self.st = St::Enter;
    }

    fn goto(&mut self, b: usize) {
        self.block = b;
        self.st = St::Enter;
    }

    fn goto_rel(&mut self, from: usize, off: i16, n: usize) {
        let target = from as i64 + off as i64;
        self.goto(if (0..=n as i64).contains(&target) {
            target as usize
        } else {
            n
        });
    }

    #[inline]
    fn seg(&mut self, level: bool, dur: u64, base: u32, flags: u8) -> Raw {
        let flags = if self.first {
            self.first = false;
            flags | FIRST
        } else {
            flags
        };
        Raw::Seg {
            level,
            dur,
            base,
            flags,
        }
    }

    /// An ordinary pulse: played at `cur`, which then toggles. A zero-length
    /// pulse produces nothing but still toggles the level.
    #[inline]
    fn pulse(&mut self, d: u32) -> Option<Raw> {
        let l = self.cur;
        self.cur = !l;
        if d == 0 {
            return None;
        }
        self.last = l;
        Some(self.seg(l, d as u64, T35, 0))
    }

    /// First level of a 0x19 symbol.
    fn polarity(&self, flags: u8) -> bool {
        match flags & 3 {
            0 => !self.last,
            1 => self.last,
            2 => false,
            _ => true,
        }
    }

    fn end_with_pause(&mut self, ms: u16) {
        self.st = if ms == 0 { St::Done } else { St::Pause1(ms) };
    }

    /// One state transition; `Some` when it produced output.
    fn step(&mut self, t: &Tape) -> Option<Raw> {
        let n = t.blocks.len();
        let Some(block) = t.blocks.get(self.block) else {
            return Some(Raw::End);
        };
        match self.st {
            St::Enter => return self.enter(t, n),
            St::Done => {
                self.next_block();
                return None;
            }
            St::Pause1(ms) => {
                let total = ms as u64 * (T35 as u64 / 1000);
                return if self.cur {
                    let hi = total.min(T35 as u64 / 1000);
                    self.st = St::Pause2(total - hi);
                    self.last = true;
                    Some(self.seg(true, hi, T35, PAUSE))
                } else {
                    self.st = St::Pause2(total);
                    None
                };
            }
            St::Pause2(rest) => {
                self.cur = false;
                self.st = St::Done;
                if rest == 0 {
                    return None;
                }
                self.last = false;
                return Some(self.seg(false, rest, T35, PAUSE));
            }
            _ => {}
        }
        match block {
            Block::Data(d) => self.step_data(d),
            Block::Tone { pulse, .. } => match self.st {
                St::Tone(0) => {
                    self.st = St::Done;
                    None
                }
                St::Tone(left) => {
                    self.st = St::Tone(left - 1);
                    self.pulse(*pulse as u32)
                }
                _ => self.abandon(),
            },
            Block::Pulses(p) => match self.st {
                St::Pulses(i) if i < p.len() => {
                    self.st = St::Pulses(i + 1);
                    self.pulse(p[i] as u32)
                }
                _ => {
                    self.st = St::Done;
                    None
                }
            },
            Block::Direct {
                tps,
                pause_ms,
                samples,
                data,
            } => self.step_direct(*tps, *pause_ms, *samples, data),
            Block::Rle(r) => self.step_rle(r),
            Block::Gdb(g) => self.step_gdb(g),
            Block::PzxPulses(p) => match self.st {
                St::PzxPuls(e, rep) => {
                    let Some(&(count, dur)) = p.get(e) else {
                        self.st = St::Done;
                        return None;
                    };
                    if dur == 0 {
                        // Zero-length pulses only flip the level.
                        if count & 1 == 1 {
                            self.cur = !self.cur;
                        }
                        self.st = St::PzxPuls(e + 1, 0);
                        return None;
                    }
                    if rep >= count {
                        self.st = St::PzxPuls(e + 1, 0);
                        return None;
                    }
                    self.st = St::PzxPuls(e, rep + 1);
                    self.pulse(dur)
                }
                _ => self.abandon(),
            },
            Block::PzxData(d) => self.step_pzx_data(d),
            Block::PzxPause { dur, level } => {
                self.st = St::Done;
                self.cur = *level;
                self.last = *level;
                Some(self.seg(*level, *dur as u64, T35, PAUSE))
            }
            _ => self.abandon(),
        }
    }

    /// A state that does not belong to the block: move on.
    fn abandon(&mut self) -> Option<Raw> {
        self.st = St::Done;
        None
    }

    fn enter(&mut self, t: &Tape, n: usize) -> Option<Raw> {
        let here = self.block;
        self.first = true;
        match &t.blocks[here] {
            Block::Data(d) => {
                self.st = match (d.has_leader, d.pilot_count) {
                    (true, 0) => St::Sync1,
                    (true, c) => St::Pilot(c as u32),
                    (false, _) => St::Bits(0, false),
                };
            }
            Block::Tone { pulse, count } => {
                if *pulse == 0 {
                    if count & 1 == 1 {
                        self.cur = !self.cur;
                    }
                    self.st = St::Done;
                } else {
                    self.st = St::Tone(*count as u32);
                }
            }
            Block::Pulses(_) => self.st = St::Pulses(0),
            Block::Direct { .. } => self.st = St::Direct(0),
            Block::Rle(r) => {
                if let Some(l) = r.initial {
                    self.cur = l;
                }
                self.rle_level = self.cur;
                self.st = St::Rle(0);
            }
            Block::Gdb(g) => {
                self.st = if g.prle.is_empty() {
                    St::GdbData(0, 0)
                } else {
                    St::GdbPilot(0, 0, 0)
                }
            }
            Block::Pause(0) => {
                self.next_block();
                return Some(Raw::Stop);
            }
            Block::Pause(ms) => self.st = St::Pause1(*ms),
            Block::LoopStart(count) => {
                if self.nloops < NEST {
                    self.loops[self.nloops] = ((here + 1) as u32, (*count).max(1));
                    self.nloops += 1;
                }
                self.next_block();
            }
            Block::LoopEnd => {
                if self.nloops > 0 {
                    let top = &mut self.loops[self.nloops - 1];
                    top.1 -= 1;
                    if top.1 > 0 {
                        let start = top.0 as usize;
                        self.goto(start);
                        return None;
                    }
                    self.nloops -= 1;
                }
                self.next_block();
            }
            Block::Jump(0) => self.next_block(),
            Block::Jump(off) => self.goto_rel(here, *off, n),
            Block::Call(offs) => {
                if offs.is_empty() || self.ncalls >= NEST {
                    self.next_block();
                } else {
                    self.calls[self.ncalls] = (here as u32, 0);
                    self.ncalls += 1;
                    self.goto_rel(here, offs[0], n);
                }
            }
            Block::Return => {
                if self.ncalls == 0 {
                    self.next_block();
                    return None;
                }
                let (cb, i) = self.calls[self.ncalls - 1];
                let cb = cb as usize;
                let next = i as usize + 1;
                match &t.blocks[cb] {
                    Block::Call(offs) if next < offs.len() => {
                        self.calls[self.ncalls - 1].1 = next as u16;
                        self.goto_rel(cb, offs[next], n);
                    }
                    _ => {
                        self.ncalls -= 1;
                        self.goto(cb + 1);
                    }
                }
            }
            Block::Stop48k => {
                self.next_block();
                if self.is_48k {
                    return Some(Raw::Stop);
                }
            }
            Block::Stop => {
                self.next_block();
                return Some(Raw::Stop);
            }
            Block::SetLevel(l) => {
                self.cur = *l;
                self.last = *l;
                self.next_block();
            }
            Block::PzxPulses(_) => {
                // PZX: every pulse sequence starts low.
                self.cur = false;
                self.st = St::PzxPuls(0, 0);
            }
            Block::PzxData(d) => {
                self.cur = d.initial;
                self.st = St::PzxBits(0, 0);
            }
            Block::PzxPause { dur: 0, .. } => self.next_block(),
            Block::PzxPause { .. } => self.st = St::PzxPause,
            Block::Info => self.next_block(),
        }
        None
    }

    fn step_data(&mut self, d: &DataBlock) -> Option<Raw> {
        match self.st {
            St::Pilot(left) => {
                self.st = if left > 1 {
                    St::Pilot(left - 1)
                } else {
                    St::Sync1
                };
                self.pulse(d.pilot as u32)
            }
            St::Sync1 => {
                self.st = St::Sync2;
                self.pulse(d.sync1 as u32)
            }
            St::Sync2 => {
                self.st = St::Bits(0, false);
                self.pulse(d.sync2 as u32)
            }
            St::Bits(i, second) => {
                if i >= d.total_bits() {
                    self.end_with_pause(d.pause_ms);
                    return None;
                }
                let len = if d.bit(i) { d.one } else { d.zero };
                self.st = if second {
                    St::Bits(i + 1, false)
                } else {
                    St::Bits(i, true)
                };
                self.pulse(len as u32)
            }
            _ => self.abandon(),
        }
    }

    fn step_direct(&mut self, tps: u16, pause_ms: u16, samples: u64, data: &[u8]) -> Option<Raw> {
        let St::Direct(i) = self.st else {
            return self.abandon();
        };
        if i >= samples {
            self.end_with_pause(pause_ms);
            return None;
        }
        // One segment per run of equal samples.
        let level = bit_at(data, i);
        let fill = if level { 0xFF } else { 0x00 };
        let mut j = i + 1;
        while j < samples {
            if j & 7 == 0 && j + 8 <= samples && data[(j >> 3) as usize] == fill {
                j += 8;
                continue;
            }
            if bit_at(data, j) != level {
                break;
            }
            j += 1;
        }
        self.st = St::Direct(j);
        self.cur = level;
        let dur = (j - i) * tps as u64;
        if dur == 0 {
            return None;
        }
        self.last = level;
        Some(self.seg(level, dur, T35, 0))
    }

    fn step_rle(&mut self, r: &RleBlock) -> Option<Raw> {
        let St::Rle(i) = self.st else {
            return self.abandon();
        };
        let n = r.pulses.len();
        if i >= n {
            // CSW data leaves the level at the last level played.
            if n > 0 {
                self.cur = self.rle_level ^ ((n - 1) & 1 == 1);
            }
            self.end_with_pause(r.pause_ms);
            return None;
        }
        let level = self.rle_level ^ (i & 1 == 1);
        self.st = St::Rle(i + 1);
        let d = r.pulses[i];
        if d == 0 {
            return None;
        }
        self.last = level;
        Some(self.seg(level, d as u64, r.rate, 0))
    }

    fn step_gdb(&mut self, g: &GdbBlock) -> Option<Raw> {
        match self.st {
            St::GdbPilot(e, rep, p) => {
                let Some(&(sym, reps)) = g.prle.get(e) else {
                    self.st = St::GdbData(0, 0);
                    return None;
                };
                if rep >= reps as u32 {
                    self.st = St::GdbPilot(e + 1, 0, 0);
                    return None;
                }
                let s = &g.pilot_syms[sym as usize];
                if p == 0 {
                    self.cur = self.polarity(s.flags);
                }
                let Some(&len) = s.pulses.get(p as usize) else {
                    self.st = St::GdbPilot(e, rep + 1, 0);
                    return None;
                };
                self.st = St::GdbPilot(e, rep, p + 1);
                self.pulse(len as u32)
            }
            St::GdbData(s, p) => {
                if s >= g.totd as u64 {
                    self.end_with_pause(g.pause_ms);
                    return None;
                }
                let Some(sym) = g.data_syms.get(g.symbol(s)) else {
                    self.st = St::GdbData(s + 1, 0);
                    return None;
                };
                if p == 0 {
                    self.cur = self.polarity(sym.flags);
                }
                let Some(&len) = sym.pulses.get(p as usize) else {
                    self.st = St::GdbData(s + 1, 0);
                    return None;
                };
                self.st = St::GdbData(s, p + 1);
                self.pulse(len as u32)
            }
            _ => self.abandon(),
        }
    }

    fn step_pzx_data(&mut self, d: &PzxData) -> Option<Raw> {
        match self.st {
            St::PzxBits(i, p) => {
                if i >= d.bits as u64 {
                    self.st = St::PzxTail;
                    return None;
                }
                let seq = if bit_at(&d.data, i) { &d.s1 } else { &d.s0 };
                let Some(&len) = seq.get(p as usize) else {
                    self.st = St::PzxBits(i + 1, 0);
                    return None;
                };
                self.st = St::PzxBits(i, p + 1);
                self.pulse(len as u32)
            }
            St::PzxTail => {
                self.st = St::Done;
                if d.tail == 0 {
                    None
                } else {
                    self.pulse(d.tail as u32)
                }
            }
            _ => self.abandon(),
        }
    }
}
