//! Native BASIC (`llvm` feature): when the 48K BASIC ROM enters its RUN
//! routine, the program is compiled with zx-basic and run as native code
//! against the Spectrum's screen, keyboard and sound while the CPU is held.
//! A program the compiler does not take is left to the ROM.
//!
//! The speedup shown afterwards is measured, not guessed: a copy of the
//! machine as it was at RUN runs the same program on the emulated ROM on a
//! worker thread (CPU speed 4096, at most a few seconds); its emulated time
//! over the native wall time is the speedup.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use super::{Emu, Level};

/// The ROM's RUN command routine.
pub const RUN_CMD: u16 = 0x1EA1;
/// MAIN-4: the report is about to be printed.
const MAIN_4: u16 = 0x1303;
/// The "scroll?" prompt, and where scrolling carries on without it.
const SCROLL_PROMPT: u16 = 0x0C8D;
const SCROLL_DO: u16 = 0x0CD2;
/// Wall time for the ROM comparison run.
const PROBE_LIMIT: Duration = Duration::from_secs(4);
/// How long the speedup stays in the status line.
const SHOW_RESULT: Duration = Duration::from_secs(10);

/// The ROM comparison: emulated seconds, and whether the ROM finished.
type Probe = Receiver<(f64, bool)>;

pub(super) struct NativeBasic {
    /// The 48K ROM's bytes at RUN_CMD: the 48 BASIC ROM is paged when
    /// memory there matches.
    signature: Vec<u8>,
    program: Option<zx_basic::Program>,
    /// Native time spent so far, and whether the program waited (INPUT,
    /// PAUSE, INKEY$...): then there is nothing to compare.
    busy: Duration,
    waited: bool,
    probe: Option<Probe>,
    pending: Option<(Duration, bool, Option<Probe>)>,
    pub shown: Option<(String, Instant)>,
}

impl NativeBasic {
    pub fn new() -> NativeBasic {
        let m = zx::Machine::new(zx::Model::Spectrum48k);
        NativeBasic {
            signature: (0..24).map(|i| m.peek(RUN_CMD + i)).collect(),
            program: None,
            busy: Duration::ZERO,
            waited: false,
            probe: None,
            pending: None,
            shown: None,
        }
    }

    pub fn running(&self) -> bool {
        self.program.is_some()
    }

    /// Drop a program in progress; true if there was one.
    pub fn cancel(&mut self) -> bool {
        self.probe = None;
        self.program.take().is_some()
    }
}

/// Run the program on the emulated ROM from the state at RUN; emulated
/// seconds until its report (or until the time limit).
fn rom_probe(model: zx::Model, state: Vec<u8>) -> Probe {
    let (tx, rx) = mpsc::channel();
    let r = std::thread::Builder::new().name("basic-rom-probe".into()).spawn(move || {
        let mut m = zx::Machine::new(model);
        if m.load_state(&state).is_err() {
            return;
        }
        let speed = 4096;
        m.set_cpu_speed(speed);
        m.set_breakpoints(&[MAIN_4, SCROLL_PROMPT]);
        m.set_frame_skip(true);
        let t0 = Instant::now();
        let mut frames = 0u64;
        let mut tstates_left = 0u64;
        let finished = loop {
            let st = m.run_frame();
            if st.breakpoint {
                match m.cpu().pc {
                    SCROLL_PROMPT => {
                        // As the native side does: no prompt.
                        let b = m.cpu().b();
                        m.poke(23692, 0x18u8.wrapping_sub(b));
                        m.cpu_mut().pc = SCROLL_DO;
                        m.step_instruction();
                        continue;
                    }
                    MAIN_4 => {
                        tstates_left = m.frame_tstate() as u64;
                        break true;
                    }
                    _ => {
                        m.step_instruction();
                        continue;
                    }
                }
            }
            frames += 1;
            if t0.elapsed() > PROBE_LIMIT {
                break false;
            }
        };
        let frame_t = model.frame_tstates() as f64;
        let emulated = (frames as f64 * speed as f64 + tstates_left as f64 / frame_t) / model.frame_hz();
        let _ = tx.send((emulated, finished));
    });
    if let Err(e) = r {
        log::warn!("no ROM comparison run: {e}");
    }
    rx
}

fn speedup_text(x: f64) -> String {
    if x >= 1e6 {
        format!("{:.1} million", x / 1e6)
    } else if x >= 1e4 {
        format!("{:.0} 000", x / 1000.0)
    } else {
        format!("{x:.0}")
    }
}

impl Emu {
    /// Native BASIC can take over now (not during netplay or RZX).
    pub(super) fn native_basic_allowed(&self) -> bool {
        self.settings.native_basic && self.net.is_none() && !self.rzx_active() && self.basic.is_some()
    }

