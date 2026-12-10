//! Fast execution engines: the Z80 without contention or per-cycle bus
//! timing, for "turbo" and "warp" modes where a machine runs the CPU many
//! times faster than real hardware.
//!
//! An [`Engine`] runs code from a [`Z80`] state against a [`FastBus`]. It
//! counts uncontended T-states so that I/O (for example the beeper) still
//! happens at the right moment relative to the rest of the program, but it
//! never models wait states. Interrupts are accepted by the caller (with
//! [`Z80::step`]) between `run` calls.
//!
//! Two engines exist: [`Interpreter`] here (the reference: the cycle-exact
//! core on a plain bus) and an LLVM-based recompiler in the `z80-jit` crate.

use crate::{Bus, Z80};

/// The 64 KB address space as four 16 KB slots, for engines that access
/// memory directly (compiled code). Pointers are only dereferenced by the
/// engine, under the validity rules of [`FastBus::memory_map`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryMap {
    /// Where each slot (0x0000, 0x4000, 0x8000, 0xC000) reads from: 16 KB.
    pub read: [*const u8; 4],
    /// Where each slot writes to: 16 KB. For read-only memory (ROM) this is
    /// a scratch page, so a write has no visible effect.
    pub write: [*mut u8; 4],
    /// Identity of the memory paged into each slot (e.g. ROM page or RAM
    /// bank number), stable for the life of the bus. Two slots with the same
    /// id show the same memory. Compiled code can be keyed by (id, offset).
    pub id: [u16; 4],
}

/// Memory and I/O for a fast engine.
pub trait FastBus {
    fn read(&mut self, addr: u16) -> u8;
    fn write(&mut self, addr: u16, value: u8);

    /// The current memory map. The pointers are valid, and nothing else
    /// accesses that memory, until the engine's `run` returns or `output`
    /// returns true (the memory map changed: fetch it again).
    fn memory_map(&mut self) -> MemoryMap;

    /// I/O read at T-state `t` (counted by the engine, uncontended).
    fn input(&mut self, port: u16, t: u64) -> u8;

    /// I/O write at T-state `t`. Returns true if the memory map changed.
    fn output(&mut self, port: u16, value: u8, t: u64) -> bool;
}

/// Why [`Engine::run`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// `t` reached `until`.
    Time,
    /// A HALT was executed (`cpu.halted` is set).
    Halt,
    /// An EI was executed: the caller may want to deliver an interrupt
    /// after the next instruction.
    Ei,
    /// PC reached a stop point (see [`Engine::set_stops`]) and the
    /// instruction there has not been executed.
    Stop,
}

/// Runs Z80 code fast. Uncontended timing, no interrupts.
pub trait Engine {
    /// Execute from `cpu` with the T-state counter starting at `t` until it
    /// reaches `until` (instructions are not split, so it may end a little
    /// past it), or until HALT or EI. Returns the new T-state counter.
    fn run(&mut self, cpu: &mut Z80, bus: &mut dyn FastBus, t: u64, until: u64) -> (u64, Exit);

    /// Memory changed behind the engine's back (snapshot load, a POKE, a
    /// ROM trap, a memory editor): forget anything derived from it.
    fn invalidate(&mut self);

    /// Addresses where `run` must stop before executing the instruction
    /// (ROM traps, debugger breakpoints). `run` does not stop at a stop
    /// point when it is the very first instruction of the call, so the
    /// caller can resume from one.
    fn set_stops(&mut self, pcs: &[u16]);

    /// Short name for the UI, e.g. "interpreter", "LLVM".
    fn name(&self) -> &'static str;

    /// Number of entries into compiled guest code, zero for the interpreter.
    fn compiled_calls(&self) -> u64 {
        0
    }
}

/// The reference engine: the cycle-exact interpreter on an uncontended bus.
pub struct Interpreter {
    stops: Box<[u64; 1024]>,
    any_stops: bool,
}

impl Default for Interpreter {
    fn default() -> Self {
        Interpreter { stops: Box::new([0; 1024]), any_stops: false }
    }
}

struct Plain<'a> {
    bus: &'a mut dyn FastBus,
    t: u64,
}

impl Bus for Plain<'_> {
    #[inline]
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        self.t += 4;
        self.bus.read(addr)
    }
    #[inline]
    fn read(&mut self, addr: u16) -> u8 {
        self.t += 3;
        self.bus.read(addr)
    }
    #[inline]
    fn write(&mut self, addr: u16, value: u8) {
        self.t += 3;
        self.bus.write(addr, value);
    }
    #[inline]
    fn internal(&mut self, _addr: u16, n: u32) {
        self.t += n as u64;
    }
    fn input(&mut self, port: u16) -> u8 {
        self.t += 4;
        self.bus.input(port, self.t - 1)
    }
    fn output(&mut self, port: u16, value: u8) {
        self.t += 4;
        self.bus.output(port, value, self.t - 1);
    }
    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

impl Engine for Interpreter {
    fn run(&mut self, cpu: &mut Z80, bus: &mut dyn FastBus, t: u64, until: u64) -> (u64, Exit) {
        let mut plain = Plain { bus, t };
        let mut first = true;
        // A pending NMI is the caller's business too.
        while plain.t < until {
            if cpu.halted {
                return (plain.t, Exit::Halt);
            }
            let pc = cpu.pc;
            if self.any_stops && !first && self.stops[(pc >> 6) as usize] & (1 << (pc & 63)) != 0 {
                return (plain.t, Exit::Stop);
            }
            first = false;
            cpu.step(&mut plain);
            if cpu.halted {
                return (plain.t, Exit::Halt);
            }
            if cpu.ei_pending {
                return (plain.t, Exit::Ei);
            }
        }
        (plain.t, Exit::Time)
    }

    fn invalidate(&mut self) {}

    fn set_stops(&mut self, pcs: &[u16]) {
        self.stops.fill(0);
        for &pc in pcs {
            self.stops[(pc >> 6) as usize] |= 1 << (pc & 63);
        }
        self.any_stops = !pcs.is_empty();
    }

    fn name(&self) -> &'static str {
        "interpreter"
    }
}
