//! [`TapePlayer`]: the EAR signal as a function of CPU time.

use crate::Tape;
use crate::generator::{Ev, FIRST, Gen, PAUSE, Raw};

mod position;
pub use position::PlayerPosition;

/// Bound on segments examined by one look-ahead (beyond it the next edge
/// is reported as unknown and looked for again later).
const LOOKAHEAD_LIMIT: u32 = 1 << 22;

/// The signal around a ROM-loadable block, as LD-BYTES would see it
/// ([`TapePlayer::standard_block_signal`]). The trap needs it to give the
/// ROM's exact result: the loader's C register follows the EAR level, and
/// a program that asks for more bytes than the block holds makes LD-BYTES
/// wait for edges after the block until it times out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockSignal {
    /// The EAR level when the loader starts (the tape playing).
    pub entry_level: bool,
    /// The level right after the block's last pulse.
    pub level_after: bool,
    /// The level changes after the block's last pulse, in CPU T-states
    /// from it, as the tape plays on (it stops itself at a stop point or
    /// the end): at most [`Self::EDGES`], within [`Self::HORIZON`]. A 0
    /// first means the last pulse does not end with an edge.
    pub edges_after: Vec<u64>,
}

impl BlockSignal {
    pub const EDGES: usize = 3;
    pub const HORIZON: u64 = 20_000;
}

/// Plays a [`Tape`] as the EAR input signal.
///
/// Time only passes in [`TapePlayer::advance`]. The player keeps the
/// current segment (level and T-states left) and, while playing, the
/// absolute time of the next level change, found by running a copy of the
/// generator ahead. `advance` never allocates and costs O(segments crossed).
#[derive(Clone)]
pub struct TapePlayer {
    tape: Tape,
    sig: Gen,
    playing: bool,
    stop_event: bool,
    level: bool,
    /// A segment is current (`seg_left > 0` while playing).
    primed: bool,
    seg_left: u64,
    seg_total: u64,
    seg_flags: u8,
    /// CPU T-states played since the player was created.
    clock: u64,
    /// Clock time of the next level change (None: none before the next
    /// stop point, or not within the look-ahead horizon).
    next_edge_at: Option<u64>,
    /// Clock time up to which `next_edge_at` is valid.
    edge_horizon: u64,
}

impl std::fmt::Debug for TapePlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TapePlayer")
            .field("format", &self.tape.format)
            .field("block", &self.current_block())
            .field("playing", &self.playing)
            .field("level", &self.level)
            .field("next_edge", &self.next_edge())
            .finish()
    }
}

fn hz_to_milli(cpu_hz: f64) -> u64 {
    if cpu_hz.is_finite() && cpu_hz >= 1.0 {
        (cpu_hz * 1000.0).round() as u64
    } else {
        3_500_000_000
    }
}

impl TapePlayer {
    /// A stopped player at the start of `tape`. `cpu_hz` is the machine's
    /// CPU clock (3_500_000 for the 48K, 3_546_900 for the 128K models).
    /// The 48K mode (TZX block 0x2A) starts off; see
    /// [`TapePlayer::set_48k_mode`].
    pub fn new(tape: Tape, cpu_hz: f64) -> Self {
        TapePlayer {
            tape,
            sig: Gen::new(hz_to_milli(cpu_hz), false),
            playing: false,
            stop_event: false,
            level: false,
            primed: false,
            seg_left: 0,
            seg_total: 0,
            seg_flags: 0,
            clock: 0,
            next_edge_at: None,
            edge_horizon: u64::MAX,
        }
    }

    pub fn tape(&self) -> &Tape {
        &self.tape
    }

    /// Change the CPU clock; the rest of the current pulse is rescaled.
    pub fn set_cpu_hz(&mut self, cpu_hz: f64) {
        let new = hz_to_milli(cpu_hz);
        let old = self.sig.cpu_milli();
        if new == old {
            return;
        }
        if self.primed {
            let rescale = |v: u64| ((v as u128 * new as u128 / old as u128) as u64).max(1);
            self.seg_left = rescale(self.seg_left);
            self.seg_total = rescale(self.seg_total);
        }
        self.sig.set_cpu_milli(new);
        self.refresh_edge();
    }

