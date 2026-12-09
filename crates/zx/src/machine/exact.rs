//! Exact save states for time travel (docs/studio/S4.md).
//!
//! [`Machine::save_state`] leaves out what a game cannot see directly but
//! that still decides what happens next: where the tape is inside the
//! current block, the loader detection behind tape auto-play, the queued
//! automatic typing (LOAD ""), the input registers and an RZX playback's
//! position. [`MachineExtras`] holds those; a state plus its extras, put
//! back with `load_state` then [`Machine::load_extras`], continues exactly
//! as the machine did. The extras are kept apart from the state format so
//! quick-save slots and snapshots behave as before.

use std::collections::VecDeque;

use super::{AutoKey, Machine, RzxMode};
use crate::bus::{InputRegs, WriteHit, INPUT_REGS};
use crate::{roms, Key};

/// The keys in `Key` order (`Key as u8` indexes this).
#[rustfmt::skip]
const KEYS: [Key; 40] = [
    Key::Caps, Key::Z, Key::X, Key::C, Key::V,
    Key::A, Key::S, Key::D, Key::F, Key::G,
    Key::Q, Key::W, Key::E, Key::R, Key::T,
    Key::N1, Key::N2, Key::N3, Key::N4, Key::N5,
    Key::N0, Key::N9, Key::N8, Key::N7, Key::N6,
    Key::P, Key::O, Key::I, Key::U, Key::Y,
    Key::Enter, Key::L, Key::K, Key::J, Key::H,
    Key::Space, Key::Sym, Key::M, Key::N, Key::B,
];

/// Where the tape is.
#[derive(Clone, Debug)]
enum TapeAt {
    /// No tape in the deck.
    None,
    /// To the T-state.
    Exact(zx_tape::PlayerPosition),
    /// Only the block and whether it plays (from a portable encoding).
    Block(usize, bool),
}

/// What a state leaves out (see the module documentation). Opaque, cheap
/// to clone (about 200 bytes, plus the tape generator's state).
#[derive(Clone, Debug)]
pub struct MachineExtras {
    inputs: InputRegs,
    autotype: Vec<(u64, Vec<Key>, bool)>,
    /// Loader detection, its times relative to "now" (frame base + t).
    last_dt: u64,
    last_b: u8,
    count: u32,
    auto_started: bool,
    good_run: u32,
    /// How long ago auto-play's rule stopped the tape (not in the
    /// portable bytes: those keep the tape only to the block).
    auto_stopped_ago: Option<u64>,
    tape: TapeAt,
    /// `t - tape_t`.
    tape_lag: i64,
    /// RZX playback: segment, frame, frames played, desyncs.
    rzx: Option<[usize; 4]>,
}

impl MachineExtras {
    /// The input registers in these extras.
    pub fn inputs(&self) -> InputRegs {
        self.inputs
    }

    /// A tape was in the deck.
    pub fn has_tape(&self) -> bool {
        !matches!(self.tape, TapeAt::None)
    }

    /// Taken during RZX playback.
    pub fn in_rzx_playback(&self) -> bool {
        self.rzx.is_some()
    }

    /// Bytes for a file: everything but the tape's position inside its
    /// block (kept as the block and whether it plays) and the RZX position.
    pub fn to_portable(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(160);
        out.push(1u8); // version
        out.extend_from_slice(&self.inputs.0);
        out.extend_from_slice(&(self.autotype.len() as u32).to_le_bytes());
        for (frame, keys, down) in &self.autotype {
            out.extend_from_slice(&frame.to_le_bytes());
            out.push(*down as u8);
            out.push(keys.len() as u8);
            out.extend(keys.iter().map(|k| *k as u8));
        }
        out.extend_from_slice(&self.last_dt.to_le_bytes());
        out.push(self.last_b);
        out.extend_from_slice(&self.count.to_le_bytes());
        out.push(self.auto_started as u8);
        // (Was a trap time; kept as an empty slot.)
        out.push(0);
        out.extend_from_slice(&self.good_run.to_le_bytes());
        match &self.tape {
            TapeAt::None => out.push(0),
            TapeAt::Exact(p) => {
                out.push(1);
                out.extend_from_slice(&(p.block() as u32).to_le_bytes());
                out.push(p.is_playing() as u8);
            }
            TapeAt::Block(b, playing) => {
                out.push(1);
                out.extend_from_slice(&(*b as u32).to_le_bytes());
                out.push(*playing as u8);
            }
        }
        out.extend_from_slice(&self.tape_lag.to_le_bytes());
        out
    }

