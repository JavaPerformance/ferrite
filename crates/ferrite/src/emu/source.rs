//! Source-level debugging on the emulation thread (compilers milestone
//! M5): the `zxdb` engine, owned here next to the machine. Its
//! breakpoints (by file and line, with conditions in the source language
//! lowered to the emulator's) and data breakpoints are merged with the
//! user's address breakpoints and watchpoints; its stops are classified
//! in the frame loop (a condition only the engine can test resumes there,
//! with no round trip to the UI); steps by line, run to a line, step back
//! by line through the debugger's history; the source profile from the
//! performance recording. The Source tab browses the published
//! `SourceStatus` and the debugger snapshot (`zxdb`'s inspection is pure).

use std::sync::Arc;
use std::time::{Duration, Instant};

use zxc_debug::DebugInfo;
use zxdb::{Access, Engine, StepKind, Stop, Verdict};

use super::{Emu, Level};

#[derive(Clone, Debug, PartialEq)]
pub enum SourceCmd {
    /// A build's debug information (None: no build). Breakpoints are kept
    /// by file and line and resolved again.
    SetDebugInfo(Option<Arc<DebugInfo>>),
    /// The same build's image and tape boot code, for the crash watch
    /// (S8): its code map applies only while that build is in memory.
    SetBuild(Option<Arc<crate::crash::BuildFacts>>),
    /// A breakpoint on the line removed, or one added.
    Toggle {
        file: String,
        line: u32,
    },
    Add {
        file: String,
        line: u32,
        condition: Option<String>,
    },
    SetCondition {
        id: u32,
        condition: Option<String>,
    },
    Enable {
        id: u32,
        on: bool,
    },
    Remove(u32),
    /// A data breakpoint on a variable (resolved where the machine is stopped).
    Watch {
        expr: String,
        access: Access,
    },
    Step(StepKind),
    RunToLine {
        file: String,
        line: u32,
    },
    /// Back to the previous line (the history of the debugger).
    StepBack,
    /// Record the source profile (cleared when switched on).
    Profile(bool),
    ResetProfile,
    /// Write the profile so far for zxc's profile-guided optimisation
    /// (`[compile] profile`); the app fills in the project's file.
    SaveCompilerProfile(std::path::PathBuf),
}

/// What the Source tab shows.
#[derive(Clone, Debug, Default)]
pub struct SourceStatus {
    pub info: Option<Arc<DebugInfo>>,
    pub breakpoints: Vec<zxdb::Breakpoint>,
    pub data: Vec<zxdb::DataBreakpoint>,
    /// The last stop (cleared when the machine runs on).
    pub stop: Option<Stop>,
    pub stepping: bool,
    pub profiling: bool,
    pub profile: Option<Arc<zxdb::profile::Profile>>,
    /// The last command's error.
    pub error: Option<String>,
}

pub(super) struct SourceState {
    pub engine: Engine,
    pub stop: Option<Stop>,
    pub error: Option<String>,
    pub applied: Vec<(u16, Option<String>)>,
    profile: Option<Arc<zxdb::profile::Profile>>,
    profile_at: Instant,
}

impl SourceState {
    pub fn new() -> SourceState {
        SourceState {
            engine: Engine::new(),
            stop: None,
            error: None,
            applied: Vec::new(),
            profile: None,
            profile_at: Instant::now() - Duration::from_secs(10),
        }
    }
}

