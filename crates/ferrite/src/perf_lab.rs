//! The performance view's lab (docs/studio/PERF.md §5-§6, S1 phases 2-3):
//! a recorded session profiled deterministically, a slow update replayed
//! at full detail from the session history, A/B compare of two runs of
//! the same recording, the model matrix and headroom.
//!
//! Everything here runs a machine frame by frame with the performance
//! recording on. The numbers are emulated T-states, never host time, so
//! the same recording gives the same numbers on every run; recording only
//! observes (PERF.md §9), so a replay plays as it does without it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zx_history::{History, Media, Mode, Pos, Replay};

use crate::perf::{CycleKind, PerfStatus, PerfTracker, SlowCycle, Telemetry, thousands};
use crate::perf_loop::LoopGuess;
use crate::symbols::Symbols;

/// The routine an address is in, for grouping: the nearest symbol at or
/// before it (local labels fold into their routine), else `ROM` or the
/// address's 256-byte page.
pub fn routine_of(symbols: &Symbols, pc: u16) -> String {
    match symbols.nearest(pc) {
        Some((n, a)) if pc - a < 0x1000 && (a >= 0x4000) == (pc >= 0x4000) => {
            let base = n.split('.').next().filter(|b| !b.is_empty()).unwrap_or(n);
            base.to_string()
        }
        _ if pc < 0x4000 => "ROM".into(),
        _ => format!("${:04X}", pc & 0xFF00),
    }
}

/// A routine's cost over a run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoutineCost {
    pub name: String,
    /// T-states in its own instructions (a HALT's halted time included).
    pub t: u64,
    /// Calls into it (CALL, RST, configured entries).
    pub calls: u64,
    /// Wait states of contention in its instructions.
    pub contention: u64,
    /// Its instruction that took the most T-states (where to open it).
    pub hot: u16,
}

/// Sums recorded frames' per-address profiles (`PerfConfig::profile`).
#[derive(Default, Clone)]
pub struct RoutineAcc {
    t: HashMap<u16, u64>,
    calls: HashMap<u16, u64>,
    cont: HashMap<u16, u64>,
    mem: HashMap<(zx::AccessKind, u8, u16), u64>,
    pub frames: u64,
    /// Halted T-states (a HALT's own 4 T an execution stay its own).
    pub halted: u64,
}

impl RoutineAcc {
    /// Add a frame (`m`: the machine that ran it, for telling HALTs).
    pub fn add(&mut self, f: &zx::PerfFrame, m: &zx::Machine) {
        self.frames += 1;
        for c in &f.profile {
            let mut t = c.t as u64;
            if m.peek(c.pc) == 0x76 {
                let own = (4 * c.count as u64).min(t);
                self.halted += t - own;
                t = own;
            }
            *self.t.entry(c.pc).or_default() += t;
        }
        for n in &f.calls {
            if n.kind == zx::CallKind::Call && n.calls > 0 {
                *self.calls.entry(n.entry).or_default() += n.calls as u64;
            }
        }
        for &(pc, t) in &f.contention_code {
            *self.cont.entry(pc).or_default() += t as u64;
        }
        for c in &f.contention_mem {
            *self.mem.entry((c.kind, c.bank, c.addr)).or_default() += c.t as u64;
        }
    }

    /// By routine, the most time first.
    pub fn rows(&self, symbols: &Symbols) -> Vec<RoutineCost> {
        let mut by: HashMap<String, RoutineCost> = HashMap::new();
        fn row<'a>(by: &'a mut HashMap<String, RoutineCost>, name: String) -> &'a mut RoutineCost {
            by.entry(name).or_insert_with_key(|k| RoutineCost { name: k.clone(), ..Default::default() })
        }
        let mut hot: HashMap<String, (u64, u16)> = HashMap::new();
        for (&pc, &t) in &self.t {
            let name = routine_of(symbols, pc);
            let h = hot.entry(name.clone()).or_insert((0, pc));
            if (t, u16::MAX - pc) > (h.0, u16::MAX - h.1) {
                *h = (t, pc);
            }
            row(&mut by, name).t += t;
        }
        for (&pc, &n) in &self.calls {
            row(&mut by, routine_of(symbols, pc)).calls += n;
        }
        for (&pc, &t) in &self.cont {
            row(&mut by, routine_of(symbols, pc)).contention += t;
        }
        for (name, (_, pc)) in hot {
            row(&mut by, name).hot = pc;
        }
        let mut v: Vec<RoutineCost> = by.into_values().filter(|r| r.t > 0 || r.calls > 0).collect();
        v.sort_by(|a, b| b.t.cmp(&a.t).then(a.name.cmp(&b.name)));
        v
    }

    /// Contention by the memory accessed, the most first.
    pub fn memory(&self) -> Vec<(zx::AccessKind, u8, u16, u64)> {
        let mut v: Vec<_> = self.mem.iter().map(|(&(k, b, a), &t)| (k, b, a, t)).collect();
        v.sort_by(|a, b| b.3.cmp(&a.3).then((a.0, a.1, a.2).cmp(&(b.0, b.1, b.2))));
        v
    }
}

/// One run of a recording, profiled.
#[derive(Clone, Debug, Default)]
pub struct Run {
    pub label: String,
    pub model: zx::Model,
    pub frames: u64,
    /// The statistics over the whole run (no timeline frames).
    pub status: PerfStatus,
    /// Every cycle (update, picture or frame) of the run, in order.
    pub cycles: Vec<SlowCycle>,
    pub routines: Vec<RoutineCost>,
    /// The replay's state differed from the recording's from this frame
    /// (expected for a changed program, the B of an A/B).
    pub diverged: Option<u64>,
    /// Host time it took (not part of the numbers).
    pub elapsed: Duration,
    /// The input registers by frame (changes only), for other models.
    pub inputs: Vec<(u64, zx::InputRegs)>,
    /// The frame after which the tape no longer loaded (inputs before it
    /// are the loader's).
    pub load_end: u64,
    /// The routine the game waits in (its time falls as work grows).
    pub wait_routine: Option<String>,
}

