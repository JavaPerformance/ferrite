//! AY-3-8910/8912 and YM2149 programmable sound generator.
//!
//! # Model
//!
//! All generators advance on a common *tick* of 8 AY clocks (16 CPU
//! T-states with the usual divider of 2), the rate of the tone counters:
//!
//! * Tone: a 12-bit counter per channel; each tick it counts up and when it
//!   reaches the period (0 behaves as 1) it resets and toggles the channel's
//!   flip-flop: f = AY clock / (16 * period). Lowering the period below the
//!   current count toggles on the next tick (counter compares `>=`).
//! * Noise: a 17-bit LFSR (input = bit 0 XOR bit 3, shifted in at bit 16,
//!   output = bit 0, polynomial x^17 + x^3 + 1, period 131071) shifted every
//!   `2 * period` ticks (5-bit period, 0 behaves as 1), i.e. its counter
//!   runs at half the tone rate.
//! * Envelope: a 16-bit period counter (0 behaves as 1) that moves a 5-bit
//!   position each `period` ticks: 32 steps per ramp. The AY's 4-bit DAC
//!   uses the top 4 bits, so it has 16 audible steps of `2 * period` ticks
//!   each (one ramp = 256 * period AY clocks, as in the datasheet); the
//!   YM2149 has all 32. Shapes follow R13's CONTINUE/ATTACK/ALTERNATE/HOLD
//!   bits; writing R13 restarts the envelope (counter and position).
//! * Mixer: per channel, `(tone | tone_disable) & (noise | noise_disable)`
//!   gates the level (R8-R10 volume, or the envelope when bit 4 is set).
//!   R7 bits 6-7 (I/O direction) do not affect sound.
//!
//! This is ayumi's model (Peter Sovietov, MIT License); the LFSR taps and
//! the register read-back masks also agree with MAME's notes on tested
//! chips (`ay8910.cpp`).
//!
//! # Output
//!
//! The chip never generates samples. It runs event to event: from the
//! current state it computes how many ticks pass before the next generator
//! that can change the output fires, advances everything by that many ticks
//! at once, and, if the output changed, adds the difference to the left and
//! right [`Blip`]s at that exact CPU T-state. Generators that cannot be heard
//! (channel silent or the generator masked in the mixer) are still advanced,
//! arithmetically in a few operations (the LFSR 14 bits per step), so that
//! their phase is right when they become audible, but they never cost an
//! event.
//! A silent chip therefore costs a handful of operations per frame.
//!
//! Register writes take effect at their T-state: volume and mixer changes
//! change the output immediately; period changes are seen at the next tick.
//!
//! Ultrasonic tones (periods 0-4 at 48 kHz) are synthesised exactly, one
//! event per toggle, at most one event per tick (~4.4k per frame): averaging
//! them would lose the real transients that a level change on such a
//! channel produces (up to -41 dBFS, depending on the tone's phase).
//!
//! # Levels and panning
//!
//! Channel levels come from ayumi's DAC tables (see `tables.rs`; AY: 16
//! levels, YM: 32), scaled so that at
//! volume 1.0 three channels at maximum sum to half of full scale on each
//! side in mono.
//!
//! Panning uses a constant-power law (left = cos(p pi/2), right =
//! sin(p pi/2), p = 0 hard left .. 1 hard right). The centre channel sits
//! at p = 0.5 (0.707 each side). The side channels sit at
//! p = 0.5 -/+ separation/2; the default separation 0.6 puts them at
//! 0.2 / 0.8: 0.951 on their own side, 0.309 (-9.8 dB) on the other, so the
//! stereo image is clear without the hard-panned fatigue of real
//! "ABC" add-ons on headphones. See [`Ay::set_separation`].

use crate::blip::Blip;
use crate::tables::{AY_DAC, YM_DAC};
use crate::{AyChip, StereoMode};

/// AY clocks per generator tick (the tone prescaler).
const TICK_AY_CLOCKS: u64 = 8;
/// Period of the 17-bit maximal-length LFSR.
const LFSR_PERIOD: u64 = (1 << 17) - 1;
/// Default stereo separation for [`Ay::set_separation`].
pub const DEFAULT_SEPARATION: f32 = 0.6;