    pub fn from_portable(data: &[u8]) -> Result<MachineExtras, String> {
        let mut pos = 0usize;
        let mut take = |n: usize| -> Result<&[u8], String> {
            let s = data.get(pos..pos + n).ok_or("truncated machine extras")?;
            pos += n;
            Ok(s)
        };
        if take(1)?[0] != 1 {
            return Err("machine extras from a newer Ferrite".into());
        }
        let mut inputs = [0u8; INPUT_REGS];
        inputs.copy_from_slice(take(INPUT_REGS)?);
        let n = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
        let mut autotype = Vec::with_capacity(n.min(1024));
        for _ in 0..n {
            let frame = u64::from_le_bytes(take(8)?.try_into().unwrap());
            let down = take(1)?[0] != 0;
            let k = take(1)?[0] as usize;
            let keys = take(k)?.iter().filter_map(|&b| KEYS.get(b as usize).copied()).collect();
            autotype.push((frame, keys, down));
        }
        let last_dt = u64::from_le_bytes(take(8)?.try_into().unwrap());
        let last_b = take(1)?[0];
        let count = u32::from_le_bytes(take(4)?.try_into().unwrap());
        let auto_started = take(1)?[0] != 0;
        if take(1)?[0] != 0 {
            take(8)?;
        }
        let good_run = u32::from_le_bytes(take(4)?.try_into().unwrap());
        let tape = if take(1)?[0] != 0 {
            let b = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
            TapeAt::Block(b, take(1)?[0] != 0)
        } else {
            TapeAt::None
        };
        let tape_lag = i64::from_le_bytes(take(8)?.try_into().unwrap());
        Ok(MachineExtras {
            inputs: InputRegs(inputs),
            autotype,
            last_dt,
            last_b,
            count,
            auto_started,
            good_run,
            auto_stopped_ago: None,
            tape,
            tape_lag,
            rzx: None,
        })
    }
}

impl Machine {
    /// Absolute CPU time now (the loader detection's clock).
    fn now_abs(&self) -> u64 {
        self.bus.frame_base + self.bus.t as u64
    }

    /// What [`Machine::save_state`] leaves out (see [`MachineExtras`]).
    pub fn save_extras(&self) -> MachineExtras {
        let now = self.now_abs();
        let l = &self.loader;
        MachineExtras {
            inputs: self.input_regs(),
            autotype: self.autotype.iter().map(|a| (a.frame, a.keys.clone(), a.down)).collect(),
            last_dt: now.wrapping_sub(l.last_t),
            last_b: l.last_b,
            count: l.count,
            auto_started: l.auto_started,
            good_run: l.good_run,
            auto_stopped_ago: l.auto_stopped_at.map(|at| now.saturating_sub(at)),
            tape: match &self.bus.tape {
                Some(p) => TapeAt::Exact(p.position()),
                None => TapeAt::None,
            },
            tape_lag: self.bus.t as i64 - self.bus.tape_t as i64,
            rzx: match &self.rzx {
                RzxMode::Playing { segment, frame, played, desyncs, .. } => {
                    Some([*segment, *frame, *played, *desyncs])
                }
                _ => None,
            },
        }
    }