impl Emu {
    pub(super) fn source(&mut self, c: SourceCmd) {
        self.src.error = None;
        let r = match c {
            SourceCmd::SetDebugInfo(d) => {
                self.src.engine.set_debug_info(d);
                if self.perf.source.is_some() {
                    self.perf.source_entries = self.src.engine.entries();
                    self.apply_perf();
                }
                Ok(())
            }
            SourceCmd::SetBuild(b) => {
                self.crash.set_build(b);
                Ok(())
            }
            SourceCmd::Toggle { file, line } => self.src.engine.toggle(&file, line).map(|_| ()),
            SourceCmd::Add { file, line, condition } => {
                self.src.engine.add_breakpoint(&file, line, condition.as_deref()).map(|_| ())
            }
            SourceCmd::SetCondition { id, condition } => self.src.engine.set_condition(id, condition.as_deref()),
            SourceCmd::Enable { id, on } => {
                self.src.engine.set_enabled(id, on);
                Ok(())
            }
            SourceCmd::Remove(id) => {
                self.src.engine.remove(id);
                Ok(())
            }
            SourceCmd::Watch { expr, access } => {
                self.src.engine.add_data_breakpoint(&expr, access, &self.machine).map(|_| ())
            }
            SourceCmd::Step(kind) => {
                self.src.stop = None;
                let r = self.src.engine.begin_step(&mut self.machine, kind);
                if r.is_ok() {
                    self.debug_stopped = false;
                    self.paused = false;
                }
                r
            }
            SourceCmd::RunToLine { file, line } => {
                self.src.stop = None;
                let r = self.src.engine.run_to_line(&mut self.machine, &file, line).map(|_| ());
                if r.is_ok() {
                    self.debug_stopped = false;
                    self.paused = false;
                }
                r
            }
            SourceCmd::StepBack => self.step_back_line(),
            SourceCmd::Profile(on) => {
                self.perf.source = on.then(zxdb::profile::Profiler::new);
                self.perf.source_entries = self.src.engine.entries();
                self.src.profile = None;
                self.apply_perf();
                Ok(())
            }
            SourceCmd::ResetProfile => {
                if let Some(p) = self.perf.source.as_mut() {
                    p.clear();
                }
                self.src.profile = None;
                Ok(())
            }
            SourceCmd::SaveCompilerProfile(path) => match (self.perf.source.as_ref(), self.src.engine.debug_info()) {
                (Some(p), Some(d)) if p.frames() > 0 => match std::fs::write(&path, p.compiler_profile(d)) {
                    Ok(()) => {
                        self.msg(Level::Info, format!("Profile for the compiler saved to {}", path.display()));
                        Ok(())
                    }
                    Err(e) => Err(format!("{}: {e}", path.display())),
                },
                (None, _) | (Some(_), _) if self.src.engine.debug_info().is_some() => Err("Nothing profiled yet: tick Profile and play the game first".into()),
                _ => Err("No debug information: build the project first".into()),
            },
        };
        if let Err(e) = r {
            self.msg(Level::Warning, e.clone());
            self.src.error = Some(e);
        }
        self.sync_breakpoints();
        self.sync_watchpoints();
        self.publish_status(true);
    }

    /// The machine's watchpoints: the user's and the data breakpoints.
    pub(super) fn sync_watchpoints(&mut self) {
        let mut all = self.watchpoints.clone();
        all.extend(self.src.engine.machine_watchpoints());
        self.machine.set_watchpoints(&all);
    }

    /// `run_frame`, with the engine classifying early stops: a condition
    /// it tests that does not hold, or anything not a stop, runs on in the
    /// same frame.
    pub(super) fn run_frame_source(&mut self) -> zx::FrameStatus {
        loop {
            let st = self.machine.run_frame();
            if !st.breakpoint {
                return st;
            }
            match self.src.engine.on_stop(&mut self.machine) {
                Verdict::Resume => continue,
                Verdict::Stop(s) => {
                    self.src.stop = Some(s);
                    return st;
                }
            }
        }
    }

    /// Step back by line: the last statement start before now, found by
    /// replaying from the newest stored state that has one.
    fn step_back_line(&mut self) -> Result<(), String> {
        // Through the session history when it runs (docs/studio/S4.md).
        if let Some(r) = self.travel_step_back_line() {
            return r;
        }
        let cur = self.true_instructions();
        let pc = self.machine.cpu().pc;
        let from = self.src.engine.location(pc);
        let sp = self.machine.cpu().sp;
        let states: Vec<(u64, Vec<u8>)> =
            self.history.states.iter().rev().filter(|(n, _, _)| *n < cur).map(|(n, _, s)| (*n, s.clone())).collect();
        if states.is_empty() {
            return Err("No earlier state to step back to (history starts when the debugger opens)".into());
        }
        for (n, state) in states {
            let mut scratch = zx::Machine::new_boxed(self.machine.model());
            if scratch.load_state(&state).is_err() {
                continue;
            }
            // load_state keeps the scratch machine's own counter.
            let base = scratch.instruction_count();
            let until = base + (cur - n);
            if let Some(k) = self.src.engine.last_statement_before(&mut scratch, until, from.as_ref(), sp) {
                let target = n + (k - base);
                if self.go_to_instruction(target) {
                    self.debug_stopped = true;
                    self.src.stop = Some(Stop {
                        kind: zxdb::StopKind::Step,
                        pc: self.machine.cpu().pc,
                        at: self.src.engine.location(self.machine.cpu().pc),
                        mid_line: false,
                    });
                }
                return Ok(());
            }
        }
        Err("No earlier source line in the history (about 3 seconds)".into())
    }