impl Run {
    /// Cycles a second.
    /// Updates a second once the program runs: from the first update's
    /// start to the last one's end (loading is left out; pauses are in).
    pub fn per_s(&self) -> f32 {
        let frames: u64 = self.cycles.iter().map(|c| c.frames as u64).sum();
        let secs = if frames > 0 { frames as f64 } else { self.frames as f64 } / self.model.frame_hz();
        (self.cycles.len() as f64 / secs.max(1e-6)) as f32
    }

    /// Every number of the run, as text: two runs of the same recording
    /// give the same text (replay determinism).
    #[cfg(test)]
    pub fn numbers(&self) -> String {
        let s = &self.status;
        let mut out = format!(
            "frames {} model {:?} diverged {:?}\ncadence {:?}\nbudget {:?}\nisr {:?}\nstack {:?}\n",
            self.frames, self.model, self.diverged, s.cadence, s.budget, s.isr, s.stack
        );
        if let Some(c) = &s.contention {
            out += &format!("contention {} {} {} {} {:?}\n", c.frames, c.total, c.wait, c.other, &c.code[..c.code.len().min(16)]);
        }
        out += &format!(
            "races {} {} {}\ntimed {:?}\ncycles {:?}\nroutines {:?}\n",
            s.races.total, s.races.frames_with, s.races.worst, s.routines, self.cycles, self.routines
        );
        out
    }

    /// Average work a cycle (T).
    pub fn avg_work(&self) -> f64 {
        self.cycles.iter().map(|c| c.work as f64).sum::<f64>() / self.cycles.len().max(1) as f64
    }
}

/// How to run a recording.
#[derive(Clone, Debug, Default)]
pub struct RunOpts {
    pub label: String,
    /// The Kit's telemetry, or a detected loop.
    pub tel: Option<Telemetry>,
    /// Replace the recording's tape (the current build: the B of an A/B).
    pub media: Option<Media>,
    pub max_frames: Option<u64>,
    /// Frames per cycle to meet (None: the frame module's rate, else the
    /// usual cadence).
    pub target: Option<u32>,
}

/// Frames of statistics a whole-run tracker keeps (an hour).
const RUN_WINDOW: usize = 180_000;

/// Tracks a run: the tracker, the routines, the inputs and the load.
struct Runner {
    t: PerfTracker,
    acc: RoutineAcc,
    inputs: Vec<(u64, zx::InputRegs)>,
    audio: Vec<f32>,
    loading: Option<u64>,
    n: u64,
}

impl Runner {
    fn new(o: &RunOpts, frames: u64, m: &mut zx::Machine) -> Runner {
        let mut t = PerfTracker::with_window((frames as usize + 2).min(RUN_WINDOW));
        t.target = o.target;
        t.set_telemetry(o.tel.clone());
        let mut cfg = t.config();
        cfg.profile = true;
        m.set_perf(Some(cfg));
        m.set_frame_skip(true);
        Runner { t, acc: RoutineAcc::default(), inputs: Vec::new(), audio: Vec::new(), loading: None, n: 0 }
    }

    /// Before a frame (the inputs are in place).
    fn before(&mut self, m: &zx::Machine) {
        let regs = m.input_regs();
        if self.inputs.last().is_none_or(|(_, r)| *r != regs) {
            self.inputs.push((self.n, regs));
        }
    }

    fn after(&mut self, m: &mut zx::Machine, st: zx::FrameStatus) {
        if st.tape_loading {
            self.loading = Some(self.n);
        }
        let frames = m.take_perf_frames();
        for f in &frames {
            self.acc.add(f, m);
        }
        self.t.after_frames(m, frames);
        self.audio.clear();
        m.take_audio(&mut self.audio);
        self.n += 1;
    }

    fn finish(self, m: &mut zx::Machine, label: &str, symbols: &Symbols, diverged: Option<u64>, t0: Instant) -> Run {
        let wait_routine = self.t.wait_at().map(|a| routine_of(symbols, a));
        m.set_perf(None);
        m.set_frame_skip(false);
        let mut status = self.t.status();
        status.frames.clear();
        Run {
            label: label.to_string(),
            model: m.model(),
            frames: self.n,
            cycles: self.t.cycle_list(),
            status,
            routines: self.acc.rows(symbols),
            diverged,
            elapsed: t0.elapsed(),
            inputs: self.inputs,
            load_end: self.loading.map_or(0, |f| f + 1),
            wait_routine,
        }
    }
}

/// Profile a recording (`.fzr`) from its start to its end, on a machine
/// of its own: the same recording gives the same numbers every time.
pub fn profile_replay(r: &Replay, o: &RunOpts, symbols: &Symbols) -> Result<Run, String> {
    let t0 = Instant::now();
    let mut r = r.clone();
    if let Some(media) = &o.media {
        r.media = Some(media.clone());
    }
    let mut m = zx::Machine::new(r.model);
    let mut h = History::new(zx_history::Settings::default());
    h.play_replay(&mut m, &r)?;
    let end = o.max_frames.unwrap_or(u64::MAX).min(r.end.frame);
    let mut run = Runner::new(o, end, &mut m);
    while h.mode() == Mode::Replay && run.n < end {
        h.before_frame(&mut m);
        run.before(&m);
        let st = m.run_frame();
        if st.breakpoint {
            continue;
        }
        h.after_run(&m);
        run.after(&mut m, st);
    }
    Ok(run.finish(&mut m, &o.label, symbols, h.diverged(), t0))
}

