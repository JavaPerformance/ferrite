//! Debugger support on the emulation thread: breakpoints with conditions,
//! watchpoints, stepping (including backwards), trace, profile, and the
//! snapshot the debugger windows draw from.
//!
//! The windows disassemble, show memory and graphics from a 64K image of the
//! CPU's view of memory that is published here (10 times a second while
//! running, after every command while stopped), so scrolling and browsing
//! never wait for the emulation thread.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Emu, Event, Level};

/// A user breakpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    pub addr: u16,
    /// `zx::Condition` syntax; empty = always.
    pub condition: String,
    pub enabled: bool,
}

/// What the debugger windows want published.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebugView {
    /// Also publish this RAM bank (0-7).
    pub bank: Option<u8>,
    /// Trace capacity (0 = trace off).
    pub trace: usize,
    pub profile: bool,
    pub ay: bool,
    /// Frame budget meter.
    pub frame_usage: bool,
    /// Memory map: track reads, writes and execution.
    pub access: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DebugCmd {
    /// Stop now.
    Break,
    /// Continue.
    Run,
    Step,
    /// Run CALL/RST/DJNZ/block instructions/HALT to the next instruction.
    StepOver,
    /// Run until the current subroutine returns.
    StepOut,
    /// Run until PC reaches the address.
    RunTo(u16),
    /// Go back one instruction.
    StepBack,
    /// Go back to the start of the previous frame.
    BackFrame,
    SetBreakpoints(Vec<Breakpoint>),
    SetWatchpoints(Vec<zx::Watchpoint>),
    Poke(u16, u8),
    /// Write blocks of bytes (the assembler).
    Write(Vec<(u16, Vec<u8>)>),
    /// Write into a RAM bank (paged in or not).
    PokeBank(u8, u16, u8),
    SetPc(u16),
    /// Call a routine as if with CALL: push PC, jump (it returns where the
    /// machine was).
    Call(u16),
    ResetProfile,
}

#[derive(Clone, Debug)]
pub struct DebugSnapshot {
    pub cpu: zx::z80::Z80,
    pub model: zx::Model,
    pub tstate: u32,
    pub frame: u64,
    pub paging: String,
    pub border: u8,
    pub stop_reason: Option<zx::StopReason>,
    /// Instructions executed since power-on (consistent across step back).
    pub instructions: u64,
    /// The CPU's 64K view of memory.
    pub mem: Arc<Vec<u8>>,
    /// Increments whenever `mem` was refreshed.
    pub mem_version: u64,
    pub bank: Option<(u8, Arc<Vec<u8>>)>,
    /// Accesses since the previous refresh (bit 0 read, 1 written, 2
    /// executed per address), when the memory map tracks them.
    pub access: Arc<Vec<u8>>,
    pub trace: Arc<Vec<zx::TraceEntry>>,
    /// T-states per address (when profiling).
    pub profile: Option<Arc<Vec<u32>>>,
    pub ay: Option<[u8; 16]>,
    pub ay2: Option<[u8; 16]>,
    /// Stored states for stepping back.
    pub history: usize,
    pub has_custom_rom: bool,
}

impl DebugSnapshot {
    /// A snapshot of a machine that no emulation thread runs (`--headless`
    /// visual tests of the debugger's tabs).
    pub fn of(m: &zx::Machine) -> DebugSnapshot {
        DebugSnapshot {
            cpu: m.cpu().clone(),
            model: m.model(),
            tstate: m.frame_tstate(),
            frame: m.frame_count(),
            paging: m.paging_description(),
            border: m.border(),
            stop_reason: None,
            instructions: m.instruction_count(),
            mem: Arc::new((0..=0xFFFFu16).map(|a| m.peek(a)).collect()),
            mem_version: m.frame_count(),
            bank: None,
            access: Arc::new(Vec::new()),
            trace: Arc::new(Vec::new()),
            profile: None,
            ay: m.ay_registers(),
            ay2: m.ay2_registers(),
            history: 0,
            has_custom_rom: m.has_custom_rom(),
        }
    }
}

/// States kept for stepping back while the debugger is open: one per
/// emulated frame (true instruction count, frame, state).
pub(super) struct History {
    pub states: VecDeque<(u64, u64, Vec<u8>)>,
    pub offset: i64,
}