    /// Start (or resume) playback. At the end of the tape this does
    /// nothing. When the tape sits exactly at a stop point ("pause 0",
    /// 0x2A in 48K mode, PZX STOP), playback continues after it.
    pub fn play(&mut self) {
        if self.playing || self.at_end() {
            return;
        }
        self.playing = true;
        if !self.primed {
            let mut g = self.sig.clone();
            let at_stop = loop {
                match g.next(&self.tape) {
                    Ev::Seg { dur: 0, .. } => continue,
                    Ev::Stop => break true,
                    _ => break false,
                }
            };
            if at_stop {
                self.sig = g;
            }
            self.prime();
        }
        self.refresh_edge();
    }

    /// Pause playback; the level holds.
    pub fn stop(&mut self) {
        self.playing = false;
        self.refresh_edge();
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Back to the start of the first block (stops).
    pub fn rewind(&mut self) {
        self.seek(0);
    }

    /// Position at the start of block `index` (stops). Loop and call state
    /// is reset and the level is low, as at the start of a tape.
    pub fn seek(&mut self, index: usize) {
        self.sig.seek(index.min(self.tape.blocks.len()));
        self.playing = false;
        self.stop_event = false;
        self.level = false;
        self.primed = false;
        self.seg_left = 0;
        self.seg_total = 0;
        self.seg_flags = 0;
        self.refresh_edge();
    }

    /// Index of the block being played (== number of blocks at the end).
    pub fn current_block(&self) -> usize {
        self.sig.block.min(self.tape.blocks.len())
    }

    pub fn at_end(&self) -> bool {
        !self.primed && self.sig.block >= self.tape.blocks.len()
    }

    /// The machine's model, for TZX block 0x2A "stop the tape if in 48K mode".
    pub fn set_48k_mode(&mut self, is_48k: bool) {
        if self.sig.is_48k != is_48k {
            self.sig.is_48k = is_48k;
            self.refresh_edge();
        }
    }

    /// Advance the tape by `dt` CPU T-states (no-op while stopped). Returns
    /// the EAR level afterwards. The player stops itself at the end of the
    /// tape, at a "pause 0"/"stop the tape" point, and at block 0x2A in 48K
    /// mode; in those cases [`TapePlayer::take_stop_event`] returns true once.
    pub fn advance(&mut self, dt: u32) -> bool {
        if !self.playing {
            return self.level;
        }
        let mut left = dt as u64;
        loop {
            if self.seg_left > left {
                self.seg_left -= left;
                self.clock += left;
                break;
            }
            // The segment ends within this step: take the next one (and any
            // zero-time blocks) at exactly that moment.
            left -= self.seg_left;
            self.clock += self.seg_left;
            self.seg_left = 0;
            self.primed = false;
            self.prime();
            if !self.playing {
                break;
            }
        }
        if !self.playing || self.clock >= self.edge_horizon {
            self.refresh_edge();
        }
        self.level
    }

    /// Advance a playing tape by `dt` T-states of its signal, with stop
    /// points ("pause 0", 0x2A in 48K mode, PZX STOP) passing at once and
    /// playback going on after them, as auto-play restarts the tape: the
    /// time counts as [`Self::standard_block_time`] counts it. Stops only
    /// at the tape's end. No-op while stopped.
    pub fn advance_through_stops(&mut self, dt: u64) {
        let mut left = dt;
        while left > 0 && self.playing {
            if self.seg_left > left {
                self.seg_left -= left;
                self.clock += left;
                break;
            }
            left -= self.seg_left;
            self.clock += self.seg_left;
            self.seg_left = 0;
            self.primed = false;
            self.prime();
            // A stop point (or several in a row): it passes.
            let mut stops = 0;
            while !self.playing && !self.at_end() && stops < 64 {
                self.stop_event = false;
                self.play();
                stops += 1;
            }
        }
        self.refresh_edge();
    }

    /// Current EAR level.
    pub fn level(&self) -> bool {
        self.level
    }

    /// CPU T-states until the next level change, or `None` when stopped or
    /// at the end. Lets the machine place tape edges exactly in the audio
    /// and fast-forward loader loops.
    ///
    /// Exact: after `advance(next_edge().unwrap())` the level has just
    /// changed, and no change happens before. Also `None` when the tape
    /// stops itself before the level changes again, or the change is more
    /// than `u32::MAX` T-states away. Never `Some(0)`.
    pub fn next_edge(&self) -> Option<u32> {
        if !self.playing {
            return None;
        }
        self.next_edge_at
            .and_then(|e| u32::try_from(e - self.clock).ok())
    }

    /// True once after the player stopped itself (see `advance`).
    pub fn take_stop_event(&mut self) -> bool {
        std::mem::take(&mut self.stop_event)
    }

    /// When the player is at the very start of a data block whose bytes can
    /// be loaded by the ROM's LD-BYTES routine (a TAP block, a TZX 0x10
    /// standard-speed block, or a 0x11 turbo block whose timings are within
    /// the ROM loader's tolerance), return the block's bytes: flag byte,
    /// data, checksum.
    ///
    /// "At the very start" means no pulse of the block has been played yet;
    /// the player may still be in the silence before it (the pause of the
    /// previous block, pause blocks, blocks without signal, stop points).
    /// A PZX PULS block with a ROM pilot tone and sync pulses followed by a
    /// DATA block with ROM bit timings counts too. Works whether or not the
    /// tape is playing.
    pub fn standard_block(&self) -> Option<&[u8]> {
        let b = self.trap_target()?;
        let unit = self.tape.traps[b]?;
        Some(self.tape.trap_bytes(unit))
    }

    /// Skip the rest of the current block and its trailing pause, ready for
    /// the next block (used after a trap load). If [`Self::standard_block`]
    /// returns a block, that block is the one skipped (with a PZX PAUS that
    /// follows it).
    pub fn skip_block(&mut self) {
        self.skip(false);
    }

    /// Like [`Self::skip_block`], but the block's trailing pause (or a PZX
    /// PAUS after it) is left to be played: for when the tape goes on
    /// playing at once after a trap load, so that the program has the time
    /// the real tape gives it before the next block (a custom loader
    /// that first decrypts itself, as SpeedLock does, would otherwise miss
    /// the start of the next pilot tone).
    pub fn skip_block_signal(&mut self) {
        self.skip(true);
    }

    /// CPU T-states from now to the last edge of the first `bytes` bytes
    /// (the flag byte first) of the block [`Self::standard_block`] returns,
    /// as the tape plays them (from now on, a stopped tape as if started
    /// now; stop points pass at once, as auto-play restarts the tape); the
    /// block's whole signal when it has fewer. When the ROM's LD-BYTES
    /// would return, for the trap. `None` when there is no such block.
    pub fn standard_block_time(&self, bytes: usize) -> Option<u64> {
        let b = self.trap_target()?;
        let data = self.tape.traps[b]?.data_block;
        let bits = bytes as u64 * 8;
        let mut g = self.sig.clone();
        let mut t = if self.primed { self.seg_left } else { 0 };
        // A block of 65,535 bytes is about 1.05 million pulses.
        for _ in 0..4 * LOOKAHEAD_LIMIT {
            if g.block > data || g.block == data && (g.signal_over() || g.bits_played().is_some_and(|n| n >= bits)) {
                return Some(t);
            }
            match g.next(&self.tape) {
                Ev::Seg { dur, .. } => t += dur,
                Ev::Stop => {}
                Ev::End => return Some(t),
            }
        }
        Some(t)
    }

    /// What the ROM's LD-BYTES would see of the block [`Self::standard_block`]
    /// returns if the tape played it from here (started now when it is
    /// stopped, as auto-play does): see [`BlockSignal`]. `None` when there
    /// is no such block. Changes nothing.
    pub fn standard_block_signal(&self) -> Option<BlockSignal> {
        self.trap_target()?;
        let entry_level = if self.playing || self.primed { self.level } else { self.level_on_play() };
        let mut g = self.sig.clone();
        self.skip_gen(&mut g, true);
        // Right after the block's last pulse the level is `cur` (that pulse
        // ends with an edge); the level changes after that, until the tape
        // would stop. A first "change" at 0 means the block's last pulse
        // does not end with an edge.
        let level_after = g.cur;
        let mut level = level_after;
        let mut t: u64 = 0;
        let mut edges_after = Vec::new();
        for _ in 0..LOOKAHEAD_LIMIT {
            if edges_after.len() >= BlockSignal::EDGES || t > BlockSignal::HORIZON {
                break;
            }
            match g.next(&self.tape) {
                Ev::Seg { dur: 0, .. } => {}
                Ev::Seg { level: l, dur, .. } => {
                    if l != level {
                        edges_after.push(t);
                        level = l;
                    }
                    t += dur;
                }
                Ev::Stop | Ev::End => {
                    // A stopped tape gives no signal: a high level falls.
                    if level {
                        edges_after.push(t);
                    }
                    break;
                }
            }
        }
        edges_after.retain(|&e| e <= BlockSignal::HORIZON);
        Some(BlockSignal { entry_level, level_after, edges_after })
    }

    /// The level right after [`Self::play`] on a stopped player that is
    /// between segments.
    fn level_on_play(&self) -> bool {
        let mut g = self.sig.clone();
        let mut skipped_stop = false;
        for _ in 0..LOOKAHEAD_LIMIT {
            match g.next(&self.tape) {
                Ev::Seg { dur: 0, .. } => {}
                Ev::Seg { level, .. } => return level,
                Ev::Stop if !skipped_stop => skipped_stop = true,
                Ev::Stop | Ev::End => return g.cur,
            }
        }
        self.level
    }

    fn skip(&mut self, keep_pause: bool) {
        let mut g = self.sig.clone();
        self.skip_gen(&mut g, keep_pause);
        self.sig = g;
        self.primed = false;
        self.seg_left = 0;
        self.seg_total = 0;
        self.seg_flags = 0;
        self.level = self.sig.cur;
        if self.playing {
            self.prime();
        }
        self.refresh_edge();
    }

    /// `skip` on a copy of the generator (`g` starts as `self.sig`).
    fn skip_gen(&self, g: &mut Gen, keep_pause: bool) {
        let n = self.tape.blocks.len();
        if let Some(b) = self.trap_target() {
            let unit = self.tape.traps[b].expect("trap target");
            let inside = self.primed && g.block == b && (self.seg_flags & FIRST != 0 || g.pilot_left().is_some());
            if !inside {
                // Run through the silence to the first pulse of block `b`.
                for _ in 0..LOOKAHEAD_LIMIT {
                    match g.next_raw(&self.tape) {
                        Raw::Seg { flags, .. } if flags & FIRST != 0 && g.block == b => {
                            break;
                        }
                        Raw::End => break,
                        _ => {}
                    }
                }
            }
            let last = if keep_pause { unit.data_block } else { unit.last_block };
            while g.block >= b && g.block <= last && g.block < n {
                if keep_pause && g.block == unit.data_block {
                    g.finish_signal(&self.tape);
                    break;
                }
                g.finish_block(&self.tape);
            }
        } else if g.block < n {
            if keep_pause {
                g.finish_signal(&self.tape);
            } else {
                g.finish_block(&self.tape);
            }
        }
    }

    /// Take the next non-empty segment; handle stop points and the end.
    fn prime(&mut self) {
        loop {
            match self.sig.next(&self.tape) {
                Ev::Seg { dur: 0, .. } => continue,
                Ev::Seg { level, dur, flags } => {
                    self.level = level;
                    self.seg_left = dur;
                    self.seg_total = dur;
                    self.seg_flags = flags;
                    self.primed = true;
                    return;
                }
                Ev::Stop | Ev::End => {
                    self.level = self.sig.cur;
                    self.primed = false;
                    self.playing = false;
                    self.stop_event = true;
                    return;
                }
            }
        }
    }

    fn refresh_edge(&mut self) {
        if !self.playing {
            self.next_edge_at = None;
            self.edge_horizon = u64::MAX;
            return;
        }
        let mut g = self.sig.clone();
        let mut t = self.seg_left;
        let mut found = None;
        let mut horizon = u64::MAX;
        let mut budget = LOOKAHEAD_LIMIT;
        loop {
            if t > u32::MAX as u64 {
                // Too far to report: look again once it could be in range.
                horizon = self.clock + t - u32::MAX as u64;
                break;
            }
            if budget == 0 {
                // Pathological run of equal levels: look again from there.
                horizon = self.clock + t.max(1);
                break;
            }
            budget -= 1;
            match g.next(&self.tape) {
                Ev::Seg { dur: 0, .. } => {}
                Ev::Seg { level, dur, .. } => {
                    if level != self.level {
                        found = Some(t);
                        break;
                    }
                    t += dur;
                }
                Ev::Stop | Ev::End => {
                    if g.cur != self.level {
                        found = Some(t);
                    }
                    break;
                }
            }
        }
        if let Some(t) = found {
            horizon = self.clock + t;
        }
        self.next_edge_at = found.map(|t| self.clock + t);
        self.edge_horizon = horizon;
    }

    /// Inside a trap block's pilot tone with this much of it left (CPU
    /// T-states), the ROM still finds the block: LD-BYTES waits for an
    /// edge, then 1 s (3.5 million T) without looking, then needs 256
    /// leader cycles (1.1 million T). With less left it misses the block.
    pub const PILOT_THE_ROM_NEEDS: u64 = 5_200_000;

    /// A loader can still find the next block from its start here: the
    /// tape is between blocks, in a pause or silence, at a block's first
    /// pulse, or in a pilot tone with at least `pilot` T-states of it left.
    /// Not inside a block's data, or a pilot tone nearly over.
    pub fn before_a_block(&self, pilot: u64) -> bool {
        if !self.primed || self.seg_flags & PAUSE != 0 {
            return true;
        }
        if self.seg_flags & FIRST != 0 && self.seg_left == self.seg_total {
            return true;
        }
        self.sig.pilot_left().is_some_and(|left| self.seg_left + left as u64 * self.seg_total >= pilot)
    }

    /// The block a trap load would deliver, if any: the next one when the
    /// tape is at a block's start or in a pause, or the current one in its
    /// pilot tone while enough of it is left for the ROM.
    fn trap_target(&self) -> Option<usize> {
        let t = &self.tape;
        if self.primed {
            if self.seg_flags & PAUSE == 0 && matches!(t.traps.get(self.sig.block), Some(Some(_))) {
                if self.seg_flags & FIRST != 0 && self.seg_left == self.seg_total {
                    return Some(self.sig.block);
                }
                let left = self.sig.pilot_left()?;
                let pilot = self.seg_left + left as u64 * self.seg_total;
                return (pilot >= Self::PILOT_THE_ROM_NEEDS).then_some(self.sig.block);
            }
            if self.seg_flags & PAUSE == 0 {
                return None;
            }
        }
        let mut g = self.sig.clone();
        for _ in 0..LOOKAHEAD_LIMIT {
            match g.next_raw(t) {
                Raw::Seg { flags, .. } => {
                    if flags & FIRST != 0 && matches!(t.traps.get(g.block), Some(Some(_))) {
                        return Some(g.block);
                    }
                    if flags & PAUSE == 0 {
                        return None;
                    }
                }
                Raw::Stop => {}
                Raw::End => return None,
            }
        }
        None
    }
}