/// Bits that exist in each register on the AY-3-8910/8912; the rest read 0.
const AY_MASK: [u8; 16] = [
    0xFF, 0x0F, 0xFF, 0x0F, 0xFF, 0x0F, 0x1F, 0xFF, 0x1F, 0x1F, 0x1F, 0xFF, 0xFF, 0x0F, 0xFF, 0xFF,
];

/// Receiver of output changes (the two blips, or a recorder in tests).
pub(crate) trait Sink {
    fn add(&mut self, t: u32, left: i32, right: i32);
}

struct BlipPair<'a> {
    left: &'a mut Blip,
    right: &'a mut Blip,
}

impl Sink for BlipPair<'_> {
    #[inline]
    fn add(&mut self, t: u32, left: i32, right: i32) {
        self.left.add_delta(t, left);
        self.right.add_delta(t, right);
    }
}

/// A period counter in ticks, with the "ticks until it fires" cached.
#[derive(Clone, Copy, Debug)]
struct Counter {
    period: u32,
    /// Ticks since it last fired (may exceed `period` after the period was
    /// lowered; it then fires on the next tick).
    count: u32,
    /// Ticks until it next fires, >= 1.
    left: u32,
}

impl Counter {
    fn new(period: u32) -> Self {
        let period = period.max(1);
        Counter {
            period,
            count: 0,
            left: period,
        }
    }

    fn set_period(&mut self, period: u32) {
        self.period = period.max(1);
        self.left = if self.count >= self.period {
            1
        } else {
            self.period - self.count
        };
    }

    fn restart(&mut self) {
        self.count = 0;
        self.left = self.period;
    }

    /// Advances `n` ticks; returns how many times the counter fired.
    #[inline]
    fn advance(&mut self, n: u64) -> u64 {
        if n < self.left as u64 {
            self.left -= n as u32;
            self.count += n as u32;
            return 0;
        }
        let m = n - self.left as u64;
        if m == 0 {
            self.count = 0;
            self.left = self.period;
            return 1;
        }
        let p = self.period as u64;
        let rem = (m % p) as u32;
        self.count = rem;
        self.left = self.period - rem;
        1 + m / p
    }
}

#[inline]
fn lfsr_step(s: u32) -> u32 {
    (s >> 1) | (((s ^ (s >> 3)) & 1) << 16)
}

/// Shifts the noise LFSR `k` times.
fn lfsr_advance(mut s: u32, k: u64) -> u32 {
    let mut k = k % LFSR_PERIOD;
    // s holds sequence bits b[n..n+17] (bit i = b[n+i]) and
    // b[n+17+j] = b[n+j] ^ b[n+3+j]; for j < 14 both inputs are in s.
    while k >= 14 {
        let new = (s ^ (s >> 3)) & 0x3FFF;
        s = (s >> 14) | (new << 3);
        k -= 14;
    }
    for _ in 0..k {
        s = lfsr_step(s);
    }
    s
}

/// AY-3-8912 / YM2149 programmable sound generator.
#[derive(Clone, Debug)]
pub struct Ay {
    chip: AyChip,
    stereo: StereoMode,
    volume: f32,
    separation: f32,
    divider: u32,
    /// CPU T-states per tick.
    tick_len: u64,
    regs: [u8; 16],
    selected: u8,

    tone: [Counter; 3],
    /// Tone flip-flops, bit n = channel n.
    tone_out: u8,
    /// Period = 2 * NP ticks.
    noise: Counter,
    lfsr: u32,

    env: Counter,
    /// Position in the current 32-step ramp.
    env_step: u32,
    env_attack: bool,
    env_holding: bool,
    /// Current 5-bit envelope level.
    env_level: u32,

    /// CPU time (since the frame start) the chip has run to: all ticks
    /// before it are done.
    now: u64,
    /// CPU time of the next tick, >= `now`.
    next_tick: u64,

    /// Integer output amplitude per [channel][side (0 = left)][level index].
    amp: [[[i32; 32]; 2]; 3],
    /// Output as last sent to the blips.
    out_left: i32,
    out_right: i32,
    /// State changed outside `write`: re-evaluate the output when next run.
    dirty: bool,