    /// Put back extras saved with the state just loaded (`load_state`
    /// first). Fails, after restoring what it can, when the deck holds a
    /// different tape or an RZX position has no recording playing.
    pub fn load_extras(&mut self, x: &MachineExtras) -> Result<(), String> {
        self.set_input_regs(&x.inputs);
        self.autotype =
            x.autotype.iter().map(|(frame, keys, down)| AutoKey { frame: *frame, keys: keys.clone(), down: *down }).collect::<VecDeque<_>>();
        let now = self.now_abs();
        let l = &mut self.loader;
        l.last_t = now.wrapping_sub(x.last_dt);
        l.last_b = x.last_b;
        l.count = x.count;
        l.auto_started = x.auto_started;
        l.good_run = x.good_run;
        l.auto_stopped_at = x.auto_stopped_ago.map(|ago| now.saturating_sub(ago));
        self.bus.tape_t = (self.bus.t as i64 - x.tape_lag).max(0) as u32;
        let mut result = Ok(());
        if matches!(x.tape, TapeAt::None) && self.bus.tape.is_some() {
            // Saved with the deck empty (the tape was ejected later).
            self.tape_eject();
        }
        match (&x.tape, self.bus.tape.as_mut()) {
            (TapeAt::None, _) => {}
            (TapeAt::Exact(pos), Some(p)) => {
                if !p.set_position(pos) {
                    result = Err("the tape in the deck is not the one the state was saved with".to_string());
                }
            }
            (TapeAt::Block(b, playing), Some(p)) => {
                if p.current_block() != *b {
                    p.seek(*b);
                }
                if *playing {
                    p.play();
                } else {
                    p.stop();
                }
            }
            (_, None) => result = Err("the state was saved with a tape in the deck".to_string()),
        }
        match (x.rzx, &mut self.rzx) {
            (Some([s, f, p, d]), RzxMode::Playing { rzx, segment, frame, played, desyncs, .. }) => {
                if s < rzx.segments.len() && f < rzx.segments[s].frames.len() {
                    (*segment, *frame, *played, *desyncs) = (s, f, p, d);
                } else {
                    result = Err("the RZX recording playing is not the one the state was saved with".into());
                }
            }
            (Some(_), _) => result = Err("the state was saved during RZX playback".into()),
            (None, _) => {}
        }
        result
    }

    /// The input registers: keyboard matrix and key counts, joystick
    /// interfaces, Kempston mouse.
    pub fn input_regs(&self) -> InputRegs {
        let mut r = [0u8; INPUT_REGS];
        self.bus.input_regs(&mut r);
        r[8..48].copy_from_slice(&self.key_count);
        InputRegs(r)
    }

    /// Set every input register (replaces keys, joysticks and the mouse).
    pub fn set_input_regs(&mut self, r: &InputRegs) {
        self.bus.set_input_regs(&r.0);
        self.key_count.copy_from_slice(&r.0[8..48]);
    }

    /// Where the RAM byte at `addr` is (None for ROM): a location that
    /// stays the same whatever is paged in later.
    pub fn physical_address(&self, addr: u16) -> Option<u32> {
        self.bus.physical(addr)
    }

    /// The displayed ULA bank and a physical watch address, even when the CPU has
    /// paged an entirely different bank at $C000.
    pub fn displayed_screen_byte(&self, offset: u16) -> Option<(u8, u32)> {
        if offset >= 6912 || (self.model() == crate::Model::TimexTc2048 && self.bus.scld & 7 != 0) {
            return None;
        }
        let bank = self.bus.screen_bank;
        let base = (crate::bus::ROM_PAGES + bank as usize) * crate::bus::PAGE;
        Some((bank, (base + usize::from(offset)) as u32))
    }

    pub fn mapped_ram_bank(&self, addr: u16) -> Option<u8> {
        self.bus.slot_bank(usize::from(addr >> 14))
    }

    /// The RAM byte at a physical location.
    pub fn ram_byte(&self, phys: u32) -> Option<u8> {
        self.bus.mem.get(phys as usize).copied()
    }