const HISTORY_FRAMES: usize = 150;

impl History {
    pub fn new() -> History {
        History { states: VecDeque::new(), offset: 0 }
    }
}

pub(super) struct DebugCache {
    pub snap: Option<DebugSnapshot>,
    pub mem_at: Instant,
    pub trace_at: Instant,
    pub profile_at: Instant,
    pub version: u64,
}

impl DebugCache {
    pub fn new() -> DebugCache {
        let long_ago = Instant::now() - Duration::from_secs(10);
        DebugCache { snap: None, mem_at: long_ago, trace_at: long_ago, profile_at: long_ago, version: 0 }
    }
}

pub fn describe_stop(r: &zx::StopReason) -> String {
    match *r {
        zx::StopReason::Breakpoint { pc } => format!("Breakpoint at ${pc:04X}"),
        zx::StopReason::Step { pc } => format!("Step finished at ${pc:04X}"),
        zx::StopReason::Watch { kind, address, value, pc } => {
            let what = match kind {
                zx::WatchKind::Read => "read",
                zx::WatchKind::Write => "write",
                zx::WatchKind::In => "IN",
                zx::WatchKind::Out => "OUT",
            };
            let place = if matches!(kind, zx::WatchKind::In | zx::WatchKind::Out) { "port" } else { "address" };
            format!("Watchpoint: {what} {place} ${address:04X} = ${value:02X} by the instruction at ${pc:04X}")
        }
    }
}

impl Emu {
    pub(super) fn true_instructions(&self) -> u64 {
        (self.machine.instruction_count() as i64 + self.history.offset).max(0) as u64
    }

    /// Before a frame runs while the debugger is open: remember the state.
    pub(super) fn capture_history(&mut self) {
        // (The session history covers this when it runs.)
        if self.watch_debug.is_none() || !self.rewind_supported || self.net_active() || self.travel_replaces_rewind() {
            if !self.history.states.is_empty() {
                self.history.states.clear();
            }
            return;
        }
        let state = self.machine.save_state();
        if state.is_empty() {
            return;
        }
        let entry = (self.true_instructions(), self.machine.frame_count(), state);
        self.history.states.push_back(entry);
        while self.history.states.len() > HISTORY_FRAMES {
            self.history.states.pop_front();
        }
    }

    /// Load the newest stored state at or before instruction `target`, then
    /// execute up to it exactly.
    pub(super) fn go_to_instruction(&mut self, target: u64) -> bool {
        // Drop states from "the future" (after the target).
        while self.history.states.back().is_some_and(|(n, _, _)| *n > target) {
            self.history.states.pop_back();
        }
        let Some((n, _, state)) = self.history.states.back() else {
            self.msg(Level::Warning, "No earlier state to step back to (history starts when the debugger opens)");
            return false;
        };
        let (n, state) = (*n, state.clone());
        if let Err(e) = self.machine.load_state(&state) {
            self.msg(Level::Error, format!("Step back failed: {e}"));
            return false;
        }
        // load_state keeps the machine's instruction counter: re-anchor ours.
        self.history.offset = n as i64 - self.machine.instruction_count() as i64;
        self.machine.cancel_step();
        self.machine.run_instructions(target - n);
        true
    }

