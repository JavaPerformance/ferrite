//! Time travel support in the bus (docs/studio/S4.md): the write watch
//! ("who last wrote this byte?") and the input registers.
//!
//! The write watch costs nothing while it is off: the memory paths only
//! test `hooks`, as they do for watchpoints.

use super::Bus;

/// One write to a watched byte (see [`crate::Machine::set_write_watch`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteHit {
    /// The CPU address written (the watched byte may be visible at more
    /// than one address, e.g. bank 5 at $4000 and $C000).
    pub addr: u16,
    /// The byte's physical location ([`crate::Machine::physical_address`]).
    pub phys: u32,
    /// The instruction that wrote it (for a write not made by an
    /// instruction, the last instruction that ran before it).
    pub pc: u16,
    /// RAM bank containing the writer at this instant, if it executed in RAM.
    pub pc_bank: Option<u8>,
    /// T-state in the frame at the end of the write cycle.
    pub t: u32,
    pub old: u8,
    pub new: u8,
    /// Written by the CPU; false: by the machine itself (the tape fast-load
    /// trap, a debugger poke).
    pub by_cpu: bool,
}

/// The watched bytes and the writes seen since they were last taken.
#[derive(Clone, Debug, Default)]
pub(crate) struct WriteWatch {
    /// Physical indices into `Bus::mem`, sorted.
    targets: Vec<u32>,
    pub hits: Vec<WriteHit>,
}

/// More writes than this between two `take_write_hits` are dropped.
const MAX_HITS: usize = 1 << 20;

/// Size of [`InputRegs`].
pub const INPUT_REGS: usize = 85;

/// Everything the machine's input ports read from (keyboard matrix and
/// the key counts behind it, joystick interfaces, Kempston mouse), as
/// bytes: a time travel recording keeps changes to these and puts them
/// back exactly when it replays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputRegs(pub [u8; INPUT_REGS]);

impl Default for InputRegs {
    fn default() -> Self {
        InputRegs([0; INPUT_REGS])
    }
}

impl WriteWatch {
    pub fn new(mut targets: Vec<u32>) -> WriteWatch {
        targets.sort_unstable();
        targets.dedup();
        WriteWatch { targets, hits: Vec::new() }
    }
}

impl Bus {
    /// The physical location of the RAM byte the CPU sees at `addr` (None
    /// for ROM and memory that cannot be written).
    pub(crate) fn physical(&self, addr: u16) -> Option<u32> {
        let slot = (addr >> 14) as usize;
        self.writable[slot].then(|| (self.base[slot] + (addr as usize & 0x3FFF)) as u32)
    }

    /// A write is about to land at `addr` (called only while a write watch
    /// is set): note it if it hits a watched byte.
    #[cold]
    #[inline(never)]
    pub(crate) fn watch_write(&mut self, addr: u16, value: u8, by_cpu: bool) {
        let slot = (addr >> 14) as usize;
        if !self.writable[slot] {
            return;
        }
        let idx = self.base[slot] + (addr as usize & 0x3FFF);
        let Some(w) = self.write_watch.as_deref_mut() else { return };
        if w.targets.binary_search(&(idx as u32)).is_ok() && w.hits.len() < MAX_HITS {
            w.hits.push(WriteHit {
                addr,
                phys: idx as u32,
                pc: self.insn_pc,
                pc_bank: {
                    let bank = self.slot_bank[(self.insn_pc >> 14) as usize];
                    (bank != super::NOT_RAM).then_some(bank)
                },
                t: self.t,
                old: self.mem[idx],
                new: value,
                by_cpu,
            });
        }
    }

    /// The input registers except the machine's key counts (bytes 8..48,
    /// which `Machine::input_regs` fills in).
    pub(crate) fn input_regs(&self, out: &mut [u8; INPUT_REGS]) {
        out[..8].copy_from_slice(&self.keys);
        out[48..56].copy_from_slice(&self.joy_keys);
        for (i, part) in self.joy_parts.iter().enumerate() {
            out[56 + i * 8..64 + i * 8].copy_from_slice(part);
        }
        out[80] = self.kempston;
        out[81] = self.fuller;
        out[82] = self.mouse_x;
        out[83] = self.mouse_y;
        out[84] = self.mouse_buttons;
    }

    pub(crate) fn set_input_regs(&mut self, r: &[u8; INPUT_REGS]) {
        self.keys.copy_from_slice(&r[..8]);
        self.joy_keys.copy_from_slice(&r[48..56]);
        for (i, part) in self.joy_parts.iter_mut().enumerate() {
            part.copy_from_slice(&r[56 + i * 8..64 + i * 8]);
        }
        self.kempston = r[80];
        self.fuller = r[81];
        self.mouse_x = r[82];
        self.mouse_y = r[83];
        self.mouse_buttons = r[84];
    }
}