    /// Watch writes to these physical locations (empty: off): every write
    /// by an instruction or by the machine itself is noted (see
    /// [`Machine::take_write_hits`]). Costs nothing while off; at the real
    /// CPU speed every write is seen (a turbo engine's writes are not).
    pub fn set_write_watch(&mut self, phys: &[u32]) {
        self.bus.write_watch = (!phys.is_empty()).then(|| Box::new(crate::bus::WriteWatch::new(phys.to_vec())));
        self.bus.refresh_hooks();
    }

    /// The watched writes since the last call, oldest first.
    pub fn take_write_hits(&mut self) -> Vec<WriteHit> {
        self.bus.write_watch.as_deref_mut().map(|w| std::mem::take(&mut w.hits)).unwrap_or_default()
    }

    /// While recording an RZX: start a new RZX segment from the current
    /// state (after the state was replaced from outside the recording).
    pub fn rzx_restart_segment(&mut self) {
        self.rzx_new_segment();
    }

    /// The execution profile taken out (profiling stops), to be put back
    /// with [`Machine::put_profile`]: a replay of the history does not
    /// count in it, and what was counted is kept.
    pub fn take_profile(&mut self) -> Option<Vec<u32>> {
        self.profile.take()
    }

    pub fn put_profile(&mut self, profile: Option<Vec<u32>>) {
        self.profile = profile;
    }

    /// An identity of the ROM in use (the model's own or a custom one): a
    /// 64-bit FNV-1a hash of its bytes. Replay files keep this, never the ROM.
    pub fn rom_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |data: &[u8]| {
            for &b in data {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        match &self.custom_rom {
            Some(r) => eat(r),
            None => {
                for r in roms::for_model(self.bus.model) {
                    eat(r);
                }
            }
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use crate::{Key, Machine, Model};

    #[test]
    fn input_registers_round_trip() {
        let mut m = Machine::new(Model::Spectrum48k);
        m.key(Key::Q, true);
        m.key(Key::Q, true);
        m.joystick(crate::JoystickKind::Sinclair1, crate::JOY_FIRE);
        m.joystick(crate::JoystickKind::Kempston, crate::JOY_LEFT);
        m.mouse(5, -3, 1);
        let r = m.input_regs();
        let mut n = Machine::new(Model::Spectrum48k);
        n.set_input_regs(&r);
        assert_eq!(n.input_regs(), r);
        assert_eq!(n.key_matrix(), m.key_matrix());
        // Two presses need two releases.
        n.key(Key::Q, false);
        assert_eq!(n.key_matrix(), m.key_matrix());
    }

    #[test]
    fn write_watch_sees_cpu_writes() {
        let mut m = Machine::new(Model::Spectrum48k);
        // LD A,$42 : LD ($9000),A : JR $
        for (i, b) in [0x3E, 0x42, 0x32, 0x00, 0x90, 0x18, 0xFE].iter().enumerate() {
            m.poke(0x8000 + i as u16, *b);
        }
        m.cpu_mut().pc = 0x8000;
        let phys = m.physical_address(0x9000).unwrap();
        assert!(m.physical_address(0x0000).is_none());
        m.set_write_watch(&[phys]);
        m.run_frame();
        let hits = m.take_write_hits();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!((hits[0].addr, hits[0].pc, hits[0].new, hits[0].old, hits[0].by_cpu), (0x9000, 0x8002, 0x42, 0, true));
        m.set_write_watch(&[]);
        m.cpu_mut().pc = 0x8000;
        m.run_frame();
        assert!(m.take_write_hits().is_empty());
    }

    #[test]
    fn extras_round_trip_through_bytes() {
        let mut m = Machine::new(Model::Spectrum128k);
        m.key(Key::A, true);
        for _ in 0..3 {
            m.run_frame();
        }
        let x = m.save_extras();
        let y = super::MachineExtras::from_portable(&x.to_portable()).unwrap();
        assert_eq!(y.to_portable(), x.to_portable());
        assert_eq!(y.inputs(), m.input_regs());
    }
}