    pub(super) fn debug(&mut self, d: DebugCmd) {
        // The machine moves (or is broken into): the Source tab's last stop
        // no longer describes where it is.
        let edits = matches!(
            d,
            DebugCmd::SetBreakpoints(_)
                | DebugCmd::SetWatchpoints(_)
                | DebugCmd::Poke(..)
                | DebugCmd::PokeBank(..)
                | DebugCmd::Write(_)
                | DebugCmd::ResetProfile
        );
        if !edits {
            self.src.stop = None;
        }
        // Time travel: reverse steps through the session history; steps
        // and edits are recorded (docs/studio/S4.md).
        if self.travel_debug(&d) {
            self.publish_status(true);
            return;
        }
        let travel_d = d.clone();
        match d {
            DebugCmd::Break => {
                self.src.engine.cancel_step(&mut self.machine);
                self.machine.cancel_step();
                self.debug_stopped = true;
            }
            DebugCmd::Run => {
                // Resuming on a breakpoint after a single step: step off it.
                let pc = self.machine.cpu().pc;
                // (The user's or a source line's.)
                if self.debug_stopped && self.applied_breakpoints.contains(&pc) {
                    self.machine.step_instruction();
                }
                self.debug_stopped = false;
                self.paused = false;
            }
            DebugCmd::Step => {
                self.debug_stopped = true;
                self.machine.step_instruction();
            }
            DebugCmd::StepOver => {
                self.debug_stopped = !self.machine.step_over();
                if !self.debug_stopped {
                    self.paused = false;
                }
            }
            DebugCmd::StepOut => {
                self.machine.step_out();
                self.debug_stopped = false;
                self.paused = false;
            }
            DebugCmd::RunTo(addr) => {
                self.machine.run_to(addr);
                self.debug_stopped = false;
                self.paused = false;
            }
            DebugCmd::StepBack => {
                let cur = self.true_instructions();
                if cur > 0 && self.go_to_instruction(cur - 1) {
                    self.debug_stopped = true;
                }
            }
            DebugCmd::BackFrame => {
                let frame = self.machine.frame_count();
                let cur = self.true_instructions();
                // The newest state from an earlier frame than the one we are in.
                let target =
                    self.history.states.iter().rev().find(|(n, f, _)| *f < frame && *n < cur).map(|(n, _, _)| *n);
                match target {
                    Some(t) if self.go_to_instruction(t) => self.debug_stopped = true,
                    Some(_) => {}
                    None => self.msg(Level::Warning, "No earlier frame in the history"),
                }
            }
            DebugCmd::SetBreakpoints(list) => {
                // (Conditions are set with the source breakpoints'.)
                self.user_breakpoints = list;
                self.sync_breakpoints();
            }
            DebugCmd::SetWatchpoints(list) => {
                self.watchpoints = list;
                self.sync_watchpoints();
            }
            DebugCmd::Poke(a, v) => self.machine.poke(a, v),
            DebugCmd::PokeBank(b, off, v) => self.machine.poke_ram_bank(b, off, v),
            DebugCmd::Write(chunks) => {
                let mut rom = 0;
                for (start, bytes) in &chunks {
                    for (i, b) in bytes.iter().enumerate() {
                        let a = start.wrapping_add(i as u16);
                        if a < 0x4000 && !self.machine.has_custom_rom() {
                            rom += 1;
                        }
                        self.machine.poke(a, *b);
                    }
                }
                if rom > 0 {
                    self.msg(Level::Warning, format!("{rom} bytes fell in ROM ($0000-$3FFF) and were not written"));
                }
            }
            DebugCmd::SetPc(pc) => {
                let cpu = self.machine.cpu_mut();
                cpu.pc = pc;
                cpu.halted = false;
            }
            DebugCmd::Call(addr) => {
                let (pc, sp) = (self.machine.cpu().pc, self.machine.cpu().sp.wrapping_sub(2));
                self.machine.poke(sp, pc as u8);
                self.machine.poke(sp.wrapping_add(1), (pc >> 8) as u8);
                let cpu = self.machine.cpu_mut();
                cpu.sp = sp;
                cpu.pc = addr;
                cpu.halted = false;
            }
            DebugCmd::ResetProfile => self.machine.reset_profile(),
        }
        self.travel_debug_after(&travel_d);
        self.dbg.mem_at -= Duration::from_secs(1);
        self.dbg.trace_at -= Duration::from_secs(1);
        self.dbg.profile_at -= Duration::from_secs(1);
        self.publish_status(true);
    }

    /// Switch trace/profiling on or off as the windows require.
    pub(super) fn apply_debug_view(&mut self) {
        let view = self.watch_debug.unwrap_or_default();
        if view.trace != self.trace_cap {
            self.machine.set_trace(view.trace);
            self.trace_cap = view.trace;
        }
        if view.profile != self.profiling {
            self.machine.set_profiling(view.profile);
            self.profiling = view.profile;
        }
        if view.access != self.access_on {
            self.machine.set_access_tracking(view.access);
            self.access_on = view.access;
        }
        self.apply_usage();
        if self.watch_debug.is_none() {
            self.history.states.clear();
            self.dbg.snap = None;
        }
    }

