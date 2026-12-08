//! Sinclair BASIC to native code (LLVM), running against a ZX Spectrum's
//! screen, keyboard and sound.
//!
//! The BASIC program in a [`zx::Machine`]'s memory (or a text listing) is
//! parsed with the ROM's syntax rules and compiled to one resumable native
//! function. [`Program::run`] executes it for a time budget and returns,
//! so the frontend can draw the frame (the Z80 is held meanwhile with
//! `Machine::set_cpu_held`); output goes to the machine's screen memory
//! through faithful ports of the ROM's PRINT, PLOT, DRAW and CIRCLE
//! routines, numbers are printed by a bit-exact port of PRINT-FP, and the
//! report appears in the lower screen like the ROM's.
//!
//! See the crate's README.md for the language subset, the architecture and
//! where results can differ from the ROM.

mod codegen;
mod eval;
mod ffi;
mod gfx;
mod input;
mod num;
mod parse;
pub use zx_romfp as romfp;
mod rt;
mod screen;
mod tokens;

use std::time::{Duration, Instant};

pub use tokens::tokenize_listing;

/// A program that cannot be compiled natively (the ROM can still run it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    pub line: u16,
    pub statement: u8,
    pub message: String,
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 && self.statement == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "{}, {}:{}", self.message, self.line, self.statement)
        }
    }
}

impl std::error::Error for CompileError {}

/// The report a program ended with, as the ROM prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// '0'..'9', 'A'..'R'.
    pub code: char,
    /// e.g. "0 OK, 40:1".
    pub message: String,
    pub line: u16,
    pub statement: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunState {
    /// The time budget ran out; call `run` again next frame.
    Running,
    /// Waiting for time to pass or a key (PAUSE, BEEP, INPUT, a loop
    /// polling INKEY$).
    Waiting,
    /// The program has ended (successfully or with an error report).
    Finished(Report),
}

/// Compilation options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Use the ROM's 5-byte floating point for all arithmetic (bit-exact
    /// results, slower) instead of f64.
    pub exact_arithmetic: bool,
}

/// A compiled program and its running state.
pub struct Program {
    jit: codegen::Jit,
    layout: codegen::Layout,
    rt: Box<rt::Rt>,
    vars: Vec<f64>,
    finished: Option<Report>,
    started: bool,
    frames: u64,
}

// SAFETY: the raw pointers inside (the machine during `run`, array data
// owned by the runtime) are only used by the thread calling `run`.
unsafe impl Send for Program {}

/// System variables holding the program's extent.
const PROG: u16 = 23635;
const VARS: u16 = 23627;

/// Compile the BASIC program held in the machine's memory (PROG..VARS).
pub fn compile_from_machine(m: &zx::Machine) -> Result<Program, CompileError> {
    compile_from_machine_with(m, Options::default())
}

pub fn compile_from_machine_with(m: &zx::Machine, opts: Options) -> Result<Program, CompileError> {
    let prog = m.peek(PROG) as u16 | (m.peek(PROG + 1) as u16) << 8;
    let vars = m.peek(VARS) as u16 | (m.peek(VARS + 1) as u16) << 8;
    if vars < prog {
        return Err(CompileError { line: 0, statement: 0, message: "corrupt system variables PROG/VARS".into() });
    }
    let bytes: Vec<u8> = (prog..vars).map(|a| m.peek(a)).collect();
    compile_bytes(&bytes, opts)
}

/// Compile a text listing ("10 PRINT AT 10,6;\"HI\"").
pub fn compile_listing(text: &str) -> Result<Program, CompileError> {
    compile_listing_with(text, Options::default())
}

pub fn compile_listing_with(text: &str, opts: Options) -> Result<Program, CompileError> {
    let bytes = tokenize_listing(text)?;
    compile_bytes(&bytes, opts)
}

/// Compile tokenised program bytes (lines as the ROM stores them).
pub fn compile_bytes(bytes: &[u8], opts: Options) -> Result<Program, CompileError> {
    let prog = parse::parse_program(bytes)?;
    let (jit, info) = codegen::compile(&prog, opts.exact_arithmetic)?;
    let line_numbers: Vec<u16> = prog.lines.iter().map(|l| l.number).collect();
    let mut rt = rt::Rt::new(
        prog.syms.clone(),
        prog.defs.clone(),
        prog.data.clone(),
        prog.data_from_line.clone(),
        line_numbers,
        info.lits,
        opts.exact_arithmetic,
    );
    let layout = info.layout;
    rt.positions = info.positions;
    rt.line_first_id = info.line_first_id;
    rt.vars_len = layout.n_num;
    rt.label_slots = (0..26u8).filter_map(|l| layout.for_index[l as usize].map(|k| (layout.label(k), l))).collect();
    let mut vars = vec![0.0; layout.total().max(1)];
    for v in vars.iter_mut().take(layout.n_num) {
        *v = f64::from_bits(rt::UNDEF_BITS);
    }
    Ok(Program { jit, layout, rt, vars, finished: None, started: false, frames: 0 })
}