/// Profile a saved recording headless: an `.fzr` (the session format,
/// S4) or an `.rzx` (its snapshot loaded and its inputs played: the run
/// ends with them). The same file gives the same numbers every time.
pub fn profile_recording(name: &str, data: &[u8], o: &RunOpts, symbols: &Symbols) -> Result<Run, String> {
    if !name.to_ascii_lowercase().ends_with(".rzx") {
        let r = zx_history::file::parse(data)?;
        return profile_replay(&r, o, symbols);
    }
    let t0 = Instant::now();
    let mut m = zx::Machine::new(zx::Model::Spectrum48k);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file(name, data)?;
    let total = m.rzx_status().map_or(0, |s| s.frames as u64);
    let end = o.max_frames.unwrap_or(u64::MAX).min(total);
    let mut run = Runner::new(o, end, &mut m);
    while run.n < end && m.rzx_status().is_some_and(|s| s.playing) {
        run.before(&m);
        let st = m.run_frame();
        if st.breakpoint {
            continue;
        }
        run.after(&mut m, st);
    }
    let desyncs = m.rzx_status().map_or(0, |s| s.desyncs as u64);
    let mut out = run.finish(&mut m, &o.label, symbols, None, t0);
    // (An RZX that loses sync is reported as a run that went its own way.)
    if desyncs > 0 {
        out.diverged = Some(out.frames);
    }
    Ok(out)
}

/// A machine `frames` frames into a recording (`.fzr` or `.rzx`).
fn machine_at(name: &str, data: &[u8], frames: u64) -> Result<zx::Machine, String> {
    if name.to_ascii_lowercase().ends_with(".rzx") {
        let mut m = zx::Machine::new(zx::Model::Spectrum48k);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file(name, data)?;
        for _ in 0..frames {
            while m.run_frame().breakpoint {}
        }
        return Ok(m);
    }
    let r = zx_history::file::parse(data)?;
    let mut m = zx::Machine::new(r.model);
    let mut h = History::new(zx_history::Settings::default());
    h.play_replay(&mut m, &r)?;
    let end = m.frame_count() + frames;
    while h.mode() == Mode::Replay && m.frame_count() < end {
        h.before_frame(&mut m);
        if m.run_frame().breakpoint {
            continue;
        }
        h.after_run(&m);
    }
    Ok(m)
}

/// `ferrite --perf-replay FILE [--perf-report DIR]`: profile a recording
/// headless, print what the performance view would show, and with a
/// folder write the report there (a local file).
pub fn run_cli(path: &Path, report: Option<&Path>) -> std::process::ExitCode {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return std::process::ExitCode::from(2);
        }
    };
    let name = path.file_name().map_or("recording".into(), |n| n.to_string_lossy().to_string());
    let symbols = Symbols::default();
    let o = RunOpts { label: name.clone(), ..Default::default() };
    // A recording has no telemetry: the game loop is looked for halfway
    // through it, then the recording is profiled with the updates timed
    // there.
    let run = profile_recording(&name, &data, &o, &symbols).and_then(|first| {
        let guess = machine_at(&name, &data, first.frames / 2).and_then(|mut m| crate::perf_loop::find_loop(&mut m, 150));
        match guess {
            Ok(g) => {
                println!("game loop {}", g.text(|a| format!("${a:04X}")));
                profile_recording(&name, &data, &RunOpts { tel: Some(g.telemetry()), ..o.clone() }, &symbols)
            }
            Err(e) => {
                println!("no game loop found ({e}): per frame");
                Ok(first)
            }
        }
    });
    let run = match run {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{name}: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    let secs = run.elapsed.as_secs_f64();
    println!("{name}: {} frames on the {} replayed in {secs:.2} s ({:.0} frames/s)", run.frames, run.model.name(), run.frames as f64 / secs.max(1e-6));
    if let Some(f) = run.diverged {
        println!("warning: the recording did not replay exactly (from frame {f})");
    }
    for l in crate::perf::summary(&run.status, 100.0, false) {
        println!("{l}");
    }
    if let Some(b) = &run.status.budget {
        println!(
            "work per {}: {} T average, {} T worst 1 %, {} T worst, of {} T",
            b.kind.noun(),
            crate::perf::thousands(b.avg as u64),
            crate::perf::thousands(b.worst1 as u64),
            crate::perf::thousands(b.worst as u64),
            crate::perf::thousands(b.available as u64)
        );
    }
    for w in &run.status.worst {
        println!("worst: frame {} T {}: {} frames, work {} T", w.start, w.start_t, w.frames, crate::perf::thousands(w.work as u64));
    }
    let f = run.frames.max(1) as f64;
    for r in run.routines.iter().take(12) {
        println!("  {}: {:.0} T a frame, {:.1} calls a frame, {:.0} contention", r.name, r.t as f64 / f, r.calls as f64 / f, r.contention as f64 / f);
    }
    if let Some(dir) = report {
        let lab = Lab { run: Some(Arc::new(run.clone())), ..Default::default() };
        match crate::perf_report::export(dir, &name, &run.status, &lab, &|a| format!("${a:04X}")) {
            Ok(p) => println!("report: {}", p.display()),
            Err(e) => {
                eprintln!("{e}");
                return std::process::ExitCode::from(2);
            }
        }
    }
    std::process::ExitCode::SUCCESS
}