    /// The debugger snapshot, refreshed as far as it is due.
    pub(super) fn debug_snapshot(&mut self, force: bool) -> Option<DebugSnapshot> {
        let view = self.watch_debug?;
        let now = Instant::now();
        let stopped = self.debug_stopped || self.paused;
        let due = |at: Instant, every: u64| force || now.duration_since(at) >= Duration::from_millis(every);
        let m = &self.machine;
        let mem_due = due(self.dbg.mem_at, if stopped { 0 } else { 100 }) || self.dbg.snap.is_none();
        let mut snap = match self.dbg.snap.take() {
            Some(s) => s,
            None => DebugSnapshot {
                cpu: m.cpu().clone(),
                model: m.model(),
                tstate: 0,
                frame: 0,
                paging: String::new(),
                border: 0,
                stop_reason: None,
                instructions: 0,
                mem: Arc::new(vec![0; 65536]),
                mem_version: 0,
                bank: None,
                access: Arc::new(Vec::new()),
                trace: Arc::new(Vec::new()),
                profile: None,
                ay: None,
                ay2: None,
                history: 0,
                has_custom_rom: false,
            },
        };
        snap.cpu = m.cpu().clone();
        snap.model = m.model();
        snap.tstate = m.frame_tstate();
        snap.frame = m.frame_count();
        snap.border = m.border();
        snap.stop_reason = if self.debug_stopped { m.stop_reason() } else { None };
        snap.instructions = self.true_instructions();
        snap.history = self.history.states.len();
        if self.travel_active() {
            // Back steps go through the session history.
            snap.history = snap.history.max(self.travel.h.keyframe_count());
        }
        snap.has_custom_rom = m.has_custom_rom();
        if mem_due {
            self.dbg.mem_at = now;
            self.dbg.version += 1;
            snap.mem = Arc::new((0..=0xFFFFu16).map(|a| m.peek(a)).collect());
            snap.mem_version = self.dbg.version;
            snap.paging = m.paging_description();
            snap.bank = view.bank.map(|b| (b, Arc::new(m.ram_bank(b).to_vec())));
        }
        if view.ay {
            snap.ay = m.ay_registers();
            snap.ay2 = m.ay2_registers();
        }
        if view.trace > 0 && due(self.dbg.trace_at, if stopped { 0 } else { 250 }) {
            self.dbg.trace_at = now;
            snap.trace = Arc::new(m.trace());
        } else if view.trace == 0 && !snap.trace.is_empty() {
            snap.trace = Arc::new(Vec::new());
        }
        if view.profile && due(self.dbg.profile_at, 500) {
            self.dbg.profile_at = now;
            snap.profile = m.profile().map(|p| Arc::new(p.to_vec()));
        } else if !view.profile {
            snap.profile = None;
        }
        if mem_due && view.access {
            snap.access = Arc::new(self.machine.take_access_map());
        }
        self.dbg.snap = Some(snap.clone());
        Some(snap)
    }

    /// Record frames while the performance view is watched (not in
    /// netplay: rollbacks run frames again).
    pub(super) fn apply_perf(&mut self) {
        // (The performance view, or the Source tab's profile.)
        let want = (self.watch_perf || self.perf.source.is_some()) && self.net.is_none();
        self.machine.set_perf(want.then(|| self.perf.config()));
    }

    /// Measure frame usage while the meter or the budget bar shows it.
    pub(super) fn apply_usage(&mut self) {
        let want = self.settings.budget_overlay || self.watch_debug.is_some_and(|v| v.frame_usage);
        if want != self.usage_on {
            self.machine.set_frame_usage(want);
            self.usage_on = want;
        }
    }

    pub(super) fn usage_info(&self) -> Option<super::UsageInfo> {
        if !self.usage_on {
            return None;
        }
        super::UsageInfo::of(&self.machine)
    }

    /// `run_frame` stopped early: breakpoint, watchpoint or finished step.
    pub(super) fn debug_stop(&mut self) {
        self.debug_stopped = true;
        let reason = self.machine.stop_reason();
        self.shared.event(Event::DebugStop(reason));
    }
}
