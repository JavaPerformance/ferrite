//! Zilog Z80 CPU core.
//!
//! # Timing contract: the bus owns the clock
//!
//! The CPU does not count T-states itself. Every [`Bus`] method models one
//! machine cycle (or a run of internal T-states) and the bus advances its own
//! clock by the cycle length *plus any wait states it decides to insert*
//! (ZX Spectrum memory/I-O contention). The CPU calls the methods at T1 of
//! each cycle, in exactly the order and with exactly the addresses a real Z80
//! puts on the bus. This is the same sequence the FUSE test suite records as
//! `MC/MR/MW/PC/PR/PW` events, so the FUSE expected output can be checked
//! event for event.
//!
//! The machine drives the CPU with [`Z80::step`], one instruction (or one
//! interrupt acceptance, or one HALT M1 cycle) at a time, comparing its own
//! clock with the end of the frame between steps.
//!
//! The machine should mark its `Bus` methods `#[inline]`: `step` is generic
//! and monomorphised for the concrete bus, so the whole instruction including
//! its bus cycles compiles into straight-line code. `step` never allocates.
//!
//! # Behaviour summary
//!
//! * `step` runs a complete instruction including every DD/FD/CB/ED prefix
//!   (a chain such as `DD FD DD 21 nn nn` is one step), so no interrupt can be
//!   accepted inside a prefix chain.
//! * At each step boundary: a latched NMI is accepted first; otherwise
//!   [`Bus::int_line`] is consulted only when IFF1 is set and the previous
//!   instruction was not EI, and a maskable interrupt is accepted if it
//!   returns true.
//! * HALT: PC advances past the HALT opcode as for any instruction and
//!   `halted` is set; each following step is one NOP M1 cycle fetching from
//!   PC (the byte after HALT) without incrementing it, until an interrupt or
//!   NMI pushes that PC. (FUSE instead keeps PC on the HALT opcode; snapshot
//!   loaders converting from that convention add 1 to PC when they set
//!   `halted`.)
//! * Undocumented behaviour is emulated as on the NMOS Z80A of the
//!   Spectrum: X/Y flags everywhere, MEMPTR, Q for SCF/CCF, the LD A,I/R
//!   P/V bug, `OUT (C),0`, and the X/Y/H/P changes of interrupted
//!   (repeating) block instructions. See README.md for the details.

#![forbid(unsafe_code)]

mod disasm;
mod exec;
pub mod fast;
mod tables;
pub use disasm::disassemble;

/// Flag bits of F. X and Y are the undocumented bits 3 and 5.
pub mod flags {
    pub const C: u8 = 0x01;
    pub const N: u8 = 0x02;
    /// Parity / overflow.
    pub const P: u8 = 0x04;
    pub const X: u8 = 0x08;
    pub const H: u8 = 0x10;
    pub const Y: u8 = 0x20;
    pub const Z: u8 = 0x40;
    pub const S: u8 = 0x80;
}

/// Memory and I/O as seen by the CPU. See the crate docs for the timing
/// contract: each method advances the bus clock by the stated number of
/// T-states plus any wait states the machine inserts.
pub trait Bus {
    /// M1 opcode fetch from `addr`: 4 T-states (T1-T2 read, T3-T4 refresh
    /// with `ir` = I<<8 | R on the address bus). Returns the opcode byte.
    /// Also used for the opcode bytes after CB/DD/ED/FD prefixes (which are
    /// M1 cycles), but *not* for the displacement and the final opcode byte
    /// of DD CB d op / FD CB d op, which are ordinary reads. Also used for
    /// each NOP cycle while halted (at PC, the byte after the HALT) and for
    /// the NMI acknowledge cycle (opcode discarded); `ir` carries R before
    /// its increment.
    fn fetch(&mut self, addr: u16, ir: u16) -> u8;

    /// Memory read: 3 T-states.
    fn read(&mut self, addr: u16) -> u8;

    /// Memory write: 3 T-states.
    fn write(&mut self, addr: u16, value: u8);

    /// `n` internal T-states with `addr` on the address bus and no MREQ
    /// (for example the 5 extra T-states of `LD A,(IX+d)` with the
    /// displacement's address on the bus, or the 2 extra T-states of
    /// `INC SP` with IR on the bus). On a 48K/128K Spectrum each of these
    /// T-states is contended separately when `addr` is in contended memory.
    fn internal(&mut self, addr: u16, n: u32);

    /// I/O read: 4 T-states (the machine applies its own I/O contention
    /// pattern). Returns the data byte.
    fn input(&mut self, port: u16) -> u8;