/// Run a recording's inputs on `model` (the model matrix): its tape loaded
/// on a new machine of that model, then the inputs the recording gave
/// after its tape loaded, at the same distance from the end of this
/// machine's load.
pub fn run_inputs(model: zx::Model, r: &Replay, rec: &Run, o: &RunOpts, symbols: &Symbols) -> Result<Run, String> {
    let t0 = Instant::now();
    let media = o.media.as_ref().or(r.media.as_ref()).ok_or("The recording has no tape to load on other machines")?;
    let mut m = zx::Machine::new(model);
    m.set_options(r.config.options.clone());
    m.load_file(&media.name, &media.data)?;
    let frames = o.max_frames.unwrap_or(rec.frames);
    let mut run = Runner::new(o, frames, &mut m);
    // The recording's inputs after its load, relative to the load's end.
    let changes: Vec<(u64, zx::InputRegs)> =
        rec.inputs.iter().filter(|(f, _)| *f >= rec.load_end).map(|(f, r)| (f - rec.load_end, *r)).collect();
    let mut loaded_at = None;
    let mut quiet = 0;
    let mut next = 0;
    while run.n < frames {
        if loaded_at.is_none() && quiet >= 50 {
            loaded_at = Some(run.n);
        }
        if let Some(at) = loaded_at {
            while next < changes.len() && at + changes[next].0 <= run.n {
                m.set_input_regs(&changes[next].1);
                next += 1;
            }
        }
        run.before(&m);
        let st = m.run_frame();
        quiet = if st.tape_loading { 0 } else { quiet + 1 };
        run.after(&mut m, st);
    }
    Ok(run.finish(&mut m, &o.label, symbols, None, t0))
}

/// The model matrix's machines.
pub const MATRIX_MODELS: [zx::Model; 4] =
    [zx::Model::Spectrum48k, zx::Model::Spectrum128k, zx::Model::SpectrumPlus2A, zx::Model::Pentagon128];

/// One machine of the model matrix.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatrixRow {
    pub model: zx::Model,
    pub kind: CycleKind,
    /// Cycles a second, the usual cadence (frames), the share late.
    pub per_s: f32,
    pub typical: u32,
    pub target: u32,
    pub late: f32,
    /// Cycles slower than the target.
    pub overruns: u32,
    /// The worst 1 % of cycles' work (T) and its share of the T-states
    /// the target gives; the worst cycle's (a pause, a level change).
    pub worst1: u32,
    pub worst1_share: f32,
    pub worst: u32,
    /// The main program's lowest SP, and the deepest interrupt (bytes).
    pub lowest_sp: Option<u16>,
    pub stack_used: Option<u16>,
    pub isr_depth: u16,
    pub frames: u64,
    pub error: Option<String>,
}

impl MatrixRow {
    fn of(model: zx::Model, run: &Run, target: u32) -> MatrixRow {
        let s = &run.status;
        let c = s.cadence.clone().unwrap_or_default();
        let b = s.budget.clone().unwrap_or_default();
        MatrixRow {
            model,
            kind: c.kind,
            per_s: run.per_s(),
            typical: c.typical,
            target,
            late: c.slipped,
            overruns: run.cycles.iter().filter(|x| x.frames > target).count() as u32,
            worst1: b.worst1,
            worst1_share: b.worst1 as f32 / (target.max(1) * model.frame_tstates()) as f32,
            worst: b.worst,
            lowest_sp: s.stack.main_min_ever,
            stack_used: s.stack.stack.zip(s.stack.main_min_ever).map(|((_, hi), sp)| hi.saturating_sub(sp)),
            isr_depth: s.stack.isr_depth_ever,
            frames: run.frames,
            error: None,
        }
    }
}

/// Replay one recording on every model (`models`): the recording's own
/// run first sets the target (its usual cadence, or `o.target`), which
/// every machine is then judged against.
pub fn model_matrix(r: &Replay, models: &[zx::Model], o: &RunOpts, symbols: &Symbols) -> Result<Vec<MatrixRow>, String> {
    let rec = profile_replay(r, o, symbols)?;
    let target = rec.status.cadence.as_ref().map_or(1, |c| c.target);
    let o = RunOpts { target: Some(target), ..o.clone() };
    Ok(models
        .iter()
        .map(|&model| match run_inputs(model, r, &rec, &o, symbols) {
            Ok(run) => MatrixRow::of(model, &run, target),
            Err(e) => MatrixRow { model, error: Some(e), ..Default::default() },
        })
        .collect())
}

/// The model matrix as a Markdown table.
pub fn matrix_table(rows: &[MatrixRow]) -> String {
    let mut s = String::from(
        "| Model | Rate | Cadence | Late | Overruns | Worst 1 % | Worst | Lowest SP | Interrupt stack |\n|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in rows {
        if let Some(e) = &r.error {
            s += &format!("| {} | {e} | | | | | | | |\n", r.model.name());
            continue;
        }
        s += &format!(
            "| {} | {:.1} {}s/s | every {} frame{} | {:.1} % | {} | {} T ({:.0} %) | {} T | {} | {} bytes |\n",
            r.model.name(),
            r.per_s,
            r.kind.noun(),
            r.typical,
            if r.typical == 1 { "" } else { "s" },
            r.late * 100.0,
            r.overruns,
            thousands(r.worst1 as u64),
            r.worst1_share * 100.0,
            thousands(r.worst as u64),
            match (r.lowest_sp, r.stack_used) {
                (Some(sp), Some(u)) => format!("${sp:04X} ({u} bytes used)"),
                (Some(sp), None) => format!("${sp:04X}"),
                _ => "–".into(),
            },
            r.isr_depth
        );
    }
    s
}

// ------------------------------------------------------------ slow updates