    // Which generators can change the output (recomputed on every change
    // of registers, levels or envelope hold state).
    rel_tone: [bool; 3],
    rel_noise: bool,
    rel_env: bool,
}

impl Ay {
    pub fn new(chip: AyChip) -> Self {
        let mut ay = Ay {
            chip,
            stereo: StereoMode::default(),
            volume: 1.0,
            separation: DEFAULT_SEPARATION,
            divider: 2,
            tick_len: 2 * TICK_AY_CLOCKS,
            regs: [0; 16],
            selected: 0,
            tone: [Counter::new(1); 3],
            tone_out: 0,
            noise: Counter::new(2),
            lfsr: 1,
            env: Counter::new(1),
            env_step: 0,
            env_attack: false,
            env_holding: false,
            env_level: 0,
            now: 0,
            next_tick: 0,
            amp: [[[0; 32]; 2]; 3],
            out_left: 0,
            out_right: 0,
            dirty: true,
            rel_tone: [false; 3],
            rel_noise: false,
            rel_env: false,
        };
        ay.rebuild_amps();
        ay.reset();
        ay
    }

    /// Power-on reset: all registers zero.
    ///
    /// Counters restart, the LFSR returns to its seed and the envelope
    /// starts shape 0 (as if R13 = 0 had been written).
    ///
    /// Like [`set_registers`], this goes with clearing the blips
    /// ([`Blip::clear`]): the next output change is measured from silence,
    /// and the chip's time restarts at the frame start, so the next write
    /// may be at any T-state of the frame (a snapshot can resume mid-frame).
    ///
    /// [`set_registers`]: Self::set_registers
    pub fn reset(&mut self) {
        self.regs = [0; 16];
        self.selected = 0;
        self.tone = [Counter::new(1); 3];
        self.tone_out = 0;
        self.noise = Counter::new(2);
        self.lfsr = 1;
        self.env = Counter::new(1);
        self.restart_envelope();
        self.restart_output();
    }

    pub fn set_chip(&mut self, chip: AyChip) {
        if chip == self.chip {
            return;
        }
        self.chip = chip;
        if chip == AyChip::Ay8912 {
            for (r, m) in self.regs.iter_mut().zip(AY_MASK) {
                *r &= m;
            }
        }
        self.rebuild_amps();
    }

    pub fn chip(&self) -> AyChip {
        self.chip
    }

    pub fn set_stereo(&mut self, mode: StereoMode) {
        self.stereo = mode;
        self.rebuild_amps();
    }

    pub fn stereo(&self) -> StereoMode {
        self.stereo
    }