    /// I/O write: 4 T-states.
    fn output(&mut self, port: u16, value: u8);

    /// Maskable interrupt acknowledge: the special M1 cycle with two
    /// automatic wait states plus the following internal T-state, 7 T-states
    /// in total, never contended. Returns the byte on the data bus (the IM 2
    /// vector low byte / the IM 0 opcode; 0xFF on an unmodified Spectrum).
    fn int_ack(&mut self) -> u8;

    /// Level of the /INT line (true = asserted), sampled by the CPU at the
    /// end of every instruction. (Only called when the interrupt could be
    /// accepted: IFF1 set and the previous instruction not EI.)
    fn int_line(&mut self) -> bool;
}

/// Register file and internal state. All fields are public so that machines
/// can load and save snapshots and debuggers can inspect everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Z80 {
    pub af: u16,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    /// The alternate set AF', BC', DE', HL'.
    pub af_alt: u16,
    pub bc_alt: u16,
    pub de_alt: u16,
    pub hl_alt: u16,
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
    /// MEMPTR, the internal register that leaks into the X/Y flags of BIT n,(HL).
    pub wz: u16,
    pub i: u8,
    /// Bit 7 is only changed by LD R,A; bits 0-6 count M1 cycles.
    pub r: u8,
    pub iff1: bool,
    pub iff2: bool,
    /// Interrupt mode 0, 1 or 2.
    pub im: u8,
    /// True after HALT until an interrupt or NMI is accepted.
    pub halted: bool,
    /// The flags written by the previous instruction, or 0 if it did not
    /// change F (the "Q" register; affects X/Y of SCF and CCF).
    pub q: u8,
    /// The previous instruction was EI (or a DD/FD prefix): a maskable
    /// interrupt is not accepted at this boundary.
    pub ei_pending: bool,
    /// An NMI edge has been latched and is accepted at the next boundary.
    pub nmi_pending: bool,
    /// The previous instruction was LD A,I or LD A,R (an interrupt accepted
    /// right after it resets P/V, the NMOS Z80 bug).
    pub ld_a_ir: bool,
}

impl Z80 {
    /// A CPU in the power-on state (see [`Z80::reset`]).
    pub fn new() -> Self {
        Z80 { af: 0xFFFF, sp: 0xFFFF, ..Default::default() }
    }

    /// /RESET: PC = 0, I = R = 0, IFF1 = IFF2 = false, IM 0, WZ = 0, not
    /// halted, AF = SP = 0xFFFF; other registers keep their values.
    pub fn reset(&mut self) {
        self.pc = 0;
        self.i = 0;
        self.r = 0;
        self.iff1 = false;
        self.iff2 = false;
        self.im = 0;
        self.wz = 0;
        self.halted = false;
        self.af = 0xFFFF;
        self.sp = 0xFFFF;
        self.q = 0;
        self.ei_pending = false;
        self.nmi_pending = false;
        self.ld_a_ir = false;
    }

    /// Latch an NMI edge; it is accepted at the next instruction boundary.
    pub fn nmi(&mut self) {
        self.nmi_pending = true;
    }

    /// Execute one complete instruction (including any prefixes), or accept
    /// one NMI / maskable interrupt, or perform one 4 T-state HALT cycle.
    #[inline]
    pub fn step<B: Bus>(&mut self, bus: &mut B) {
        self.step_impl(bus);
    }

    // Byte access helpers.
    #[inline] pub fn a(&self) -> u8 { (self.af >> 8) as u8 }
    #[inline] pub fn f(&self) -> u8 { self.af as u8 }
    #[inline] pub fn b(&self) -> u8 { (self.bc >> 8) as u8 }
    #[inline] pub fn c(&self) -> u8 { self.bc as u8 }
    #[inline] pub fn d(&self) -> u8 { (self.de >> 8) as u8 }
    #[inline] pub fn e(&self) -> u8 { self.de as u8 }
    #[inline] pub fn h(&self) -> u8 { (self.hl >> 8) as u8 }
    #[inline] pub fn l(&self) -> u8 { self.hl as u8 }
    #[inline] pub fn set_a(&mut self, v: u8) { self.af = (self.af & 0x00FF) | (v as u16) << 8; }
    #[inline] pub fn set_f(&mut self, v: u8) { self.af = (self.af & 0xFF00) | v as u16; }
    /// I << 8 | R, as placed on the address bus during refresh.
    #[inline] pub fn ir(&self) -> u16 { (self.i as u16) << 8 | self.r as u16 }
}