    /// The Source tab's status (when it has something to show).
    pub(super) fn source_status(&mut self) -> Option<Arc<SourceStatus>> {
        let e = &self.src.engine;
        let profiling = self.perf.source.is_some();
        if e.debug_info().is_none() && !profiling && e.breakpoints().is_empty() {
            return None;
        }
        if let Some(p) = self.perf.source.as_ref()
            && self.src.profile_at.elapsed() >= Duration::from_millis(500)
        {
            self.src.profile_at = Instant::now();
            self.src.profile = Some(Arc::new(p.report(e.debug_info().map(|d| &**d))));
        }
        let running = !(self.debug_stopped || self.paused);
        Some(Arc::new(SourceStatus {
            info: e.debug_info().cloned(),
            breakpoints: e.breakpoints().to_vec(),
            data: e.data_breakpoints().to_vec(),
            stop: if running { None } else { self.src.stop.clone() },
            stepping: e.stepping(),
            profiling,
            profile: if profiling { self.src.profile.clone() } else { None },
            error: self.src.error.clone(),
        }))
    }
}

/// `--headless --test-ui` (visual tests, screenshots): the Source tab's
/// engine on the headless machine. `--open-window source-break=FILE:LINE`
/// (repeatable), `source-if=CONDITION` (for the last one),
/// `source-after=FRAMES` (arm them after that many frames),
/// `source-profile[=FRAMES]` (the heat map, from that frame on).
pub struct HeadlessSource {
    engine: Engine,
    breaks: Vec<(String, u32, Option<String>)>,
    after: u64,
    profile: Option<u64>,
    armed: bool,
    profiling: bool,
    stopped: bool,
    stop: Option<Stop>,
    error: Option<String>,
}

impl HeadlessSource {
    pub fn from_args(list: &[String]) -> Option<HeadlessSource> {
        let mut h = HeadlessSource {
            engine: Engine::new(),
            breaks: Vec::new(),
            after: 0,
            profile: None,
            armed: false,
            profiling: false,
            stopped: false,
            stop: None,
            error: None,
        };
        let mut any = false;
        for w in list {
            if let Some(b) = w.strip_prefix("source-break=") {
                let (f, l) = b.rsplit_once(':')?;
                h.breaks.push((f.to_string(), l.parse().ok()?, None));
            } else if let Some(c) = w.strip_prefix("source-if=") {
                h.breaks.last_mut()?.2 = Some(c.to_string());
            } else if let Some(n) = w.strip_prefix("source-after=") {
                h.after = n.parse().ok()?;
            } else if w == "source-profile" {
                h.profile = Some(0);
            } else if let Some(n) = w.strip_prefix("source-profile=") {
                h.profile = Some(n.parse().ok()?);
            } else {
                continue;
            }
            any = true;
        }
        any.then_some(h)
    }

    pub fn set_debug_info(&mut self, d: Option<Arc<DebugInfo>>) {
        self.engine.set_debug_info(d);
    }

    /// At frame `i`: the breakpoints go in once `source-after` is reached.
    /// Returns the profiler when it starts (with the build's functions).
    pub fn arm(&mut self, i: u64, m: &mut zx::Machine) -> Option<(zxdb::profile::Profiler, Vec<u16>)> {
        if !self.armed && i >= self.after {
            self.armed = true;
            for (f, l, c) in self.breaks.clone() {
                if let Err(e) = self.engine.add_breakpoint(&f, l, c.as_deref()) {
                    log::error!("source-break={f}:{l}: {e}");
                    self.error = Some(e);
                }
            }
            self.engine.install(m);
        }
        if self.profiling || self.profile.is_none_or(|p| i < p) {
            return None;
        }
        self.profiling = true;
        Some((zxdb::profile::Profiler::new(), self.engine.entries()))
    }