impl Program {
    /// Run for up to `budget` of wall time (then return Running), or until
    /// the program waits or ends. Call once per displayed frame, then
    /// `m.run_frame()`; the CPU should be held (`m.set_cpu_held(true)`).
    /// Each call after the first stands for one 50 Hz interrupt (FRAMES,
    /// the keyboard).
    pub fn run(&mut self, m: &mut zx::Machine, budget: Duration) -> RunState {
        if let Some(r) = &self.finished {
            return RunState::Finished(r.clone());
        }
        self.rt.machine = m as *mut zx::Machine;
        self.rt.h.err = 0;
        if !self.started {
            self.started = true;
            self.rt.load_memory();
            self.rt.new_frame = false;
            if let Err(code) = self.rt.run_start() {
                self.rt.print_report(code, 0, 1);
                return self.finish();
            }
        } else {
            self.rt.interrupt();
            self.rt.new_frame = true;
            self.frames += 1;
        }
        self.rt.deadline = Instant::now() + budget;
        self.rt.h.budget = self.rt.throttle.unwrap_or(rt::BUDGET);
        let rtp: *mut rt::Rt = &mut *self.rt;
        // SAFETY: the generated code only touches the runtime and the
        // variable block, both alive for the call.
        let r = unsafe { (self.jit.entry)(rtp, self.vars.as_mut_ptr()) };
        match r {
            codegen::RET_RUNNING => {
                self.rt.flush_memory();
                self.rt.machine = std::ptr::null_mut();
                RunState::Running
            }
            codegen::RET_WAITING => {
                self.rt.flush_memory();
                self.rt.machine = std::ptr::null_mut();
                RunState::Waiting
            }
            _ => self.finish(),
        }
    }

    fn finish(&mut self) -> RunState {
        let l = &self.layout;
        self.rt.write_variables(&self.vars, l.n_num, &l.for_index);
        self.rt.flush_memory();
        self.rt.machine = std::ptr::null_mut();
        let p = self.rt.report.unwrap_or(rt::ReportPos { code: rt::E_OK, line: 0, stmt: 0 });
        let message = rt::Rt::report_text(p.code, p.line, p.stmt);
        let report = Report { code: message.chars().next().unwrap_or('?'), message, line: p.line, statement: p.stmt };
        self.finished = Some(report.clone());
        RunState::Finished(report)
    }

    /// The report, once finished.
    pub fn report(&self) -> Option<&Report> {
        self.finished.as_ref()
    }

    /// Limit the work done per frame: `Some(n)` allows about n loop
    /// iterations (jumps back) per frame, with PRINT, PLOT etc. counting
    /// as several, so BASIC games written for the ROM's speed stay
    /// playable (a few dozen is roughly the ROM's pace for simple loops).
    /// `None` (default): as fast as possible.
    pub fn set_throttle(&mut self, per_frame: Option<u32>) {
        self.rt.throttle = per_frame.map(|n| n.clamp(1, i32::MAX as u32) as i32);
    }

    /// Frames (interrupts) the program has run for.
    pub fn frames(&self) -> u64 {
        self.frames
    }
}

/// Put the 48K BASIC ROM's editor back in charge after a native run, the
/// way the ROM continues after printing a report (MAIN-2 with the stack of
/// a fresh CLEAR). Call before releasing the CPU (`set_cpu_held(false)`).
/// Only for machines with the 48K BASIC ROM paged in (48K, or 128K
/// models in 48 BASIC mode).
pub fn return_to_editor(m: &mut zx::Machine) {
    let rd = |m: &zx::Machine, a: u16| m.peek(a) as u16 | (m.peek(a + 1) as u16) << 8;
    let ramtop = rd(m, 0x5CB2);
    m.poke(ramtop, 0x3E);
    let sp = ramtop.wrapping_sub(1);
    let err_sp = sp.wrapping_sub(2);
    m.poke(err_sp, 0x03);
    m.poke(err_sp.wrapping_add(1), 0x13);
    m.poke(0x5C3D, err_sp as u8);
    m.poke(0x5C3E, (err_sp >> 8) as u8);
    let cpu = m.cpu_mut();
    cpu.sp = err_sp.wrapping_add(2);
    cpu.pc = 0x12AC;
    cpu.iy = 0x5C3A;
    cpu.im = 1;
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.halted = false;
}