    /// `run_frame` stopped at a breakpoint: true if it was the RUN hook
    /// (handled here, not a debugger stop).
    pub(super) fn basic_breakpoint(&mut self) -> bool {
        if self.machine.cpu().pc != RUN_CMD
            || self.basic.is_none()
            || self.user_breakpoints.iter().any(|b| b.enabled && b.addr == RUN_CMD)
        {
            return false;
        }
        if !self.native_basic_allowed() {
            // The hook from before RZX or switching off: carry on.
            self.machine.step_instruction();
            return true;
        }
        let Some(nb) = self.basic.as_mut() else { return false };
        let paged = (0..nb.signature.len() as u16).all(|i| self.machine.peek(RUN_CMD + i) == nb.signature[i as usize]);
        if !paged {
            // Another ROM's code at this address: carry on.
            self.machine.step_instruction();
            return true;
        }
        let opts = zx_basic::Options { exact_arithmetic: self.settings.exact_arithmetic };
        let t0 = Instant::now();
        match zx_basic::compile_from_machine_with(&self.machine, opts) {
            Ok(p) => {
                let compile = t0.elapsed();
                let probe = rom_probe(self.machine.model(), self.machine.save_state());
                // Run RUN's first instruction: it clears the machine's
                // "resume past this breakpoint" state (the native run
                // replaces the routine; the editor's stack is rebuilt).
                self.machine.step_instruction();
                self.machine.set_cpu_held(true);
                nb.program = Some(p);
                nb.busy = Duration::ZERO;
                nb.waited = false;
                nb.probe = Some(probe);
                nb.shown = None;
                log::info!("BASIC compiled natively in {:.0} ms", compile.as_secs_f64() * 1000.0);
            }
            Err(e) => {
                // Left to the ROM.
                nb.shown = Some((format!("BASIC on the ROM: {e}"), Instant::now()));
                self.machine.step_instruction();
                self.msg(Level::Info, format!("Native BASIC: {e} (the ROM runs the program)"));
            }
        }
        true
    }

    /// Before each frame: give the native program its time slice.
    pub(super) fn basic_frame(&mut self) {
        let Some(nb) = self.basic.as_mut() else { return };
        // A finished program's ROM comparison.
        if let Some((native, waited, Some(rx))) = &nb.pending
            && let Ok((rom, finished)) = rx.try_recv()
        {
            let (native, waited) = (*native, *waited);
            nb.pending = None;
            let x = rom / native.as_secs_f64().max(1e-6);
            let text = if waited {
                "BASIC native (interactive)".to_string()
            } else if finished {
                format!("BASIC native ×{}", speedup_text(x))
            } else {
                format!("BASIC native ×{}+", speedup_text(x))
            };
            if !waited {
                let rom_t = if finished { format!("{rom:.1} s") } else { format!("over {rom:.0} s") };
                let msg = format!(
                    "Native BASIC: {:.1} ms; the ROM takes {rom_t}: about {}{} times faster",
                    native.as_secs_f64() * 1000.0,
                    speedup_text(x),
                    if finished { "" } else { "+" }
                );
                self.shared.event(super::Event::Message(Level::Info, msg));
            }
            if let Some(nb) = self.basic.as_mut() {
                nb.shown = Some((text, Instant::now()));
            }
        }
        let Some(nb) = self.basic.as_mut() else { return };
        if nb.shown.as_ref().is_some_and(|(_, t)| t.elapsed() > SHOW_RESULT) {
            nb.shown = None;
        }
        let Some(p) = nb.program.as_mut() else { return };
        if !self.settings.native_basic || self.net.is_some() {
            // Switched off mid-run: stop as BREAK would not; hand back.
            nb.program = None;
            zx_basic::return_to_editor(&mut self.machine);
            self.machine.set_cpu_held(false);
            return;
        }
        let t0 = Instant::now();
        let state = p.run(&mut self.machine, Duration::from_millis(15));
        nb.busy += t0.elapsed();
        match state {
            zx_basic::RunState::Running => {}
            zx_basic::RunState::Waiting => nb.waited = true,
            zx_basic::RunState::Finished(report) => {
                nb.program = None;
                zx_basic::return_to_editor(&mut self.machine);
                self.machine.set_cpu_held(false);
                let probe = nb.probe.take();
                nb.pending = Some((nb.busy, nb.waited, probe));
                nb.shown = Some(("BASIC native".into(), Instant::now()));
                log::info!("native BASIC finished: {} ({:.2} ms)", report.message, nb.busy.as_secs_f64() * 1000.0);
            }
        }
    }

    /// For the status line.
    pub(super) fn basic_status(&self) -> Option<String> {
        let nb = self.basic.as_ref()?;
        if nb.running() {
            return Some("BASIC native".into());
        }
        nb.shown.as_ref().map(|(t, _)| t.clone())
    }
}