/// A slow update replayed from the session history with the profiler at
/// full detail.
#[derive(Clone, Debug, Default)]
pub struct SlowDetail {
    /// As the live view measured it.
    pub cycle: SlowCycle,
    /// As the replay measured it (the same, when the history is exact).
    pub replayed: Option<SlowCycle>,
    /// The update's frames: by routine (own T, calls, contention).
    pub routines: Vec<RoutineCost>,
    /// Contention by the memory accessed.
    pub memory: Vec<(zx::AccessKind, u8, u16, u64)>,
    /// T-states of the update's frames.
    pub frames_t: u64,
}

impl SlowDetail {
    pub fn same(&self) -> bool {
        self.replayed.is_some_and(|r| r.work == self.cycle.work && r.period == self.cycle.period)
    }
}

/// The history position of machine frame `frame`, from the history's
/// position now and the machine's frame counter now (they advance
/// together while the history records).
pub fn history_frame(h: &History, m: &zx::Machine, frame: u64) -> Option<u64> {
    let now = h.position().frame as i64 - m.frame_count() as i64;
    u64::try_from(frame as i64 + now).ok().filter(|f| *f >= h.start().frame && *f <= h.end().frame)
}

/// Replay a slow update from the history (the machine `m` is the one the
/// history follows): back to the start of the frame it began in, the
/// update's frames run with the recorded inputs and the profiler at full
/// detail, then the machine is put back where it was.
pub fn replay_slow(
    h: &mut History,
    m: &mut zx::Machine,
    slow: &SlowCycle,
    tel: Option<Telemetry>,
    symbols: &Symbols,
) -> Result<SlowDetail, String> {
    let at = history_frame(h, m, slow.start).ok_or("That update is no longer in the history")?;
    let back = h.position();
    h.seek(m, Pos::frame(at))?;
    let mut t = PerfTracker::with_window(64);
    t.target = Some(slow.target);
    t.set_telemetry(tel);
    let mut cfg = t.config();
    cfg.profile = true;
    m.set_perf(Some(cfg));
    m.set_frame_skip(true);
    let mut acc = RoutineAcc::default();
    let mut audio = Vec::new();
    let mut frames_t = 0u64;
    // (To the next update's start, inside the recording.)
    let n = (slow.frames as u64 + 2).min(h.end().frame.saturating_sub(at));
    for _ in 0..n {
        h.before_frame(m);
        let st = m.run_frame();
        if st.breakpoint {
            break;
        }
        h.after_run(m);
        let frames = m.take_perf_frames();
        for f in &frames {
            if f.frame >= slow.start && f.frame < slow.start + slow.frames as u64 {
                acc.add(f, m);
                frames_t += f.total as u64;
            }
        }
        t.after_frames(m, frames);
        audio.clear();
        m.take_audio(&mut audio);
    }
    m.set_perf(None);
    m.set_frame_skip(false);
    let replayed = t.cycles_of(slow.kind).into_iter().find(|c| c.start == slow.start && c.start_t == slow.start_t);
    h.seek(m, back)?;
    Ok(SlowDetail { cycle: *slow, replayed, routines: acc.rows(symbols), memory: acc.memory(), frames_t })
}

// ------------------------------------------------------------ A/B compare

/// One number of two runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    pub name: &'static str,
    pub a: f64,
    pub b: f64,
    pub lower_is_better: bool,
    /// How to show it: "T", "%", "/s", "".
    pub unit: &'static str,
}

impl Metric {
    pub fn delta(&self) -> f64 {
        self.b - self.a
    }

    /// Better, worse, or the same (within 0.5 %).
    pub fn better(&self) -> Option<bool> {
        let d = self.delta();
        if d.abs() <= self.a.abs().max(self.b.abs()) * 0.005 {
            return None;
        }
        Some((d < 0.0) == self.lower_is_better)
    }

    pub fn show(&self, v: f64) -> String {
        match self.unit {
            "T" => format!("{} T", thousands(v.round().max(0.0) as u64)),
            "%" => format!("{v:.1} %"),
            "/s" => format!("{v:.2}/s"),
            _ => format!("{v:.0}"),
        }
    }
}

/// A routine's time in two runs (T a frame).
#[derive(Clone, Debug, PartialEq)]
pub struct RoutineDelta {
    pub name: String,
    pub a: f64,
    pub b: f64,
}

/// Two runs of the same recording side by side.
#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub a: String,
    pub b: String,
    pub kind: CycleKind,
    pub hist: ([u32; 9], [u32; 9]),
    pub metrics: Vec<Metric>,
    /// The biggest changes first.
    pub routines: Vec<RoutineDelta>,
    /// Did the change help? (None: no measurable change.)
    pub helped: Option<bool>,
    pub summary: String,
}