    /// Output scale: 1.0 = all three channels at maximum volume reach about
    /// half of full scale (leaving headroom for the beeper).
    ///
    /// Exactly half in mono; with the default separation the louder side
    /// reaches 0.46 of full scale in ABC/ACB. Negative values count as 0.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = if volume.is_finite() {
            volume.max(0.0)
        } else {
            0.0
        };
        self.rebuild_amps();
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Stereo width for [`StereoMode::Abc`] / [`StereoMode::Acb`]: 0.0 puts
    /// every channel in the centre, 1.0 pans the side channels hard, the
    /// default 0.6 puts them at 20 % / 80 % (see the module documentation
    /// for the constant-power law).
    pub fn set_separation(&mut self, separation: f32) {
        self.separation = if separation.is_finite() {
            separation.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.rebuild_amps();
    }

    pub fn separation(&self) -> f32 {
        self.separation
    }

    /// CPU T-states per AY clock: 2 on the 128K/+2/+2A/+3 (3.5469 MHz CPU,
    /// 1.7734 MHz AY) and on the Pentagon (3.5 MHz / 1.75 MHz).
    ///
    /// 0 counts as 1. Takes effect from the chip's current time.
    pub fn set_clock_divider(&mut self, cpu_per_ay: u32) {
        self.divider = cpu_per_ay.max(1);
        self.tick_len = self.divider as u64 * TICK_AY_CLOCKS;
    }

    /// Port 0xFFFD write: select a register (values >= 16 select nothing).
    pub fn select(&mut self, reg: u8) {
        self.selected = reg;
    }

    /// The value last passed to [`select`](Self::select).
    pub fn selected(&self) -> u8 {
        self.selected
    }

    /// Port 0xFFFD read: the selected register, with the unused bits of
    /// R1/R3/R5 (top 4), R6/R8-R10 (top 3), R13 (top 4) read as 0 on the
    /// AY-3-8912.
    ///
    /// The YM2149 keeps all 8 bits of every register (as MAME documents for
    /// tested chips). With no register selected the data bus floats: 0xFF.
    pub fn read(&self) -> u8 {
        match self.regs.get(self.selected as usize) {
            Some(&v) => v,
            None => 0xFF,
        }
    }

    /// Port 0xBFFD write: the chip first runs up to CPU time `t` (T-states
    /// since the start of the frame), emitting output changes into `left`
    /// and `right`, then the selected register is written.
    ///
    /// A `t` earlier than the time the chip has already run to is treated
    /// as that time.
    pub fn write(&mut self, t: u32, value: u8, left: &mut Blip, right: &mut Blip) {
        self.write_to(t, value, &mut BlipPair { left, right });
    }

    /// Run up to `t_len` (the end of the frame, before the blips'
    /// `end_frame`) and move the time origin to `t_len`.
    pub fn end_frame(&mut self, t_len: u32, left: &mut Blip, right: &mut Blip) {
        self.end_frame_to(t_len, &mut BlipPair { left, right });
    }

    /// Run up to `t` (T-states since the frame start) without writing
    /// anything, e.g. before reading a register in a debugger. Optional:
    /// [`write`](Self::write) and [`end_frame`](Self::end_frame) do this
    /// themselves.
    pub fn run_to(&mut self, t: u32, left: &mut Blip, right: &mut Blip) {
        self.run(t as u64, &mut BlipPair { left, right });
    }

    /// All 16 registers (for snapshots and the debugger).
    pub fn registers(&self) -> [u8; 16] {
        self.regs
    }

    /// Restore all 16 registers (snapshot load); takes effect immediately.
    ///
    /// Tone, noise and envelope counters restart. Snapshots do not record
    /// the envelope position, so a repeating shape (R13 = 8, 10, 12, 14)
    /// restarts its cycle while a one-shot shape is put straight into its
    /// final, held level (most likely long reached; restarting it would
    /// add a spurious note). Like [`reset`](Self::reset), this goes with
    /// clearing the blips: output is measured from silence and the chip's
    /// time restarts at the frame start.
    pub fn set_registers(&mut self, regs: &[u8; 16]) {
        for (r, &v) in regs.iter().enumerate() {
            self.regs[r] = self.mask(r, v);
        }
        for ch in 0..3 {
            self.tone[ch] = Counter::new(self.tone_period(ch));
        }
        self.tone_out = 0;
        self.noise = Counter::new(self.noise_period());
        self.env = Counter::new(self.env_period());
        self.restart_envelope();
        let shape = self.regs[13] & 0x0F;
        if shape & 0x08 == 0 {
            self.hold_envelope(0);
        } else if shape & 0x01 != 0 {
            let top = (shape & 0x04 != 0) != (shape & 0x02 != 0);
            self.hold_envelope(if top { 31 } else { 0 });
        }
        self.restart_output();
    }

    /// After a reset or state load: the blips are (being) cleared, so the
    /// output restarts from silence at the frame start.
    fn restart_output(&mut self) {
        self.out_left = 0;
        self.out_right = 0;
        self.now = 0;
        self.next_tick = 0;
        self.dirty = true;
        self.update_flags();
    }

    // ----------------------------------------------------------------------

    pub(crate) fn write_to<S: Sink>(&mut self, t: u32, value: u8, sink: &mut S) {
        let t = (t as u64).max(self.now);
        self.run(t, sink);
        let r = self.selected as usize;
        if r < 16 {
            self.write_reg(r, value);
            self.update_flags();
            self.emit(t, sink);
        }
    }

    pub(crate) fn end_frame_to<S: Sink>(&mut self, t_len: u32, sink: &mut S) {
        let t_len = t_len as u64;
        self.run(t_len, sink);
        // run() leaves now >= t_len and next_tick >= now.
        self.now -= t_len;
        self.next_tick -= t_len;
    }

    #[inline]
    fn mask(&self, r: usize, v: u8) -> u8 {
        match self.chip {
            AyChip::Ay8912 => v & AY_MASK[r],
            AyChip::Ym2149 => v,
        }
    }

    fn tone_period(&self, ch: usize) -> u32 {
        (((self.regs[ch * 2 + 1] & 0x0F) as u32) << 8) | self.regs[ch * 2] as u32
    }

    /// In ticks.
    fn noise_period(&self) -> u32 {
        2 * ((self.regs[6] & 0x1F) as u32).max(1)
    }

    fn env_period(&self) -> u32 {
        (((self.regs[12] as u32) << 8) | self.regs[11] as u32).max(1)
    }

    fn write_reg(&mut self, r: usize, v: u8) {
        self.regs[r] = self.mask(r, v);
        match r {
            0..=5 => {
                let ch = r / 2;
                let p = self.tone_period(ch);
                self.tone[ch].set_period(p);
            }
            6 => {
                let p = self.noise_period();
                self.noise.set_period(p);
            }
            11 | 12 => {
                let p = self.env_period();
                self.env.set_period(p);
            }
            13 => self.restart_envelope(),
            _ => {}
        }
    }

    fn restart_envelope(&mut self) {
        let shape = self.regs[13] & 0x0F;
        self.env_attack = shape & 0x04 != 0;
        self.env_step = 0;
        self.env_holding = false;
        self.env_level = if self.env_attack { 0 } else { 31 };
        self.env.restart();
    }

    fn hold_envelope(&mut self, level: u32) {
        self.env_holding = true;
        self.env_level = level;
    }

    /// Moves the envelope on by `steps` (> 0) steps.
    fn envelope_steps(&mut self, mut steps: u64) {
        let shape = self.regs[13] & 0x0F;
        loop {
            let room = (31 - self.env_step) as u64;
            if steps <= room {
                self.env_step += steps as u32;
                break;
            }
            // The step after position 31 ends the ramp.
            steps -= room + 1;
            if shape & 0x08 == 0 {
                // CONTINUE clear: fall to 0 and stay there.
                self.hold_envelope(0);
                return;
            }
            if shape & 0x01 != 0 {
                // HOLD: stay at the ramp's end level, or at its start level
                // with ALTERNATE.
                let top = self.env_attack != (shape & 0x02 != 0);
                self.hold_envelope(if top { 31 } else { 0 });
                return;
            }
            if shape & 0x02 != 0 {
                self.env_attack = !self.env_attack;
            }
            self.env_step = 0;
            // Two ramps bring a repeating shape back to the same state.
            steps %= 64;
        }
        self.env_level = if self.env_attack {
            self.env_step
        } else {
            31 - self.env_step
        };
    }

    #[inline]
    fn level_index(&self, ch: usize) -> usize {
        let a = self.regs[8 + ch];
        if a & 0x10 != 0 {
            self.env_level as usize
        } else {
            (((a & 0x0F) << 1) | 1) as usize
        }
    }

    fn rebuild_amps(&mut self) {
        use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2};
        let dac = match self.chip {
            AyChip::Ay8912 => &AY_DAC,
            AyChip::Ym2149 => &YM_DAC,
        };
        let pan = |p: f64| [(p * FRAC_PI_2).cos(), (p * FRAC_PI_2).sin()];
        let centre = [FRAC_1_SQRT_2, FRAC_1_SQRT_2];
        let s = self.separation as f64;
        let left = pan(0.5 - 0.5 * s);
        let right = pan(0.5 + 0.5 * s);
        let gains = match self.stereo {
            StereoMode::Mono => [centre; 3],
            StereoMode::Abc => [left, centre, right],
            StereoMode::Acb => [left, right, centre],
        };
        // Mono, all three at maximum: 3 * 0.707 * unit = half full scale.
        let unit = self.volume as f64 * 0.5 * 32767.0 / (3.0 * FRAC_1_SQRT_2);
        for (channel, gain) in self.amp.iter_mut().zip(gains) {
            for (side, g) in channel.iter_mut().zip(gain) {
                for (a, &d) in side.iter_mut().zip(dac) {
                    *a = (unit * g * d).round() as i32;
                }
            }
        }
        self.dirty = true;
    }

    /// Recomputes which generators can change the output.
    fn update_flags(&mut self) {
        let mixer = self.regs[7];
        self.rel_tone = [false; 3];
        self.rel_noise = false;
        self.rel_env = false;
        for ch in 0..3 {
            let env_mode = self.regs[8 + ch] & 0x10 != 0;
            let fixed_level = !env_mode || self.env_holding;
            if env_mode && !self.env_holding {
                self.rel_env = true;
            }
            let idx = self.level_index(ch);
            let audible = !fixed_level || self.amp[ch][0][idx] != 0 || self.amp[ch][1][idx] != 0;
            if !audible {
                continue;
            }
            self.rel_tone[ch] = mixer & (1 << ch) == 0;
            if mixer & (8 << ch) == 0 {
                self.rel_noise = true;
            }
        }
    }

    /// Current output (left, right).
    #[inline]
    fn output(&self) -> (i32, i32) {
        let mixer = self.regs[7];
        let noise = if self.lfsr & 1 != 0 { 7 } else { 0 };
        let gate = (self.tone_out | mixer) & (noise | (mixer >> 3));
        let (mut l, mut r) = (0, 0);
        for ch in 0..3 {
            if gate & (1 << ch) != 0 {
                let idx = self.level_index(ch);
                l += self.amp[ch][0][idx];
                r += self.amp[ch][1][idx];
            }
        }
        (l, r)
    }

    #[inline]
    fn emit<S: Sink>(&mut self, t: u64, sink: &mut S) {
        let (l, r) = self.output();
        if l != self.out_left || r != self.out_right {
            sink.add(t as u32, l - self.out_left, r - self.out_right);
            self.out_left = l;
            self.out_right = r;
        }
    }

    /// Advances all generators `n` ticks; true if one that can change the
    /// output fired.
    #[inline]
    fn advance(&mut self, n: u64) -> bool {
        let mut fired = false;
        for ch in 0..3 {
            let flips = self.tone[ch].advance(n);
            if flips != 0 {
                self.tone_out ^= ((flips & 1) as u8) << ch;
                fired |= self.rel_tone[ch];
            }
        }
        let shifts = self.noise.advance(n);
        if shifts != 0 {
            self.lfsr = if shifts == 1 {
                lfsr_step(self.lfsr)
            } else {
                lfsr_advance(self.lfsr, shifts)
            };
            fired |= self.rel_noise;
        }
        if !self.env_holding {
            let steps = self.env.advance(n);
            if steps != 0 {
                self.envelope_steps(steps);
                fired |= self.rel_env;
                if self.env_holding {
                    self.update_flags();
                    fired = true;
                }
            }
        }
        fired
    }

    fn run<S: Sink>(&mut self, t: u64, sink: &mut S) {
        if self.dirty {
            self.dirty = false;
            self.update_flags();
            self.emit(self.now, sink);
        }
        if t <= self.now {
            return;
        }
        if self.next_tick < t {
            let tl = self.tick_len;
            let mut ticks = (t - self.next_tick - 1) / tl + 1;
            while ticks > 0 {
                let mut n = ticks;
                for ch in 0..3 {
                    if self.rel_tone[ch] {
                        n = n.min(self.tone[ch].left as u64);
                    }
                }
                if self.rel_noise {
                    n = n.min(self.noise.left as u64);
                }
                if self.rel_env {
                    n = n.min(self.env.left as u64);
                }
                let event_time = self.next_tick + (n - 1) * tl;
                self.next_tick += n * tl;
                ticks -= n;
                if self.advance(n) {
                    self.emit(event_time, sink);
                }
            }
        }
        self.now = t;
    }
}

#[cfg(test)]
mod tests;