    /// One frame, unless stopped on a breakpoint (the machine then stays).
    pub fn run_frame(&mut self, m: &mut zx::Machine) -> zx::FrameStatus {
        if self.stopped {
            return zx::FrameStatus::default();
        }
        loop {
            let st = m.run_frame();
            if !st.breakpoint {
                return st;
            }
            match self.engine.on_stop(m) {
                Verdict::Resume => continue,
                Verdict::Stop(s) => {
                    self.stopped = true;
                    self.stop = Some(s);
                    return st;
                }
            }
        }
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }

    pub fn status(&self, profile: Option<Arc<zxdb::profile::Profile>>) -> Arc<SourceStatus> {
        Arc::new(SourceStatus {
            info: self.engine.debug_info().cloned(),
            breakpoints: self.engine.breakpoints().to_vec(),
            data: self.engine.data_breakpoints().to_vec(),
            stop: self.stop.clone(),
            stepping: false,
            profiling: profile.is_some(),
            profile,
            error: self.error.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    //! Source-level debugging through the emulation thread's commands, as
    //! the Source tab drives it: a C program loaded into the running
    //! machine, a conditional breakpoint by line, steps by line (over,
    //! into, out, back), a data breakpoint on a global, run to a line and
    //! the source profile against the machine's T-states.

    use super::*;
    use crate::config::{Config, Speed};
    use crate::emu::tests::{spawn, wait_for};
    use crate::emu::{Command, DebugCmd, DebugSnapshot, DebugView, EmuHandle, Event};
    use std::time::Duration;

    pub(crate) const GAME_C: &str = "\
struct pt { int x; int y; };
struct pt pts[4];
int total;

int add(int a, int b)
{
    int s = a + b;
    return s;
}

void move(struct pt *p, int dx)
{
    p->x = p->x + dx;
    p->y = add(p->y, 1);
}

int main(void)
{
    int i;
    for (i = 0; i < 4; i++) {
        pts[i].x = i * 10;
        pts[i].y = i;
    }
    for (;;) {
        for (i = 0; i < 40; i++) {
            move(&pts[i & 3], i);
            total = total + pts[i & 3].x;
        }
        __builtin_halt();
    }
    return total;
}
";

    fn stop(h: &EmuHandle) -> Option<zx::StopReason> {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            for e in h.take_events() {
                if let Event::DebugStop(r) = e {
                    return r;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no stop");
    }

    /// The published state once the stop is in it.
    fn stopped(h: &EmuHandle) -> (Arc<SourceStatus>, DebugSnapshot) {
        let st = wait_for(h, "the source stop", 5.0, |s| {
            s.debug_stopped && s.source.as_ref().is_some_and(|x| x.stop.is_some()) && s.debug.is_some()
        });
        (st.source.clone().unwrap(), st.debug.clone().unwrap())
    }

    fn line(s: &SourceStatus) -> (String, u32) {
        let at = s.stop.as_ref().and_then(|x| x.at.clone()).expect("a source line");
        (at.function.unwrap_or_default(), at.line)
    }

    fn value(e: &Engine, d: &DebugSnapshot, name: &str, frame: usize) -> String {
        let c = &d.cpu;
        let r = zxc_debug::Regs { af: c.af, bc: c.bc, de: c.de, hl: c.hl, ix: c.ix, iy: c.iy, sp: c.sp, pc: c.pc };
        let mem = |a: u16| d.mem[a as usize];
        e.evaluate(name, &r, &mem, frame).value.unwrap_or_else(|x| format!("<{x}>"))
    }

    #[test]
    fn debug_test_restores_banked_setup_and_stops_before_the_first_instruction() {
        use zx_unit::{DirProject, Options, run_project};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("tests")).unwrap();
        std::fs::write(root.join("ferrite-game.toml"), "name=\"banks\"\nsource=\"main.asm\"\nentry=\"start\"\n").unwrap();
        std::fs::write(root.join("main.asm"), " org $8000\nstart: jr start\nsetup: ld bc,$7ffd\n ld a,$13\n out (c),a\n ret\ncheck: ld a,($c017)\n add a,b\n ret\n").unwrap();
        std::fs::write(root.join("tests/bank.toml"), "model='128k'\n[setup]\ncall='setup'\n[[test]]\nname='bank three'\nroutine='check'\nregisters={B=7}\nsp=0xb000\nmemory=[{address=0xc017,value=9}]\nexpect={A=99}\n").unwrap();
        let report = run_project(&DirProject::new(root), &Options { debug_fixtures: true, ..Default::default() });
        assert!(report.build_error.is_none(), "{}", report.text(1));
        let test = &report.results[0];
        assert!(!test.passed);
        let mut m = zx::Machine::new_boxed(zx::Model::Spectrum48k);
        test.fixture.as_ref().expect("test reached the routine").restore(&mut m).unwrap();
        assert_eq!(m.mapped_ram_bank(0xc017), Some(3));
        let h = spawn(&Config::default());
        h.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        h.send(Command::DebugTest { name: test.name.clone(), state: Arc::new(m.save_state()), info: report.debug_info });
        let (status, entry) = stopped(&h);
        assert_eq!(status.stop.as_ref().unwrap().at.as_ref().unwrap().file, "main.asm");
        assert_eq!(entry.cpu.pc, test.address.unwrap());
        assert_eq!(entry.cpu.sp, 0xaffe);
        assert_eq!(entry.mem[0xc017], 9);
        assert_eq!(entry.model, zx::Model::Spectrum128k);
        h.send(Command::Debug(DebugCmd::StepOut));
        let final_state = wait_for(&h, "test returned", 10.0, |s| s.debug_stopped && s.debug.as_ref().is_some_and(|d| d.cpu.sp == 0xb000));
        let snapshot = final_state.debug.as_ref().unwrap();
        assert_eq!(snapshot.cpu.af >> 8, 16);
        assert_eq!(u64::from(snapshot.tstate - entry.tstate), test.tstates.unwrap());
    }

    #[test]
    fn source_debugging_on_the_emulation_thread() {
        let b = zxc::build_c(
            &[zxc::SourceFile::new("game.c", GAME_C)],
            &[],
            &|_, _| None,
            &zxc::Options { profile: zxc::Profile::Debug, ..Default::default() },
        )
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let info = Arc::new(b.debug.clone());
        // The Source tab's own engine (inspection of the snapshots).
        let mut ui_engine = Engine::new();
        ui_engine.set_debug_info(Some(info.clone()));

        let h = spawn(&Config::default());
        h.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        h.send(Command::SetSpeed(Speed::Unlimited));
        wait_for(&h, "boot", 30.0, |s| s.frame >= 150);
        h.send(Command::SetPaused(true));
        wait_for(&h, "pause", 5.0, |s| s.paused);
        h.send(Command::Source(SourceCmd::SetDebugInfo(Some(info.clone()))));
        h.send(Command::Debug(DebugCmd::Write(b.image())));
        h.send(Command::Debug(DebugCmd::Call(b.entry)));

        // A C condition, tested by the machine: one stop, the first time it holds.
        h.send(Command::Source(SourceCmd::Add {
            file: "game.c".into(),
            line: 13,
            condition: Some("dx == 5 && p->x > 10".into()),
        }));
        let s = wait_for(&h, "the breakpoint", 5.0, |s| s.source.as_ref().is_some_and(|x| !x.breakpoints.is_empty()));
        let bp = &s.source.as_ref().unwrap().breakpoints[0];
        assert!(matches!(bp.sites[0].test, zxdb::Test::Machine(_)), "lowered to the emulator: {bp:?}");
        h.send(Command::Debug(DebugCmd::Run));
        assert!(matches!(stop(&h), Some(zx::StopReason::Breakpoint { .. })));
        let (s, d) = stopped(&h);
        assert!(matches!(s.stop.as_ref().unwrap().kind, zxdb::StopKind::Breakpoint { .. }));
        assert_eq!(line(&s), ("move".into(), 13));
        assert_eq!(s.breakpoints[0].hits, 1, "stopped by the machine's condition once");
        assert_eq!(value(&ui_engine, &d, "dx", 0), "5");
        assert_eq!(value(&ui_engine, &d, "p->x", 0), "11");
        assert_eq!(value(&ui_engine, &d, "i", 1), "5", "main's i in the caller's frame");
        let at_bp = d.instructions;

        // Step over: the next line; step back: the breakpoint's line again,
        // at exactly the same instruction.
        h.send(Command::Source(SourceCmd::Step(StepKind::Over)));
        stop(&h);
        let (s, d) = stopped(&h);
        assert_eq!(line(&s), ("move".into(), 14));
        assert!(d.instructions > at_bp);
        h.send(Command::Source(SourceCmd::StepBack));
        let st = wait_for(&h, "step back", 5.0, |s| s.debug.as_ref().is_some_and(|d| d.instructions == at_bp));
        assert_eq!(line(st.source.as_ref().unwrap()), ("move".into(), 13));
        // Into add (two lines on), then out to the middle of line 14.
        h.send(Command::Source(SourceCmd::Step(StepKind::Into)));
        stop(&h);
        h.send(Command::Source(SourceCmd::Step(StepKind::Into)));
        stop(&h);
        let (s, d) = stopped(&h);
        assert_eq!(line(&s), ("add".into(), 7));
        assert_eq!(value(&ui_engine, &d, "a", 0), "2");
        h.send(Command::Source(SourceCmd::Step(StepKind::Out)));
        stop(&h);
        let (s, _) = stopped(&h);
        assert_eq!(line(&s), ("move".into(), 14));
        assert!(s.stop.as_ref().unwrap().mid_line);

        // A data breakpoint on a global: the line that writes it.
        let id = s.breakpoints[0].id;
        h.send(Command::Source(SourceCmd::Remove(id)));
        h.send(Command::Source(SourceCmd::Watch { expr: "total".into(), access: zxdb::Access::Write }));
        h.send(Command::Debug(DebugCmd::Run));
        assert!(matches!(stop(&h), Some(zx::StopReason::Watch { .. })));
        let (s, _) = stopped(&h);
        assert!(matches!(s.stop.as_ref().unwrap().kind, zxdb::StopKind::Data { .. }), "{:?}", s.stop);
        assert_eq!(line(&s).1, 27);
        let id = s.data[0].id;
        h.send(Command::Source(SourceCmd::Remove(id)));

        // Run to a line.
        h.send(Command::Source(SourceCmd::RunToLine { file: "game.c".into(), line: 7 }));
        stop(&h);
        let (s, _) = stopped(&h);
        assert_eq!(line(&s), ("add".into(), 7));
        assert!(s.breakpoints.is_empty() && s.data.is_empty());

        // The source profile: every T-state of the recorded frames.
        h.send(Command::Source(SourceCmd::Profile(true)));
        h.send(Command::Debug(DebugCmd::Run));
        let st = wait_for(&h, "a profile", 20.0, |s| {
            s.source.as_ref().and_then(|x| x.profile.as_ref()).is_some_and(|p| p.frames >= 20)
        });
        let p = st.source.as_ref().unwrap().profile.clone().unwrap();
        // Each whole frame (the first started at the stop) is the machine's
        // frame, give or take the last instruction's overrun.
        let frame_t = zx::Model::Spectrum48k.frame_tstates();
        let whole: Vec<u32> = p.per_frame.iter().skip(1).map(|f| f.total).collect();
        assert!(whole.len() >= 10 && whole.iter().all(|&t| t.abs_diff(frame_t) < 30), "{whole:?}");
        assert_eq!(p.total_t, p.functions.iter().map(|f| f.self_t).sum::<u64>());
        let mv = p.functions.iter().find(|f| f.name == "move").expect("move profiled");
        assert!(mv.entered && mv.total_t > mv.self_t);
        assert!(p.heat("game.c", 13).is_some_and(|h| h > 0.0));
        h.send(Command::Source(SourceCmd::Profile(false)));
    }
}