/// Compare a baseline run `a` with a new run `b` of the same recording.
pub fn compare(a: &Run, b: &Run) -> Comparison {
    let ca = a.status.cadence.clone().unwrap_or_default();
    let cb = b.status.cadence.clone().unwrap_or_default();
    let ba = a.status.budget.clone().unwrap_or_default();
    let bb = b.status.budget.clone().unwrap_or_default();
    let cont = |r: &Run| r.status.contention.as_ref().map_or(0.0, |c| c.per_frame() as f64);
    let metrics = vec![
        Metric { name: "rate", a: a.per_s() as f64, b: b.per_s() as f64, lower_is_better: false, unit: "/s" },
        Metric { name: "work, average", a: a.avg_work(), b: b.avg_work(), lower_is_better: true, unit: "T" },
        Metric { name: "work, worst 1 %", a: ba.worst1 as f64, b: bb.worst1 as f64, lower_is_better: true, unit: "T" },
        Metric { name: "work, worst", a: ba.worst as f64, b: bb.worst as f64, lower_is_better: true, unit: "T" },
        Metric {
            name: "late",
            a: ca.slipped as f64 * 100.0,
            b: cb.slipped as f64 * 100.0,
            lower_is_better: true,
            unit: "%",
        },
        Metric {
            name: "longest slip streak",
            a: ca.longest_slip as f64,
            b: cb.longest_slip as f64,
            lower_is_better: true,
            unit: "",
        },
        Metric { name: "contention a frame", a: cont(a), b: cont(b), lower_is_better: true, unit: "T" },
    ];
    let per_frame = |r: &Run| -> HashMap<String, f64> {
        r.routines.iter().map(|x| (x.name.clone(), x.t as f64 / r.frames.max(1) as f64)).collect()
    };
    let (pa, pb) = (per_frame(a), per_frame(b));
    let mut names: Vec<&String> = pa.keys().chain(pb.keys()).collect();
    names.sort();
    names.dedup();
    let mut routines: Vec<RoutineDelta> = names
        .into_iter()
        .map(|n| RoutineDelta { name: n.clone(), a: pa.get(n).copied().unwrap_or(0.0), b: pb.get(n).copied().unwrap_or(0.0) })
        .filter(|d| (d.b - d.a).abs() >= 0.5)
        .collect();
    routines.sort_by(|x, y| (y.b - y.a).abs().total_cmp(&(x.b - x.a).abs()).then(x.name.cmp(&y.name)));
    let work = &metrics[1];
    let late = &metrics[4];
    let helped = match (work.better(), late.better()) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), _) | (_, Some(true)) => Some(true),
        _ => None,
    };
    let pct = |m: &Metric| if m.a.abs() > 0.0 { m.delta() * 100.0 / m.a } else { 0.0 };
    let mut summary = match helped {
        Some(true) => "Yes, it helped: ".to_string(),
        Some(false) => "No, it made it slower: ".to_string(),
        None => "No measurable change: ".to_string(),
    };
    summary += &format!(
        "work per {} {} {:.1} % ({} → {} on average); late {} → {}",
        ca.kind.noun(),
        if work.delta() <= 0.0 { "fell" } else { "rose" },
        pct(work).abs(),
        work.show(work.a),
        work.show(work.b),
        late.show(late.a),
        late.show(late.b),
    );
    // (Not the wait: it shrinks as work grows.)
    let waits = [a.wait_routine.as_deref(), b.wait_routine.as_deref()];
    if let Some(r) = routines.iter().find(|r| !waits.contains(&Some(r.name.as_str()))) {
        summary += &format!("; the biggest change: {} {:+.0} T a frame", r.name, r.b - r.a);
    }
    Comparison {
        a: a.label.clone(),
        b: b.label.clone(),
        kind: ca.kind,
        hist: (ca.hist, cb.hist),
        metrics,
        routines,
        helped,
        summary,
    }
}

// ------------------------------------------------------------ headroom

/// Spare time a cycle, in T-states and in the game's own terms.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Headroom {
    /// T-states a cycle may take, and the spare at the average and at the
    /// worst 1 % of cycles.
    pub available: u32,
    pub spare_avg: i64,
    pub spare_worst1: i64,
    /// The routine called most often a cycle (the game's per-object
    /// work: a sprite, an enemy), its calls a cycle and T a call, and how
    /// many more calls fit in the spare time at the worst 1 %.
    pub item: Option<(String, f32, u32, u32)>,
}

impl Headroom {
    pub fn text(&self) -> String {
        let mut s = format!(
            "Spare {} T a cycle on average, {} T at the worst 1 % (of {} T)",
            self.spare_avg,
            self.spare_worst1,
            thousands(self.available as u64)
        );
        if let Some((name, per, cost, room)) = &self.item {
            s += &format!(
                ": room for about {room} more {name} call{} ({} T each, {per:.1} a cycle now)",
                if *room == 1 { "" } else { "s" },
                thousands(*cost as u64)
            );
        }
        s
    }
}

/// Headroom from the statistics and the routines' costs: `routines` are
/// (name, calls, T over the run), `cycles` the cycles of the run.
pub fn headroom(p: &PerfStatus, routines: &[(String, u64, u64)], cycles: usize) -> Option<Headroom> {
    let b = p.budget.as_ref().filter(|b| b.available > 0)?;
    let spare_worst1 = b.available as i64 - b.worst1 as i64;
    let item = routines
        .iter()
        .filter(|(n, calls, t)| *calls as usize >= 2 * cycles.max(1) && *t >= 50 * *calls && n != "ROM")
        .max_by(|x, y| x.1.cmp(&y.1).then(y.0.cmp(&x.0)))
        .map(|(n, calls, t)| {
            let cost = (*t / *calls).max(1) as u32;
            let room = (spare_worst1.max(0) as u64 / cost as u64) as u32;
            (n.clone(), *calls as f32 / cycles.max(1) as f32, cost, room)
        });
    Some(Headroom { available: b.available, spare_avg: b.available as i64 - b.avg as i64, spare_worst1, item })
}

// ------------------------------------------------------------ the lab

/// What the lab has measured, for the views (in `PerfStatus::lab`).
#[derive(Clone, Debug, Default)]
pub struct Lab {
    /// Work in progress ("Profiling the session…").
    pub busy: Option<String>,
    /// The last result or error, for a line under the buttons.
    pub message: Option<String>,
    pub slow: Option<Arc<SlowDetail>>,
    /// The latest run of the session's recording, and the pinned baseline.
    pub run: Option<Arc<Run>>,
    pub baseline: Option<Arc<Run>>,
    pub compare: Option<Arc<Comparison>>,
    pub detected: Option<LoopGuess>,
    pub matrix: Option<Arc<Vec<MatrixRow>>>,
    pub report: Option<PathBuf>,
}

