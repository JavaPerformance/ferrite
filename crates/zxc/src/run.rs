//! Running a build in a headless 48K Spectrum (`zx::Machine`): the
//! program is poked into a machine booted to BASIC and called the way
//! `RANDOMIZE USR` would call it (interrupts off by default, so T-states
//! are exact for code at 8000 and above). Used by the CLI's `run` and by
//! the end-to-end and stepping tests.

use std::sync::OnceLock;

use zx::{Machine, Model};

use crate::Build;

/// Frames until the 48K ROM has finished its start-up.
const BOOT_FRAMES: u64 = 160;

/// A 48K machine booted to BASIC (state cached after the first boot).
pub fn booted() -> Box<Machine> {
    static STATE: OnceLock<Vec<u8>> = OnceLock::new();
    let mut m = Machine::new_boxed(Model::Spectrum48k);
    let state = STATE.get_or_init(|| {
        let mut b = Machine::new_boxed(Model::Spectrum48k);
        b.set_options(zx::Options { tape_sound: false, ..Default::default() });
        while b.frame_count() < BOOT_FRAMES {
            b.run_frame();
        }
        b.save_state()
    });
    m.load_state(state).expect("boot state");
    m
}

/// The outcome of a run.
pub struct Run {
    pub machine: Box<Machine>,
    /// The program returned (to the caller's address with the stack back).
    pub returned: bool,
    /// T-states used.
    pub tstates: u64,
    pub steps: u64,
    /// BC at the end (`USR`'s value: `main`'s result through the start-up).
    pub bc: u16,
    pub hl: u16,
}

/// A call in progress: step it one instruction at a time.
pub struct Session {
    pub machine: Box<Machine>,
    ret: u16,
    sp0: u16,
    frame: u64,
    pub tstates: u64,
    pub steps: u64,
}

impl Session {
    /// Load `b` into a booted machine and set up a call of `entry` (the
    /// build's entry when `None`).
    pub fn new(b: &Build, entry: Option<u16>, interrupts: bool) -> Session {
        Session::from_image(&b.image(), entry.unwrap_or(b.entry), interrupts)
    }

    /// Load a memory image into a booted machine and set up a call of
    /// `entry` (as `RANDOMIZE USR` does, with interrupts on or off).
    pub fn from_image(image: &[(u16, Vec<u8>)], entry: u16, interrupts: bool) -> Session {
        let mut m = booted();
        for (a, bytes) in image {
            for (i, x) in bytes.iter().enumerate() {
                m.poke(a.wrapping_add(i as u16), *x);
            }
        }
        let ret = m.cpu().pc;
        let sp0 = m.cpu().sp;
        let slot = sp0.wrapping_sub(2);
        m.poke(slot, ret as u8);
        m.poke(slot.wrapping_add(1), (ret >> 8) as u8);
        {
            let c = m.cpu_mut();
            c.sp = slot;
            c.pc = entry;
            c.halted = false;
            c.ei_pending = false;
            c.iff1 = interrupts;
            c.iff2 = interrupts;
        }
        let frame = m.model().frame_tstates() as u64;
        Session { machine: m, ret, sp0, frame, tstates: 0, steps: 0 }
    }

    pub fn pc(&self) -> u16 {
        self.machine.cpu().pc
    }

    /// Has the call returned?
    pub fn done(&self) -> bool {
        let c = self.machine.cpu();
        c.pc == self.ret && c.sp == self.sp0
    }

    /// One instruction.
    pub fn step(&mut self) {
        let m = &mut self.machine;
        let (f0, t0) = (m.frame_count(), m.frame_tstate());
        m.step_instruction();
        let dt = (m.frame_count() - f0) as i64 * self.frame as i64 + m.frame_tstate() as i64 - t0 as i64;
        self.tstates += dt.max(0) as u64;
        self.steps += 1;
    }

    /// Run until the call returns or `max_tstates` pass.
    pub fn finish(mut self, max_tstates: u64) -> Run {
        while !self.done() && self.tstates < max_tstates {
            self.step();
        }
        let returned = self.done();
        let c = self.machine.cpu();
        let (bc, hl) = (c.bc, c.hl);
        Run { machine: self.machine, returned, tstates: self.tstates, steps: self.steps, bc, hl }
    }

    /// Debugger view of the registers.
    pub fn regs(&self) -> zxc_debug::Regs {
        let c = self.machine.cpu();
        zxc_debug::Regs { af: c.af, bc: c.bc, de: c.de, hl: c.hl, ix: c.ix, iy: c.iy, sp: c.sp, pc: c.pc }
    }
}

/// Run a program from its entry point.
pub fn run(b: &Build, max_tstates: u64) -> Run {
    Session::new(b, None, false).finish(max_tstates)
}

/// The screen as text: each 8x8 cell matched against the ROM character
/// set (characters 32-127, also inverted); cells that match nothing are
/// `?`. One line per row, trailing spaces kept (32 columns).
pub fn screen_text(m: &Machine) -> String {
    let mut font: Vec<([u8; 8], char)> = Vec::new();
    for c in 32u16..128 {
        let mut g = [0u8; 8];
        for (k, x) in g.iter_mut().enumerate() {
            *x = m.peek(0x3D00 + (c - 32) * 8 + k as u16);
        }
        font.push((g, c as u8 as char));
    }
    let mut out = String::new();
    for row in 0..24u16 {
        for col in 0..32u16 {
            let mut g = [0u8; 8];
            for (k, x) in g.iter_mut().enumerate() {
                let y = row * 8 + k as u16;
                let a = 0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
                *x = m.peek(a);
            }
            let inv = g.map(|x| !x);
            let ch = font.iter().find(|(f, _)| *f == g || *f == inv).map_or('?', |(_, c)| *c);
            out.push(ch);
        }
        out.push('\n');
    }
    out
}