/// The `.fdbg`'s names for the memory at `addr..addr + len`: the static
/// variables there (C and BASIC builds; "score", "enemies[3]",
/// "player+2"), the first two, else None (the nearest symbol names it).
pub fn data_name(info: &zxc_debug::DebugInfo, addr: u16, len: u16) -> Option<String> {
    let (lo, hi) = (addr as u32, addr as u32 + len.max(1) as u32);
    let mut names: Vec<(u32, String)> = Vec::new();
    for v in &info.variables {
        for l in &v.locs {
            let zxc_debug::Location::Static(a) = l.loc else { continue };
            if a.page != 0 {
                continue;
            }
            let (start, size) = (a.addr as u32, info.size_of(v.ty).max(1));
            if start < hi && lo < start + size && !names.iter().any(|(_, n)| n == &v.name) {
                let off = lo.saturating_sub(start);
                let name = if off == 0 || lo < start { v.name.clone() } else { format!("{}+{off}", v.name) };
                names.push((start, name));
            }
        }
    }
    names.sort();
    match names.len() {
        0 => None,
        1 => Some(names.remove(0).1),
        _ => Some(format!("{}, {}", names[0].1, names[1].1)),
    }
}

/// The telemetry to time updates with: the Kit's, with the loop found in
/// place of its update probes when the build has no `fr_stats` (an older
/// Kit, or `fr_update` without the frame module's record), else the loop
/// found alone.
pub fn with_loop(kit: Option<Telemetry>, found: Option<Telemetry>) -> Option<Telemetry> {
    match (kit, found) {
        (Some(k), Some(f)) if k.stats.is_none() && !k.detected => Some(Telemetry {
            update_end: f.update_end,
            update_start: f.update_start,
            detected: true,
            ..k
        }),
        (k, f) => k.or(f),
    }
}

/// The symbols the lab names routines with (sent with each command; two
/// are equal when they are the same table).
#[derive(Clone)]
pub struct Names(pub Arc<Symbols>);

impl PartialEq for Names {
    fn eq(&self, o: &Names) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}

impl std::fmt::Debug for Names {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Names({} symbols)", self.0.len())
    }
}

/// What the Statistics tab asks the lab for.
#[derive(Clone, Debug, PartialEq)]
pub enum LabCmd {
    /// Replay a slow update (one of `PerfStatus::slow`) at full detail.
    ReplaySlow(SlowCycle),
    /// Profile the session's recording from its start, on a machine of
    /// its own.
    ProfileSession,
    /// Keep the latest run as the baseline (A).
    PinBaseline,
    /// Run the session's recording again (B), on this tape when given (the
    /// current build), and compare it with the baseline.
    Compare(Option<(String, Arc<Vec<u8>>)>),
    /// Look for the game loop (no Kit telemetry needed).
    FindLoop,
    /// Run the session's recording on every model.
    Matrix,
    /// Write the report into this folder, titled.
    Export(PathBuf, String),
    /// Forget the lab's results.
    Clear,
}

/// What a lab command runs on: the history and its machine, the
/// telemetry in use, the statistics (for the report).
pub struct LabCtx<'a> {
    pub h: Option<&'a mut History>,
    pub m: &'a mut zx::Machine,
    pub tel: Option<Telemetry>,
    pub status: Option<&'a PerfStatus>,
    /// Run long jobs here and now (headless scripts) instead of on a
    /// thread of their own.
    pub sync: bool,
}

enum Done {
    Run(Result<Run, String>, bool),
    Loop(Result<LoopGuess, String>),
    Matrix(Result<Vec<MatrixRow>, String>),
}

/// The lab: its results and the job running.
#[derive(Default)]
pub struct LabEngine {
    lab: Lab,
    shown: Option<Arc<Lab>>,
    job: Option<std::sync::mpsc::Receiver<Done>>,
}

impl LabEngine {
    /// The results, for `PerfStatus::lab`.
    pub fn snapshot(&mut self) -> Arc<Lab> {
        self.shown.get_or_insert_with(|| Arc::new(self.lab.clone())).clone()
    }

    fn changed(&mut self) {
        self.shown = None;
    }

    fn say(&mut self, s: impl Into<String>) {
        self.lab.message = Some(s.into());
        self.changed();
    }

    /// The loop found, as telemetry for the tracker.
    pub fn detected(&self) -> Option<Telemetry> {
        self.lab.detected.as_ref().map(LoopGuess::telemetry)
    }

    /// The session's recording (a replay of the history's current part).
    fn session(cx: &mut LabCtx<'_>) -> Result<Replay, String> {
        let h = cx.h.as_deref_mut().ok_or("The session history is off (Machine > Rewind)")?;
        if !h.is_recording() || h.keyframe_count() == 0 {
            return Err("Nothing recorded yet: play for a while first".into());
        }
        let data = h.save_replay(cx.m, "Ferrite performance view")?;
        zx_history::file::parse(&data)
    }

    fn spawn(&mut self, sync: bool, what: &str, f: impl FnOnce() -> Done + Send + 'static) -> Option<Telemetry> {
        if sync {
            return self.finish(f());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("perf-lab".into())
            .spawn(move || {
                let _ = tx.send(f());
            })
            .ok()?;
        self.job = Some(rx);
        self.lab.busy = Some(what.to_string());
        self.changed();
        None
    }

    /// A job finished: its results in. Returns the telemetry of a loop
    /// just found.
    pub fn poll(&mut self) -> Option<Telemetry> {
        let done = self.job.as_ref()?.try_recv();
        match done {
            Ok(d) => {
                self.job = None;
                self.finish(d)
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => {
                self.job = None;
                self.lab.busy = None;
                self.say("The lab's job failed");
                None
            }
        }
    }

    fn finish(&mut self, d: Done) -> Option<Telemetry> {
        self.lab.busy = None;
        self.changed();
        match d {
            Done::Run(Ok(run), compare_it) => {
                let secs = run.elapsed.as_secs_f64();
                // (A changed build is expected to leave the recording's
                // path: its inputs are still played at their frames.)
                let other = compare_it && run.label == "the current build";
                self.lab.message = Some(format!(
                    "Replayed {} frames in {secs:.2} s ({:.0} frames/s){}",
                    run.frames,
                    run.frames as f64 / secs.max(1e-6),
                    match run.diverged {
                        Some(f) if !other => format!("; it went its own way from frame {f} (the recording does not replay exactly)"),
                        _ => String::new(),
                    }
                ));
                let run = Arc::new(run);
                if compare_it && let Some(a) = &self.lab.baseline {
                    self.lab.compare = Some(Arc::new(compare(a, &run)));
                }
                self.lab.run = Some(run);
                None
            }
            Done::Loop(Ok(g)) => {
                let tel = g.telemetry();
                self.lab.message = None;
                self.lab.detected = Some(g);
                Some(tel)
            }
            Done::Matrix(Ok(rows)) => {
                self.lab.message = None;
                self.lab.matrix = Some(Arc::new(rows));
                None
            }
            Done::Run(Err(e), _) | Done::Loop(Err(e)) | Done::Matrix(Err(e)) => {
                self.lab.message = Some(e);
                None
            }
        }
    }

    /// Run a command. Returns the telemetry of a loop found (the caller
    /// gives it to its tracker when the program has no Kit telemetry).
    pub fn command(&mut self, c: LabCmd, names: Names, mut cx: LabCtx<'_>) -> Option<Telemetry> {
        if self.job.is_some() && !matches!(c, LabCmd::Clear) {
            self.say("Busy: one job at a time");
            return None;
        }
        let symbols = names.0;
        // The telemetry runs use: the Kit's, else the loop found.
        let tel = cx.tel.clone().or_else(|| self.detected());
        match c {
            LabCmd::ReplaySlow(slow) => {
                let Some(h) = cx.h.as_deref_mut() else {
                    self.say("The session history is off (Machine > Rewind): slow updates cannot be replayed");
                    return None;
                };
                match replay_slow(h, cx.m, &slow, tel, &symbols) {
                    Ok(d) => {
                        self.lab.message = None;
                        self.lab.slow = Some(Arc::new(d));
                        self.changed();
                    }
                    Err(e) => self.say(e),
                }
                None
            }
            LabCmd::ProfileSession | LabCmd::Compare(_) => {
                let r = match Self::session(&mut cx) {
                    Ok(r) => r,
                    Err(e) => {
                        self.say(e);
                        return None;
                    }
                };
                let compare_it = matches!(c, LabCmd::Compare(_));
                if compare_it && self.lab.baseline.is_none() {
                    self.say("Pin a baseline first");
                    return None;
                }
                let media = match c {
                    LabCmd::Compare(Some((name, data))) => Some(Media { name, data }),
                    _ => None,
                };
                let label = if compare_it {
                    if media.is_some() { "the current build".to_string() } else { "again".to_string() }
                } else {
                    "the session".to_string()
                };
                // B replays as many frames as A did (the session has gone on).
                let max_frames = if compare_it { self.lab.baseline.as_ref().map(|a| a.frames) } else { None };
                let o = RunOpts { label, tel, media, max_frames, ..Default::default() };
                self.spawn(cx.sync, "Replaying the session with the profiler…", move || {
                    Done::Run(profile_replay(&r, &o, &symbols), compare_it)
                })
            }
            LabCmd::PinBaseline => {
                match self.lab.run.clone() {
                    Some(r) => {
                        self.lab.baseline = Some(r);
                        self.lab.compare = None;
                        self.say("Baseline pinned: change the program, build it, then Compare");
                    }
                    None => self.say("Profile the session first"),
                }
                None
            }
            LabCmd::FindLoop => match crate::perf_loop::copy_machine(cx.m) {
                Ok(mut copy) => self.spawn(cx.sync, "Looking for the game loop…", move || {
                    Done::Loop(crate::perf_loop::find_loop(&mut copy, 150))
                }),
                Err(e) => {
                    self.say(e);
                    None
                }
            },
            LabCmd::Matrix => {
                let r = match Self::session(&mut cx) {
                    Ok(r) => r,
                    Err(e) => {
                        self.say(e);
                        return None;
                    }
                };
                let o = RunOpts { label: "matrix".into(), tel, ..Default::default() };
                self.spawn(cx.sync, "Running the recording on every model…", move || {
                    Done::Matrix(model_matrix(&r, &MATRIX_MODELS, &o, &symbols))
                })
            }
            LabCmd::Export(dir, title) => {
                let empty = PerfStatus::default();
                let p = cx.status.unwrap_or(&empty);
                let describe = |a: u16| crate::symbols::Symbols::describe(&symbols, a);
                match crate::perf_report::export(&dir, &title, p, &self.lab, &describe) {
                    Ok(path) => {
                        self.lab.report = Some(path.clone());
                        self.say(format!("Report written to {} (a local file)", path.display()));
                    }
                    Err(e) => self.say(e),
                }
                None
            }
            LabCmd::Clear => {
                self.job = None;
                self.lab = Lab::default();
                self.changed();
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "perf_lab_tests.rs"]
mod tests;
