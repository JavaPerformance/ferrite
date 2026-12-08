//! The performance view's numbers (docs/studio/PERF.md): what the
//! Statistics tab, the play-mode overlay and the frame timeline show.
//!
//! The machine records frames (`zx::Machine::set_perf`: busy, halted,
//! interrupt and contended T-states in 32 T bins, and the frame's events)
//! while one of those views is on screen. [`PerfTracker`] turns them, and
//! the counters a Kit project's frame module keeps, into:
//!
//! * the game's cycles: its updates (Kit telemetry: `fr_stats`, timed by
//!   probes at `fr_update` and `fr_update.go`), else its pictures (any
//!   128K game: $7FFD writes that flip the screen), else the frames;
//! * the cadence (frames per cycle) against a target, the budget (work
//!   and deliberate waits against the T-states a cycle may take);
//! * interrupt health, stack high-water marks and the scheduler's tasks.
//!
//! Both the emulation thread and `--headless` runs feed a tracker.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use zx::{PerfFrame, PerfKind};

/// Frames kept for the timeline (3 seconds).
pub const TIMELINE_FRAMES: usize = 150;
/// Frames the statistics cover (10 seconds), and cycles.
const STAT_FRAMES: usize = 500;
const STAT_CYCLES: usize = STAT_FRAMES;
/// A cycle is on time when it takes at most the target; the target is
/// met (PASS) when this share of the cycles is on time.
pub const PASS_SHARE: f32 = 0.95;
/// T-states of the scheduler's CALL to a task (not part of its cost).
const CALL_T: u64 = 17;

/// The frame module's telemetry record (`fr_stats`): where each field is
/// (offsets; `None`: the record has no such field).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatsLayout {
    pub version: Option<u16>,
    pub updates: Option<u16>,
    pub frames: Option<u16>,
    pub overruns: Option<u16>,
    pub rate: Option<u16>,
    pub spare: Option<u16>,
}

impl Default for StatsLayout {
    /// Version 1 (games/kit/frame.asm).
    fn default() -> Self {
        StatsLayout {
            version: Some(0),
            updates: Some(1),
            frames: Some(3),
            overruns: Some(5),
            rate: Some(7),
            spare: Some(9),
        }
    }
}

/// The scheduler's task table (`FR_TASK_TAB`, records `fr_task`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskTable {
    pub addr: u16,
    pub count: u16,
    pub stride: u16,
    pub routine: u16,
    pub flags: Option<u16>,
    pub overruns: Option<u16>,
    pub budget: Option<u16>,
}

/// Where a Kit project's telemetry is, from its symbols and debug info.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Telemetry {
    /// `fr_stats` and its layout.
    pub stats: Option<(u16, StatsLayout)>,
    /// `fr_update`: an update's work ends (the wait begins).
    pub update_end: Option<u16>,
    /// `fr_update.go`: the wait is over, an update begins.
    pub update_start: Option<u16>,
    /// `fr_tasks.call`: the scheduler calls a task (its return is 3 on).
    pub task_call: Option<u16>,
    pub tasks: Option<TaskTable>,
    /// The main stack: lowest and highest SP (`STACK_TOP - STACK_SIZE`,
    /// `STACK_TOP`).
    pub stack: Option<(u16, u16)>,
    /// `GX_GUARD`: the bytes an interrupt may push below SP while the Kit
    /// fills a buffer with PUSH.
    pub guard: Option<u16>,
    /// Where `fr_updates` and `overruns` are (the symbols): `fr_stats`
    /// must point there, or the program running is not this build.
    pub counters: Option<(u16, u16)>,
    /// Routines with a `;@ cost` (from the `.fdbg`), timed live.
    pub routines: Vec<CostedRoutine>,
    /// Not the Kit's: a loop found by `perf_loop::find_loop` (its wait
    /// and exit as `update_end` and `update_start`), timed without
    /// `fr_stats`.
    pub detected: bool,
}

/// A routine whose contract declares its cost.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CostedRoutine {
    pub entry: u16,
    pub name: String,
    /// `cost A..B` (or `cost A`): T-states.
    pub min: u32,
    pub max: u32,
    /// The part that depends on the arguments (`+ 74..110 per pixel`):
    /// then `min..max` is only the fixed part.
    pub per: Option<String>,
}

/// The `cost` clause of a contract line (`... cost 250..400 + 74..110 per
/// pixel stack 4 ...`).
fn parse_cost(contract: &str) -> Option<(u32, u32, Option<String>)> {
    let mut words = contract.split_whitespace().skip_while(|w| *w != "cost").skip(1);
    let range = words.next()?;
    let (min, max) = match range.split_once("..") {
        Some((a, b)) => (a.parse().ok()?, b.parse().ok()?),
        None => {
            let n = range.parse().ok()?;
            (n, n)
        }
    };
    let rest: Vec<&str> = words.take_while(|w| !matches!(*w, "stack" | "pure" | "requires" | "clobbers")).collect();
    let per = (rest.first() == Some(&"+")).then(|| rest.join(" "));
    Some((min, max, per))
}

/// The struct type (size, element count, fields) of a variable in the
/// debug info.
/// A record's size, the element count, its fields (name, offset).
type Record = (u32, u32, Vec<(String, u32)>);

fn record_of(d: &zxc_debug::DebugInfo, var: &str) -> Option<Record> {
    use zxc_debug::Type;
    let v = d.variables.iter().find(|v| v.name == var)?;
    let mut ty = d.types.get(v.ty as usize)?;
    let mut count = 1;
    for _ in 0..8 {
        match ty {
            Type::Typedef { ty: t, .. } => ty = d.types.get(*t as usize)?,
            Type::Array { elem, dims } => {
                count = dims.iter().map(|d| d.count).product();
                ty = d.types.get(*elem as usize)?;
            }
            Type::Struct { size, fields, .. } => {
                return Some((*size, count, fields.iter().map(|f| (f.name.clone(), f.offset)).collect()));
            }
            _ => return None,
        }
    }
    None
}

impl Telemetry {
    /// Look the Kit's telemetry up: `sym` resolves symbols (labels and
    /// EQUs), `debug` (the build's `.fdbg`) gives the records' layouts
    /// (without it, the Kit's own). None when the program has none of it.
    pub fn resolve(sym: &dyn Fn(&str) -> Option<u16>, debug: Option<&zxc_debug::DebugInfo>) -> Option<Telemetry> {
        let field = |fields: &[(String, u32)], n: &str| fields.iter().find(|(f, _)| f == n).map(|(_, o)| *o as u16);
        let stats = sym("fr_stats").map(|a| {
            let layout = match debug.and_then(|d| record_of(d, "fr_stats")) {
                Some((_, _, f)) => StatsLayout {
                    version: field(&f, "version"),
                    updates: field(&f, "updates"),
                    frames: field(&f, "frames"),
                    overruns: field(&f, "overruns"),
                    rate: field(&f, "rate"),
                    spare: field(&f, "spare"),
                },
                None => StatsLayout::default(),
            };
            (a, layout)
        });
        let tasks = sym("FR_TASK_TAB").map(|addr| match debug.and_then(|d| record_of(d, "FR_TASK_TAB")) {
            Some((size, count, f)) => TaskTable {
                addr,
                count: count as u16,
                stride: size as u16,
                routine: field(&f, "routine").unwrap_or(0),
                flags: field(&f, "flags"),
                overruns: field(&f, "overruns"),
                budget: field(&f, "budget"),
            },
            None => TaskTable {
                addr,
                count: sym("FR_TASKS").unwrap_or(8),
                stride: 10,
                routine: 0,
                flags: Some(4),
                overruns: Some(6),
                budget: Some(8),
            },
        });
        // STACK_SIZE: the Kit's `;@ config STACK_SIZE 512` unless the
        // project sets it.
        let stack = match (sym("STACK_TOP"), sym("STACK_SIZE").unwrap_or(512)) {
            (Some(top), size) if size > 0 && size < top => Some((top - size, top)),
            _ => None,
        };
        let t = Telemetry {
            stats,
            update_end: sym("fr_update"),
            update_start: sym("fr_update.go"),
            task_call: sym("fr_tasks.call"),
            tasks,
            stack,
            guard: sym("GX_GUARD"),
            counters: sym("fr_updates").zip(sym("overruns")),
            detected: false,
            routines: debug
                .map(|d| {
                    let mut v: Vec<CostedRoutine> = d
                        .functions
                        .iter()
                        .filter(|f| f.entry.page == 0)
                        .filter_map(|f| {
                            let (min, max, per) = parse_cost(f.contract.as_deref()?)?;
                            Some(CostedRoutine { entry: f.entry.addr, name: f.name.clone(), min, max, per })
                        })
                        .collect();
                    v.sort_by_key(|r| r.entry);
                    v.dedup_by_key(|r| r.entry);
                    v
                })
                .unwrap_or_default(),
        };
        (t.stats.is_some() || t.update_start.is_some() || t.task_call.is_some() || !t.routines.is_empty()).then_some(t)
    }

    /// What the machine should record for it.
    pub fn config(&self) -> zx::PerfConfig {
        let mut probes: Vec<u16> = [self.update_end, self.update_start].into_iter().flatten().collect();
        if let Some(c) = self.task_call {
            probes.extend([c, c.wrapping_add(3)]);
        }
        zx::PerfConfig {
            probes,
            stack: self.stack,
            wait: self.update_end.zip(self.update_start),
            routines: self.routines.iter().map(|r| r.entry).collect(),
            ..Default::default()
        }
    }
}

/// What a game's cycle is measured between.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CycleKind {
    /// Kit telemetry: from one update to the next.
    Updates,
    /// $7FFD flips: from one picture to the next.
    Pictures,
    /// No knowledge of the game's loop: frames.
    #[default]
    Frames,
}

impl CycleKind {
    pub fn noun(self) -> &'static str {
        match self {
            CycleKind::Updates => "update",
            CycleKind::Pictures => "picture",
            CycleKind::Frames => "frame",
        }
    }
}

/// Where the target (frames per cycle) comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetSource {
    /// Set in the Statistics tab.
    Manual,
    /// The frame module's rate (`fr_rate`).
    FrameModule,
    /// The cadence seen most often.
    #[default]
    Typical,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cadence {
    pub kind: CycleKind,
    pub cycles: usize,
    /// Emulated seconds the cycles cover.
    pub seconds: f32,
    /// Cycles of 1, 2, ... 8 frames, and 9 or more.
    pub hist: [u32; 9],
    /// The cadence seen most often (frames).
    pub typical: u32,
    pub target: u32,
    pub target_source: TargetSource,
    /// Share of cycles longer than the target.
    pub slipped: f32,
    /// The most cycles in a row longer than the target.
    pub longest_slip: u32,
    /// Standard deviation of the cycles' length, ms.
    pub jitter_ms: f32,
    /// The worst 1 %: at least this many frames.
    pub worst1: u32,
    /// Share on time; PASS when at least `PASS_SHARE`.
    pub on_time: f32,
    pub pass: bool,
}

/// Work against the T-states a cycle may take (target x frame).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Budget {
    pub kind: CycleKind,
    /// T-states a cycle may take.
    pub available: u32,
    pub avg: u32,
    pub worst: u32,
    pub worst1: u32,
    /// Deliberate waits (the frame module's wait, HALT) as a share of the
    /// time.
    pub wait_share: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IsrHealth {
    /// Interrupt routines timed (in the statistics' frames).
    pub count: u32,
    pub avg: u32,
    pub worst: u32,
    /// T-state of acceptance in the frame: lowest, highest, deviation.
    pub start_min: u32,
    pub start_max: u32,
    pub start_sigma: f32,
    /// Frames whose interrupt was not taken (DI for its whole window):
    /// in the statistics' frames, and since recording started.
    pub lost: u32,
    pub lost_total: u64,
    /// Frames with more than one interrupt accepted.
    pub double: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StackInfo {
    /// The main program's lowest SP: in the statistics' frames, ever.
    pub main_min: Option<u16>,
    pub main_min_ever: Option<u16>,
    /// The declared stack (lowest, highest SP).
    pub stack: Option<(u16, u16)>,
    /// The deepest interrupt (bytes below the interrupted SP).
    pub isr_depth: u16,
    pub isr_depth_ever: u16,
    pub guard: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskRow {
    pub routine: u16,
    pub runs: u32,
    pub runs_per_s: f32,
    pub avg: u32,
    pub worst: u32,
    /// From the task table: overruns (to 255), budget (0: none set).
    pub overruns: Option<u8>,
    pub budget: Option<u16>,
}

/// Wait states lost to contention over the statistics' frames, and who
/// lost them (docs/studio/PERF.md §4, contention attribution).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contention {
    pub frames: u32,
    pub total: u64,
    /// By instruction (address, T), the most first (at most 1,024; the
    /// views group them by routine).
    pub code: Vec<(u16, u64)>,
    /// By the memory accessed (what, bank, block address, T), the most
    /// first (at most 2,048).
    pub mem: Vec<(zx::AccessKind, u8, u16, u64)>,
    /// While waiting: halted, or in the Kit's `fr_update` out of
    /// interrupts. Costs nothing; in neither `code` nor `mem`.
    pub wait: u64,
    /// I/O and internal (no-MREQ) cycles.
    pub other: u64,
}

impl Contention {
    pub fn per_frame(&self) -> u64 {
        self.total / self.frames.max(1) as u64
    }
}

/// A routine with a `;@ cost`, as measured over the statistics' frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoutineRow {
    pub routine: CostedRoutine,
    pub calls: u64,
    pub calls_per_s: f32,
    /// T-states a call without contention (what `;@ cost` counts): least,
    /// average, most.
    pub min: u32,
    pub avg: f32,
    pub max: u32,
    /// Contention a call, on average.
    pub contention: f32,
    /// Its share of the frames' time (contention included).
    pub share: f32,
}

impl RoutineRow {
    /// Over the declared maximum (a fixed cost only).
    pub fn over(&self) -> bool {
        self.routine.per.is_none() && self.max > self.routine.max
    }

    /// Under the declared minimum (the contract may be stale).
    pub fn under(&self) -> bool {
        self.calls > 0 && self.min < self.routine.min
    }
}

/// Add `x`'s calls to `e`.
fn merge_cost(e: &mut zx::RoutineCost, x: &zx::RoutineCost) {
    e.calls += x.calls;
    e.total += x.total;
    e.contention += x.contention;
    e.min = e.min.min(x.min);
    e.max = e.max.max(x.max);
    e.free_min = e.free_min.min(x.free_min);
    e.free_max = e.free_max.max(x.free_max);
}

/// Contention and routine costs of up to [`CONT_BUCKET`] frames.
#[derive(Default)]
struct ContBucket {
    frames: u32,
    total: u64,
    wait: u64,
    routines: std::collections::HashMap<u16, zx::RoutineCost>,
    code: std::collections::HashMap<u16, u64>,
    mem: std::collections::HashMap<(zx::AccessKind, u8, u16), u64>,
}

/// Beam races (writes to the displayed screen on the paper line the beam
/// was drawing) over the statistics' frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Races {
    /// Recorded frames, and those with races.
    pub frames: u32,
    pub frames_with: u32,
    pub total: u64,
    /// The most in one frame, and which.
    pub worst: u32,
    pub worst_frame: u64,
    /// By paper line over the last [`RACE_HEAT_FRAMES`] frames (192
    /// entries), for the picture's overlay.
    pub lines: Vec<u32>,
}

/// Frames the picture's race overlay sums.
pub const RACE_HEAT_FRAMES: usize = 50;

/// Frames a contention bucket covers; the statistics keep
/// `STAT_FRAMES / CONT_BUCKET` of them.
const CONT_BUCKET: u32 = 50;

/// The probes, for drawing their events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probes {
    pub update_start: Option<u16>,
    pub update_end: Option<u16>,
    pub task_call: Option<u16>,
}

/// Everything the views show.
#[derive(Clone, Debug, Default)]
pub struct PerfStatus {
    /// Frames are being recorded (false: turbo, RZX, nothing recorded yet).
    pub recording: bool,
    pub model: zx::Model,
    /// The Kit's telemetry is in memory and valid.
    pub telemetry: bool,
    /// Emulated seconds the statistics cover.
    pub seconds: f32,
    /// Updates per second (Kit telemetry), pictures shown per second
    /// (128K screen flips; None: no flips seen).
    pub updates_per_s: Option<f32>,
    pub pictures_per_s: Option<f32>,
    /// The frame module's rate (frames per update).
    pub rate: Option<u8>,
    /// Overruns counted by the Kit in the statistics' frames.
    pub kit_overruns: Option<u32>,
    pub cadence: Option<Cadence>,
    pub budget: Option<Budget>,
    pub isr: Option<IsrHealth>,
    pub stack: StackInfo,
    pub tasks: Vec<TaskRow>,
    pub contention: Option<Contention>,
    pub races: Races,
    /// The routines with a `;@ cost` that ran, the most time first.
    pub routines: Vec<RoutineRow>,
    pub probes: Probes,
    /// The timeline's frames, oldest first.
    pub frames: Vec<Arc<PerfFrame>>,
    /// Cycles slower than the target, newest first (rewind points).
    pub slow: Vec<SlowCycle>,
    /// The costliest cycles of the statistics' window, the worst first.
    pub worst: Vec<SlowCycle>,
    /// The updates are timed at a detected loop (no Kit telemetry).
    pub detected: bool,
    /// The lab's results (replays, A/B, the model matrix; set by the
    /// emulation thread).
    pub lab: Option<Arc<crate::perf_lab::Lab>>,
}

/// One frame, for the statistics.
#[derive(Clone, Copy, Debug, Default)]
struct FrameRec {
    frame: u64,
    recorded: bool,
    complete: bool,
    busy: u32,
    halted: u32,
    ints: u8,
    int_t: Option<u32>,
    isr_depth: u16,
    main_sp_min: Option<u16>,
    flips: u32,
    updates: Option<u32>,
    overruns: Option<u32>,
    races: u32,
}

/// One cycle of the game.
#[derive(Clone, Copy, Debug)]
struct Cycle {
    /// The frame it ended in.
    end: u64,
    frames: u32,
    period: u32,
    wait: u32,
    /// The frame and T-state it started at.
    start: u64,
    start_t: u32,
}

/// A cycle of the game (an update, a picture), where it started and what
/// it cost: the slow ones are kept as rewind points (slow-update capture).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlowCycle {
    pub kind: CycleKind,
    /// The frame (`Machine::frame_count` while it ran) and T-state it
    /// started at.
    pub start: u64,
    pub start_t: u32,
    pub frames: u32,
    /// T-states from its start to the next one's, and of those, not
    /// waiting.
    pub period: u32,
    pub work: u32,
    /// The target (frames) when it was measured.
    pub target: u32,
}

/// Slow cycles kept.
pub const SLOW_KEEP: usize = 32;

#[derive(Clone, Copy, Debug)]
struct IsrRun {
    start: u32,
    len: u32,
}

/// A point in emulated time: frame and T-state.
#[derive(Clone, Copy, Debug)]
struct At {
    frame: u64,
    abs: u64,
    /// Halted T-states up to here (cumulative).
    halted: u64,
}

#[derive(Default)]
pub struct PerfTracker {
    /// The source-level profiler (the Source tab, compilers M5): fed the
    /// same recorded frames, with `PerfConfig::profile` on.
    pub source: Option<zxdb::profile::Profiler>,
    /// Function entries of the build for its call tree.
    pub source_entries: Vec<u16>,
    tel: Option<Telemetry>,
    /// Frames per update set by the user.
    pub target: Option<u32>,
    model: zx::Model,
    timeline: VecDeque<Arc<PerfFrame>>,
    recs: VecDeque<FrameRec>,
    updates: VecDeque<Cycle>,
    pictures: VecDeque<Cycle>,
    isr: VecDeque<IsrRun>,
    tasks: BTreeMap<u16, VecDeque<(u64, u32)>>,
    cont: VecDeque<ContBucket>,
    table: Vec<(u16, u8, u16)>,
    // Chains across frames.
    last_frame: Option<u64>,
    halted_total: u64,
    upd_start: Option<At>,
    upd_end: Option<u64>,
    pic_start: Option<At>,
    open_int: Option<(u64, u32)>,
    open_task: Option<(u16, u64)>,
    last_flips: Option<u32>,
    last_counters: Option<(u16, u16)>,
    sampled: Option<u64>,
    stats_ok: bool,
    rate: Option<u8>,
    lost_total: u64,
    main_min_ever: Option<u16>,
    isr_depth_ever: u16,
    recording: bool,
    /// Frames of statistics kept (None: 10 s; whole runs keep more).
    window: Option<usize>,
    slow: VecDeque<SlowCycle>,
}

fn word(m: &zx::Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8
}

/// The `p`-quantile (0..1) of `v` (sorted in place).
fn quantile(v: &mut [u32], p: f32) -> u32 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[((v.len() - 1) as f32 * p).round() as usize]
}

fn push_capped<T>(q: &mut VecDeque<T>, v: T, cap: usize) {
    if q.len() >= cap {
        q.pop_front();
    }
    q.push_back(v);
}

impl PerfTracker {
    pub fn new() -> PerfTracker {
        PerfTracker::default()
    }

    /// A tracker whose statistics cover `frames` frames (a whole replay).
    pub fn with_window(frames: usize) -> PerfTracker {
        PerfTracker { window: Some(frames.max(1)), ..Default::default() }
    }

    fn stat_frames(&self) -> usize {
        self.window.unwrap_or(STAT_FRAMES)
    }

    /// The telemetry read (the Kit's, or a detected loop).
    pub fn telemetry(&self) -> Option<&Telemetry> {
        self.tel.as_ref()
    }

    /// Where the program waits (the Kit's `fr_update`, a detected loop).
    pub fn wait_at(&self) -> Option<u16> {
        self.tel.as_ref().and_then(|t| t.update_end)
    }

    /// The probes time updates: the build's telemetry is in memory, or
    /// the loop was detected.
    fn probes_ok(&self) -> bool {
        self.stats_ok || self.tel.as_ref().is_some_and(|t| t.detected)
    }

    /// The telemetry to read (and the probes to record for it).
    pub fn set_telemetry(&mut self, tel: Option<Telemetry>) {
        if tel != self.tel {
            self.tel = tel;
            self.reset();
        }
    }

    /// What the machine should record.
    pub fn config(&self) -> zx::PerfConfig {
        let mut c = self.tel.as_ref().map(Telemetry::config).unwrap_or_default();
        if self.source.is_some() {
            c.profile = true;
            c.entries = self.source_entries.clone();
        }
        c
    }

    /// Forget everything (a reset, a load, the view opened again).
    pub fn reset(&mut self) {
        let (tel, target, model, window) = (self.tel.take(), self.target, self.model, self.window);
        let (source, source_entries) = (self.source.take(), std::mem::take(&mut self.source_entries));
        *self = PerfTracker { tel, target, model, source, source_entries, window, ..Default::default() };
    }

    /// After `run_frame`: take the recorded frames and sample the counters
    /// (nothing when the frame stopped at a breakpoint before its end).
    pub fn after_frame(&mut self, m: &mut zx::Machine) {
        let frames = m.take_perf_frames();
        self.after_frames(m, frames);
    }

    /// [`Self::after_frame`] with the frames already taken (a replay looks
    /// at them too).
    pub fn after_frames(&mut self, m: &zx::Machine, frames: Vec<PerfFrame>) {
        let n = m.frame_count();
        if let Some(p) = self.source.as_mut() {
            for f in &frames {
                p.add(f);
            }
        }
        if self.sampled == Some(n) && frames.is_empty() {
            return;
        }
        if m.model() != self.model {
            self.reset();
            self.model = m.model();
        }
        if let Some(s) = self.sampled
            && n < s
        {
            // Reset, a state loaded, rewound: a new run.
            self.reset();
        }
        self.recording = !frames.is_empty() || (self.recording && m.perf_on() && m.cpu_speed() == 1);
        for f in frames {
            self.frame(f);
        }
        if n == 0 || self.sampled == Some(n) {
            return;
        }
        self.sampled = Some(n);
        self.sample(m, n - 1);
    }

    /// Drop frames recorded meanwhile that are not the game's (run-ahead,
    /// rewinding).
    pub fn discard(m: &mut zx::Machine) {
        if m.perf_on() {
            m.take_perf_frames();
        }
    }

    fn rec_mut(&mut self, frame: u64) -> &mut FrameRec {
        if self.recs.back().is_none_or(|r| r.frame != frame) {
            let cap = self.stat_frames();
            push_capped(&mut self.recs, FrameRec { frame, ..Default::default() }, cap);
        }
        self.recs.back_mut().unwrap()
    }

    /// The counters at the end of frame `frame`.
    fn sample(&mut self, m: &zx::Machine, frame: u64) {
        let flips = m.flip_count();
        let df = self.last_flips.map_or(0, |l| flips.wrapping_sub(l));
        self.last_flips = Some(flips);
        let mut counters = None;
        self.stats_ok = false;
        if let Some((a, l)) = self.tel.as_ref().and_then(|t| t.stats) {
            let ptr = |o: Option<u16>| o.map(|o| word(m, a.wrapping_add(o)));
            let version = l.version.map(|o| m.peek(a.wrapping_add(o)));
            let (upd, ovr, rate) = (ptr(l.updates), ptr(l.overruns), ptr(l.rate));
            let expected = self.tel.as_ref().and_then(|t| t.counters);
            if version == Some(1)
                && let (Some(upd), Some(ovr)) = (upd, ovr)
                && upd != 0
                && ovr != 0
                && expected.is_none_or(|e| e == (upd, ovr))
            {
                let r = rate.map(|r| m.peek(r));
                if r.is_none_or(|r| (1..=50).contains(&r)) {
                    self.stats_ok = true;
                    self.rate = r;
                    counters = Some((word(m, upd), word(m, ovr)));
                }
            }
        }
        let deltas = match (self.last_counters, counters) {
            (Some((u0, o0)), Some((u1, o1))) => Some((u1.wrapping_sub(u0) as u32, o1.wrapping_sub(o0) as u32)),
            _ => None,
        };
        self.last_counters = counters;
        if let Some(t) = self.tel.as_ref().and_then(|t| t.tasks)
            && self.stats_ok
            && frame.is_multiple_of(10)
        {
            self.table.clear();
            for i in 0..t.count.min(32) {
                let e = t.addr.wrapping_add(i * t.stride);
                if t.flags.is_some_and(|f| m.peek(e.wrapping_add(f)) & 1 == 0) {
                    continue;
                }
                let routine = word(m, e.wrapping_add(t.routine));
                let over = t.overruns.map_or(0, |o| m.peek(e.wrapping_add(o)));
                let budget = t.budget.map_or(0, |o| word(m, e.wrapping_add(o)));
                self.table.push((routine, over, budget));
            }
        }
        let r = self.rec_mut(frame);
        r.flips = df;
        if let Some((u, o)) = deltas {
            r.updates = Some(u);
            r.overruns = Some(o);
        }
    }

    /// Halted T-states of `f` before T-state `t`.
    fn halted_before(f: &PerfFrame, t: u32) -> u64 {
        let i = (t / zx::PERF_BIN_T) as usize;
        let full: u64 = f.bins.iter().take(i).map(|b| b.halted as u64).sum();
        let part = f.bins.get(i).map_or(0, |b| {
            let into = t % zx::PERF_BIN_T;
            (b.halted as u64 * into as u64) / zx::PERF_BIN_T as u64
        });
        full + part
    }

    fn frame(&mut self, f: PerfFrame) {
        if let Some(l) = self.last_frame {
            if f.frame <= l {
                self.reset();
            } else if f.frame > l + 1 {
                // A gap (turbo, playback): the chains start again.
                self.upd_start = None;
                self.upd_end = None;
                self.pic_start = None;
                self.open_int = None;
                self.open_task = None;
            }
        }
        self.last_frame = Some(f.frame);
        let base = f.frame * f.total as u64;
        let probes = self.tel.as_ref().map(|t| (t.update_start, t.update_end, t.task_call)).unwrap_or_default();
        let mut int_t = None;
        for e in &f.events {
            let abs = base + e.t as u64;
            match e.kind {
                PerfKind::Int => {
                    int_t.get_or_insert(e.t);
                    self.open_int = Some((abs, e.t));
                }
                PerfKind::IntEnd => {
                    if let Some((t0, start)) = self.open_int.take() {
                        let cap = self.stat_frames();
                        push_capped(&mut self.isr, IsrRun { start, len: (abs - t0) as u32 }, cap);
                    }
                }
                // (The first arrival: a detected poll loop's head is
                // reached on every spin.)
                PerfKind::Probe if Some(e.a) == probes.1 => {
                    if self.upd_end.is_none() {
                        self.upd_end = Some(abs);
                    }
                }
                PerfKind::Probe if Some(e.a) == probes.0 => {
                    let at = At { frame: f.frame, abs, halted: 0 };
                    if let Some(s) = self.upd_start {
                        let wait = self.upd_end.filter(|&e| e >= s.abs).map_or(0, |e| abs - e);
                        let c = Cycle {
                            end: f.frame,
                            frames: (f.frame - s.frame) as u32,
                            period: (abs - s.abs) as u32,
                            wait: wait as u32,
                            start: s.frame,
                            start_t: (s.abs - s.frame * f.total as u64) as u32,
                        };
                        let cap = self.window.unwrap_or(STAT_CYCLES);
                        push_capped(&mut self.updates, c, cap);
                        if self.probes_ok() {
                            self.note_slow(CycleKind::Updates, c);
                        }
                    }
                    self.upd_start = Some(at);
                    self.upd_end = None;
                }
                PerfKind::Probe if probes.2.is_some_and(|c| c == e.a) => self.open_task = Some((e.b, abs)),
                PerfKind::Probe if probes.2.is_some_and(|c| c.wrapping_add(3) == e.a) => {
                    if let Some((routine, t0)) = self.open_task.take() {
                        let cost = (abs - t0).saturating_sub(CALL_T) as u32;
                        let q = self.tasks.entry(routine).or_default();
                        push_capped(q, (f.frame, cost), 1000);
                    }
                }
                PerfKind::Flip => {
                    let at = At { frame: f.frame, abs, halted: self.halted_total + Self::halted_before(&f, e.t) };
                    if let Some(s) = self.pic_start {
                        let c = Cycle {
                            end: f.frame,
                            frames: (f.frame - s.frame) as u32,
                            period: (abs - s.abs) as u32,
                            wait: (at.halted - s.halted) as u32,
                            start: s.frame,
                            start_t: (s.abs - s.frame * f.total as u64) as u32,
                        };
                        let cap = self.window.unwrap_or(STAT_CYCLES);
                        push_capped(&mut self.pictures, c, cap);
                        if !self.probes_ok() {
                            self.note_slow(CycleKind::Pictures, c);
                        }
                    }
                    self.pic_start = Some(at);
                }
                _ => {}
            }
        }
        self.halted_total += f.halted as u64;
        if f.complete && f.ints == 0 {
            self.lost_total += 1;
        }
        if let Some(sp) = f.main_sp_min {
            self.main_min_ever = Some(self.main_min_ever.map_or(sp, |m| m.min(sp)));
        }
        self.isr_depth_ever = self.isr_depth_ever.max(f.isr_depth);
        let r = self.rec_mut(f.frame);
        r.recorded = true;
        r.complete = f.complete;
        r.busy = f.busy;
        r.halted = f.halted;
        r.ints = f.ints;
        r.int_t = int_t;
        r.isr_depth = f.isr_depth;
        r.main_sp_min = f.main_sp_min;
        r.races = f.races;
        // Contention, by bucket.
        if self.cont.back().is_none_or(|b| b.frames >= CONT_BUCKET) {
            let cap = self.stat_frames().div_ceil(CONT_BUCKET as usize).max(1);
            push_capped(&mut self.cont, ContBucket::default(), cap);
        }
        let b = self.cont.back_mut().unwrap();
        b.frames += 1;
        b.total += f.contention as u64;
        b.wait += f.contention_wait as u64;
        for &(pc, t) in &f.contention_code {
            *b.code.entry(pc).or_insert(0) += t as u64;
        }
        for c in &f.contention_mem {
            *b.mem.entry((c.kind, c.bank, c.addr)).or_insert(0) += c.t as u64;
        }
        for r in &f.routines {
            let e = b.routines.entry(r.entry).or_insert(zx::RoutineCost {
                entry: r.entry,
                min: u32::MAX,
                free_min: u32::MAX,
                ..Default::default()
            });
            merge_cost(e, r);
        }
        push_capped(&mut self.timeline, Arc::new(f), TIMELINE_FRAMES);
    }

    /// The cadence seen most often in `kind`'s cycles so far.
    fn typical_of(&self, kind: CycleKind) -> u32 {
        let q = if kind == CycleKind::Updates { &self.updates } else { &self.pictures };
        let mut hist = [0u32; 9];
        for c in q {
            hist[(c.frames.max(1) as usize - 1).min(8)] += 1;
        }
        hist.iter().enumerate().max_by_key(|(i, n)| (**n, usize::MAX - i)).map_or(1, |(i, _)| i as u32 + 1)
    }

    /// Keep a cycle slower than the target (the target set, the frame
    /// module's rate, else the usual cadence once 8 cycles were seen).
    fn note_slow(&mut self, kind: CycleKind, c: Cycle) {
        let rate = self.rate.filter(|_| self.stats_ok).map(|r| r as u32);
        let seen = if kind == CycleKind::Updates { self.updates.len() } else { self.pictures.len() };
        let target = match self.target.or(rate) {
            Some(t) => t,
            None if seen >= 8 => self.typical_of(kind),
            None => return,
        };
        if c.frames > target {
            let s = SlowCycle {
                kind,
                start: c.start,
                start_t: c.start_t,
                frames: c.frames,
                period: c.period,
                work: c.period.saturating_sub(c.wait),
                target,
            };
            push_capped(&mut self.slow, s, SLOW_KEEP);
        }
    }

    /// The cycles the statistics use: updates (the Kit's telemetry or a
    /// detected loop), else pictures (flips), else frames; and the target.
    fn chosen(&self) -> (CycleKind, Vec<Cycle>, Option<(u32, TargetSource)>) {
        let since = self.recs.front().map_or(0, |r| r.frame);
        let updates: Vec<Cycle> = self.updates.iter().filter(|c| c.end >= since).copied().collect();
        let pictures: Vec<Cycle> = self.pictures.iter().filter(|c| c.end >= since).copied().collect();
        let manual = self.target.map(|t| (t, TargetSource::Manual));
        // (Probes count only while the build's telemetry is in memory: the
        // same addresses in another program mean nothing.)
        if self.probes_ok() && updates.len() >= 2 {
            let module = self.rate.filter(|_| self.stats_ok).map(|r| (r as u32, TargetSource::FrameModule));
            (CycleKind::Updates, updates, manual.or(module))
        } else if pictures.len() >= 2 {
            (CycleKind::Pictures, pictures, manual)
        } else {
            let frames = self
                .recs
                .iter()
                .filter(|r| r.recorded)
                .map(|r| Cycle {
                    end: r.frame,
                    frames: 1,
                    period: r.busy + r.halted,
                    wait: r.halted,
                    start: r.frame,
                    start_t: 0,
                })
                .collect();
            (CycleKind::Frames, frames, manual)
        }
    }

    fn slow_of(kind: CycleKind, c: &Cycle, target: u32) -> SlowCycle {
        SlowCycle {
            kind,
            start: c.start,
            start_t: c.start_t,
            frames: c.frames,
            period: c.period,
            work: c.period.saturating_sub(c.wait),
            target,
        }
    }

    /// Every cycle the statistics cover, oldest first (charts, replays).
    pub fn cycle_list(&self) -> Vec<SlowCycle> {
        let (kind, cycles, target) = self.chosen();
        let target = target.map_or_else(|| self.cadence(kind, &cycles, None, self.model.frame_hz()).target, |t| t.0);
        cycles.iter().map(|c| Self::slow_of(kind, c, target)).collect()
    }

    /// The cycles of `kind` kept (all of them, whatever the statistics
    /// show).
    pub fn cycles_of(&self, kind: CycleKind) -> Vec<SlowCycle> {
        let q = match kind {
            CycleKind::Updates => &self.updates,
            CycleKind::Pictures => &self.pictures,
            CycleKind::Frames => return self.cycle_list(),
        };
        let target = self.target.unwrap_or(0);
        q.iter().map(|c| Self::slow_of(kind, c, target)).collect()
    }

    fn cadence(
        &self,
        kind: CycleKind,
        cycles: &[Cycle],
        target: Option<(u32, TargetSource)>,
        frame_hz: f64,
    ) -> Cadence {
        let mut hist = [0u32; 9];
        for c in cycles {
            hist[(c.frames.max(1) as usize - 1).min(8)] += 1;
        }
        let typical =
            hist.iter().enumerate().max_by_key(|(i, n)| (**n, usize::MAX - i)).map_or(1, |(i, _)| i as u32 + 1);
        let (target, target_source) = target.unwrap_or((typical, TargetSource::Typical));
        let late = cycles.iter().filter(|c| c.frames > target).count();
        let mut run = 0;
        let mut longest = 0;
        for c in cycles {
            if c.frames > target {
                run += 1;
                longest = longest.max(run);
            } else {
                run = 0;
            }
        }
        let n = cycles.len().max(1) as f64;
        let mean = cycles.iter().map(|c| c.period as f64).sum::<f64>() / n;
        let var = cycles.iter().map(|c| (c.period as f64 - mean).powi(2)).sum::<f64>() / n;
        let t_per_s = self.model.frame_tstates() as f64 * frame_hz;
        let mut frames: Vec<u32> = cycles.iter().map(|c| c.frames).collect();
        let on_time = 1.0 - late as f32 / n as f32;
        Cadence {
            kind,
            cycles: cycles.len(),
            seconds: (cycles.iter().map(|c| c.frames as f64).sum::<f64>() / frame_hz) as f32,
            hist,
            typical,
            target,
            target_source,
            slipped: late as f32 / n as f32,
            longest_slip: longest,
            jitter_ms: (var.sqrt() / t_per_s * 1000.0) as f32,
            worst1: quantile(&mut frames, 0.99),
            on_time,
            pass: on_time >= PASS_SHARE,
        }
    }

    fn budget(kind: CycleKind, cycles: &[Cycle], available: u32) -> Budget {
        let mut work: Vec<u32> = cycles.iter().map(|c| c.period.saturating_sub(c.wait)).collect();
        let total: u64 = cycles.iter().map(|c| c.period as u64).sum();
        let waits: u64 = cycles.iter().map(|c| c.wait as u64).sum();
        let avg = (work.iter().map(|w| *w as u64).sum::<u64>() / work.len().max(1) as u64) as u32;
        let worst = work.iter().copied().max().unwrap_or(0);
        Budget {
            kind,
            available,
            avg,
            worst,
            worst1: quantile(&mut work, 0.99),
            wait_share: if total > 0 { waits as f32 / total as f32 } else { 0.0 },
        }
    }

    fn routines(&self) -> Vec<RoutineRow> {
        let Some(tel) = &self.tel else { return Vec::new() };
        let frames: u32 = self.cont.iter().map(|b| b.frames).sum();
        if tel.routines.is_empty() || frames == 0 {
            return Vec::new();
        }
        let secs = frames as f32 / self.model.frame_hz() as f32;
        let window = frames as f32 * self.model.frame_tstates() as f32;
        let mut rows: Vec<RoutineRow> = tel
            .routines
            .iter()
            .filter_map(|r| {
                let mut c = zx::RoutineCost { min: u32::MAX, free_min: u32::MAX, ..Default::default() };
                for x in self.cont.iter().filter_map(|b| b.routines.get(&r.entry)) {
                    merge_cost(&mut c, x);
                }
                (c.calls > 0).then(|| RoutineRow {
                    routine: r.clone(),
                    calls: c.calls as u64,
                    calls_per_s: c.calls as f32 / secs,
                    min: c.free_min,
                    avg: (c.total - c.contention) as f32 / c.calls as f32,
                    max: c.free_max,
                    contention: c.contention as f32 / c.calls as f32,
                    share: c.total as f32 / window,
                })
            })
            .collect();
        rows.sort_by(|a, b| b.share.total_cmp(&a.share).then(a.routine.entry.cmp(&b.routine.entry)));
        rows
    }

    fn races(&self) -> Races {
        let mut r = Races::default();
        for f in self.recs.iter().filter(|f| f.recorded) {
            r.frames += 1;
            r.total += f.races as u64;
            if f.races > 0 {
                r.frames_with += 1;
                if f.races > r.worst {
                    (r.worst, r.worst_frame) = (f.races, f.frame);
                }
            }
        }
        if r.total > 0 {
            r.lines = vec![0; 192];
            for f in self.timeline.iter().rev().take(RACE_HEAT_FRAMES) {
                for (l, n) in r.lines.iter_mut().zip(&f.race_lines) {
                    *l += *n as u32;
                }
            }
        }
        r
    }

    fn contention(&self) -> Option<Contention> {
        let frames: u32 = self.cont.iter().map(|b| b.frames).sum();
        if frames == 0 {
            return None;
        }
        let total: u64 = self.cont.iter().map(|b| b.total).sum();
        let wait: u64 = self.cont.iter().map(|b| b.wait).sum();
        let mut code: std::collections::HashMap<u16, u64> = Default::default();
        let mut mem: std::collections::HashMap<(zx::AccessKind, u8, u16), u64> = Default::default();
        for b in &self.cont {
            for (k, v) in &b.code {
                *code.entry(*k).or_insert(0) += v;
            }
            for (k, v) in &b.mem {
                *mem.entry(*k).or_insert(0) += v;
            }
        }
        let in_mem: u64 = mem.values().sum();
        let mut code: Vec<(u16, u64)> = code.into_iter().collect();
        code.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        code.truncate(1024);
        let mut mem: Vec<(zx::AccessKind, u8, u16, u64)> = mem.into_iter().map(|((k, b, a), t)| (k, b, a, t)).collect();
        mem.sort_unstable_by(|a, b| b.3.cmp(&a.3).then((a.0, a.1, a.2).cmp(&(b.0, b.1, b.2))));
        mem.truncate(2048);
        Some(Contention { frames, total, code, mem, wait, other: total.saturating_sub(wait + in_mem) })
    }

    /// The numbers for the views.
    pub fn status(&self) -> PerfStatus {
        let model = self.model;
        let frame_hz = model.frame_hz();
        let frame_t = model.frame_tstates();
        let n = self.recs.len();
        let seconds = n as f32 / frame_hz as f32;
        let kit = self.stats_ok;
        let upd: Vec<u32> = self.recs.iter().filter_map(|r| r.updates).collect();
        let updates_per_s =
            (kit && !upd.is_empty()).then(|| upd.iter().sum::<u32>() as f32 / (upd.len() as f32 / frame_hz as f32));
        let flips: u32 = self.recs.iter().map(|r| r.flips).sum();
        let pictures_per_s = (flips > 0).then(|| flips as f32 / seconds.max(1e-6));
        let kit_overruns = kit.then(|| self.recs.iter().filter_map(|r| r.overruns).sum());
        let detected = !kit && self.probes_ok();

        // The cycles: updates (Kit, or a detected loop), pictures (flips),
        // frames (the cycles that ended in the statistics' frames).
        let (kind, cycles, target) = self.chosen();
        let updates_per_s = updates_per_s.or_else(|| {
            (detected && kind == CycleKind::Updates).then(|| cycles.len() as f32 / seconds.max(1e-6))
        });
        let (cadence, budget) = if cycles.is_empty() {
            (None, None)
        } else {
            let c = self.cadence(kind, &cycles, target, frame_hz);
            let b = Self::budget(kind, &cycles, c.target * frame_t);
            (Some(c), Some(b))
        };
        let mut worst: Vec<SlowCycle> = if kind == CycleKind::Frames {
            Vec::new()
        } else {
            let t = cadence.as_ref().map_or(1, |c| c.target);
            cycles.iter().map(|c| Self::slow_of(kind, c, t)).collect()
        };
        worst.sort_by(|a, b| b.work.cmp(&a.work).then(a.start.cmp(&b.start)));
        worst.truncate(5);

        let recorded: Vec<&FrameRec> = self.recs.iter().filter(|r| r.recorded).collect();
        let isr = (!recorded.is_empty()).then(|| {
            let starts: Vec<u32> = self.isr.iter().map(|r| r.start).collect();
            let k = starts.len().max(1) as f64;
            let mean = starts.iter().map(|&s| s as f64).sum::<f64>() / k;
            let sigma = (starts.iter().map(|&s| (s as f64 - mean).powi(2)).sum::<f64>() / k).sqrt();
            IsrHealth {
                count: self.isr.len() as u32,
                avg: (self.isr.iter().map(|r| r.len as u64).sum::<u64>() / self.isr.len().max(1) as u64) as u32,
                worst: self.isr.iter().map(|r| r.len).max().unwrap_or(0),
                start_min: starts.iter().copied().min().unwrap_or(0),
                start_max: starts.iter().copied().max().unwrap_or(0),
                start_sigma: sigma as f32,
                lost: recorded.iter().filter(|r| r.complete && r.ints == 0).count() as u32,
                lost_total: self.lost_total,
                double: recorded.iter().filter(|r| r.ints > 1).count() as u32,
            }
        });
        let tel = self.tel.as_ref();
        let stack = StackInfo {
            main_min: recorded.iter().filter_map(|r| r.main_sp_min).min(),
            main_min_ever: self.main_min_ever,
            stack: tel.and_then(|t| t.stack),
            isr_depth: recorded.iter().map(|r| r.isr_depth).max().unwrap_or(0),
            isr_depth_ever: self.isr_depth_ever,
            guard: tel.and_then(|t| t.guard),
        };
        let first = self.recs.front().map_or(0, |r| r.frame);
        // Tasks run while the Kit does: per second of those frames.
        let kit_frames = self.recs.iter().filter(|r| r.updates.is_some()).count();
        let task_seconds = if kit_frames > 0 { kit_frames as f32 / frame_hz as f32 } else { seconds };
        let mut tasks: Vec<TaskRow> = self
            .tasks
            .iter()
            .map(|(&routine, q)| {
                let costs: Vec<u32> = q.iter().filter(|(f, _)| *f >= first).map(|(_, c)| *c).collect();
                let entry = self.table.iter().find(|(r, _, _)| *r == routine);
                TaskRow {
                    routine,
                    runs: costs.len() as u32,
                    runs_per_s: costs.len() as f32 / task_seconds.max(1e-6),
                    avg: (costs.iter().map(|c| *c as u64).sum::<u64>() / costs.len().max(1) as u64) as u32,
                    worst: costs.iter().copied().max().unwrap_or(0),
                    overruns: entry.map(|e| e.1),
                    budget: entry.map(|e| e.2),
                }
            })
            .collect();
        for &(routine, over, budget) in &self.table {
            if !tasks.iter().any(|t| t.routine == routine) {
                tasks.push(TaskRow { routine, overruns: Some(over), budget: Some(budget), ..Default::default() });
            }
        }
        if !kit {
            tasks.clear();
        }
        PerfStatus {
            recording: self.recording,
            model,
            telemetry: kit,
            seconds,
            updates_per_s,
            pictures_per_s,
            rate: self.rate.filter(|_| kit),
            kit_overruns,
            cadence,
            budget,
            isr,
            stack,
            tasks,
            contention: self.contention(),
            races: self.races(),
            routines: self.routines(),
            probes: Probes {
                update_start: tel.and_then(|t| t.update_start),
                update_end: tel.and_then(|t| t.update_end),
                task_call: tel.and_then(|t| t.task_call),
            },
            frames: self.timeline.iter().cloned().collect(),
            slow: self.slow.iter().rev().copied().collect(),
            worst,
            detected,
            lab: None,
        }
    }
}

/// "12,345" (thousands separated).
pub fn thousands(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The three summary lines (Machine, Game, Budget); `compact` for the
/// play-mode overlay. `speed_pct` is the emulation's speed.
pub fn summary(p: &PerfStatus, speed_pct: f32, compact: bool) -> [String; 3] {
    let hz = p.model.frame_hz();
    let machine = if compact {
        format!("machine {:.2} of {hz:.2} Hz · {speed_pct:.0} %", hz * speed_pct as f64 / 100.0)
    } else {
        format!(
            "Machine  {:.2} refreshes/s of the {}'s {hz:.2} Hz · {speed_pct:.1} % of real speed",
            hz * speed_pct as f64 / 100.0,
            p.model.name()
        )
    };
    let cad = p.cadence.as_ref().filter(|c| c.kind != CycleKind::Frames).map(|c| {
        let every = if c.typical == 1 { "every frame".to_string() } else { format!("every {} frames", c.typical) };
        let worse = c.hist.iter().enumerate().skip(c.target as usize).rfind(|(_, n)| **n > 0).map(|(i, _)| i + 1);
        match worse {
            Some(w) if c.slipped > 0.0 => {
                format!(
                    "{every}, late in {:.1} % (up to {w}{} frames)",
                    c.slipped * 100.0,
                    if w == 9 { "+" } else { "" }
                )
            }
            _ => every,
        }
    });
    let game = if compact {
        let cad = p.cadence.as_ref().filter(|c| c.kind != CycleKind::Frames).map(|c| {
            let late = if c.slipped > 0.0 { format!(", {:.0} % late", c.slipped * 100.0) } else { String::new() };
            format!(" · {} fr{late}", c.typical)
        });
        format!(
            "game    {} · {}{}",
            p.updates_per_s.map_or("– upd/s".into(), |v| format!("{v:.1} upd/s")),
            p.pictures_per_s.map_or("– pic/s".into(), |v| format!("{v:.1} pic/s")),
            cad.unwrap_or_default()
        )
    } else if p.updates_per_s.is_none() && p.pictures_per_s.is_none() {
        "Game     not instrumented (no Kit telemetry, no screen flips): the budget is per frame".into()
    } else {
        let updates = p.updates_per_s.map_or("updates: – (no Kit telemetry)".into(), |v| format!("{v:.1} updates/s"));
        let pictures =
            p.pictures_per_s.map_or("pictures: – (no screen flips)".into(), |v| format!("{v:.1} pictures/s"));
        let mut s = format!("Game     {updates} · {pictures}");
        if let (Some(c), Some(k)) = (cad, p.cadence.as_ref()) {
            s.push_str(&format!(" · {}s {c}", k.kind.noun()));
        }
        s
    };
    let budget = match &p.budget {
        Some(b) if b.available > 0 => {
            let pct = |v: u32| v as f32 * 100.0 / b.available as f32;
            if compact {
                format!(
                    "budget  {:.0} % avg, {:.0} % p99, {:.0} % max · wait {:.0} %",
                    pct(b.avg),
                    pct(b.worst1),
                    pct(b.worst),
                    b.wait_share * 100.0
                )
            } else {
                format!(
                    "Budget   work {:.0} % of the {} T per {} · worst 1 % {:.0} % · worst {:.0} % · waits {:.0} % of the time",
                    pct(b.avg),
                    thousands(b.available as u64),
                    b.kind.noun(),
                    pct(b.worst1),
                    pct(b.worst),
                    b.wait_share * 100.0
                )
            }
        }
        _ if !p.recording => {
            if compact {
                "budget  – (not recording)".into()
            } else {
                "Budget   – (not recording: turbo, RZX playback or paused)".into()
            }
        }
        _ => {
            if compact {
                "budget  –".into()
            } else {
                "Budget   –".into()
            }
        }
    };
    [machine, game, budget]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(n: u64, events: Vec<zx::PerfEvent>, halted: u32) -> PerfFrame {
        PerfFrame {
            frame: n,
            total: 69_888,
            busy: 69_888 - halted,
            halted,
            ints: 1,
            complete: true,
            bins: vec![zx::PerfBin { halted: (halted / 2185).min(32) as u8, ..Default::default() }; 2185],
            events,
            ..Default::default()
        }
    }

    fn probe(t: u32, a: u16) -> zx::PerfEvent {
        zx::PerfEvent { t, kind: PerfKind::Probe, a, b: 0, sp: 0 }
    }

    /// Updates every 3 frames, every fourth slipping to 4: the cadence, the
    /// target from the frame module's rate, the work and waits.
    #[test]
    fn cadence_and_budget_from_update_probes() {
        let tel = Telemetry { update_end: Some(0x9000), update_start: Some(0x9010), ..Default::default() };
        let mut t = PerfTracker::new();
        t.set_telemetry(Some(tel));
        t.model = zx::Model::Spectrum48k;
        let mut next = 0u64;
        let mut k = 0;
        for f in 0..400u64 {
            let mut ev = Vec::new();
            if f == next {
                // The wait ends at T 100; the work ends at T 50,000 of the
                // update's last frame (the frame before the next one).
                ev.push(probe(100, 0x9010));
                k += 1;
                next = f + if k % 4 == 0 { 4 } else { 3 };
            }
            if f + 1 == next {
                ev.push(probe(50_000, 0x9000));
            }
            t.frame(frame(f, ev, 0));
        }
        t.rate = Some(3);
        t.stats_ok = true;
        let s = t.status();
        let c = s.cadence.unwrap();
        assert_eq!(c.kind, CycleKind::Updates);
        assert_eq!((c.typical, c.target, c.target_source), (3, 3, TargetSource::FrameModule));
        assert_eq!(c.hist[2] + c.hist[3], c.cycles as u32);
        assert!(c.hist[3] * 4 >= c.cycles as u32 - 4 && c.hist[3] * 4 <= c.cycles as u32 + 4);
        assert!((c.slipped - 0.25).abs() < 0.02, "{}", c.slipped);
        assert_eq!(c.longest_slip, 1);
        assert_eq!(c.worst1, 4);
        assert!(!c.pass);
        let b = s.budget.unwrap();
        assert_eq!(b.available, 3 * 69_888);
        // Work: from T 100 of the first frame to T 50,000 of the last.
        let three = 2 * 69_888 + 50_000 - 100;
        let four = 3 * 69_888 + 50_000 - 100;
        assert_eq!(b.worst, four);
        let (n3, n4) = (c.hist[2] as u64, c.hist[3] as u64);
        assert_eq!(b.avg as u64, (n3 * three as u64 + n4 * four as u64) / (n3 + n4));
        // Waits: from T 50,000 of the last frame to T 100 of the next.
        let wait = (69_888 - 50_000 + 100) as f32 * (n3 + n4) as f32 / ((3 * n3 + 4 * n4) * 69_888) as f32;
        assert!((b.wait_share - wait).abs() < 0.001, "{} {wait}", b.wait_share);
    }

    /// Flips (no Kit): pictures, with HALT as the wait.
    #[test]
    fn pictures_from_flips() {
        let mut t = PerfTracker::new();
        t.model = zx::Model::Spectrum128k;
        for f in 0..100u64 {
            let ev = if f % 2 == 0 {
                vec![zx::PerfEvent { t: 500, kind: PerfKind::Flip, a: 1, b: 0, sp: 0 }]
            } else {
                vec![]
            };
            t.frame(frame(f, ev, 32_000));
        }
        let s = t.status();
        let c = s.cadence.unwrap();
        assert_eq!((c.kind, c.typical, c.target, c.slipped), (CycleKind::Pictures, 2, 2, 0.0));
        assert!(c.pass);
        let b = s.budget.unwrap();
        assert!((b.wait_share - 32_000.0 / 69_888.0).abs() < 0.02, "{}", b.wait_share);
    }

    /// `;@ cost` clauses, fixed and per item.
    #[test]
    fn cost_clauses() {
        assert_eq!(parse_cost("page_c000(A=bank:u8) clobbers AF cost 55..175 stack 2"), Some((55, 175, None)));
        assert_eq!(parse_cost("page_out() clobbers AF cost 126 stack 2"), Some((126, 126, None)));
        assert_eq!(parse_cost("mx_cos(A=angle:u8) -> A=cosine:i8 clobbers F HL cost 35 pure"), Some((35, 35, None)));
        assert_eq!(
            parse_cost(
                "gx_line(HL=p0:u16, DE=p1:u16) clobbers AF BC DE HL cost 250..400 + 74..110 per pixel stack 4 requires y0 < 192"
            ),
            Some((250, 400, Some("+ 74..110 per pixel".into())))
        );
        assert_eq!(parse_cost("x() clobbers AF stack 2"), None);
    }

    /// Beam races: counted over the statistics' frames, by line over the
    /// overlay's.
    #[test]
    fn races_counted() {
        let mut t = PerfTracker::new();
        t.model = zx::Model::Spectrum48k;
        assert_eq!(t.status().races, Races::default());
        for f in 0..100u64 {
            let mut pf = frame(f, vec![], 0);
            if f % 4 == 0 {
                pf.race_lines = vec![0; 192];
                pf.race_lines[100] = 3;
                pf.race_lines[101] = f as u16 / 10;
                pf.races = 3 + f as u32 / 10;
            }
            t.frame(pf);
        }
        let r = t.status().races;
        // (12 first in frame 92; 96 ties.)
        assert_eq!((r.frames, r.frames_with, r.worst, r.worst_frame), (100, 25, 12, 92));
        assert_eq!(r.total, (0..100).step_by(4).map(|f| 3 + f / 10).sum::<u64>());
        // The last 50 frames, 50-99: races in 52, 56 .. 96.
        assert_eq!(r.lines[100], 12 * 3);
        assert_eq!(r.lines[101], (52..100).step_by(4).map(|f| f / 10).sum::<u32>());
        assert_eq!(r.lines.iter().filter(|n| **n > 0).count(), 2);
    }

    /// Tasks: costs between the scheduler's CALL and its return.
    #[test]
    fn task_costs() {
        let tel = Telemetry { task_call: Some(0xA000), ..Default::default() };
        let mut t = PerfTracker::new();
        t.set_telemetry(Some(tel));
        t.model = zx::Model::Spectrum48k;
        for f in 0..10u64 {
            let call = zx::PerfEvent { t: 1000, kind: PerfKind::Probe, a: 0xA000, b: 0xB000, sp: 0 };
            t.frame(frame(f, vec![call, probe(1000 + 17 + 300 + f as u32, 0xA003)], 0));
        }
        // Not without the build's telemetry in memory.
        assert!(t.status().tasks.is_empty());
        t.stats_ok = true;
        let s = t.status();
        assert_eq!(s.tasks.len(), 1);
        let r = &s.tasks[0];
        assert_eq!((r.routine, r.runs, r.worst), (0xB000, 10, 309));
    }

    /// The scheduler-driving main programs of the Kit's C and BASIC tests
    /// (crates/ferrite-games/tests/kit_c.rs, kit_basic.rs), shortened.
    const MAIN_C: &str = "#include <stdint.h>\n#include \"kit.h\"\nstatic void fast(uint8_t e) { (void)e; }\n\
        int main(void)\n{\n    kit_init();\n    kit_fr_init(2);\n    kit_fr_tasks_init();\n    kit_fr_task_add(fast, 1, 0);\n\
        for (;;)\n        kit_fr_tasks(kit_fr_update(2));\n}\n";
    const MAIN_BAS: &str = "#include \"kit.bas\"\nSUB fast(elapsed AS UByte)\nEND SUB\nkit_init()\nkit_fr_init(2)\n\
        kit_fr_tasks_init()\nDIM t AS UInteger\nt = kit_fr_task_add(@fast, 1, 0)\nDO\n    kit_fr_tasks(kit_fr_update(2))\nLOOP\n";

    /// A Kit project built with the scheduler: asm (Gauges), C, BASIC.
    fn kit_build(lang: &str) -> zxc::Build {
        kit_project(lang).build
    }

    /// The same, built whole (its tape too).
    fn kit_project(lang: &str) -> zxc::project::ProjectBuild {
        use ferrite_games::{demo, gauges};
        let (mut p, file, main) = match lang {
            "asm" => (gauges::project(), "", ""),
            "c" => (demo::project_c(), "main.c", MAIN_C),
            _ => (demo::project_bas(), "main.bas", MAIN_BAS),
        };
        let mut m = p.manifest().unwrap();
        if !main.is_empty() {
            m.sources.clear();
            let k = m.kit.as_mut().unwrap();
            k.modules = Some(vec!["sched".into()]);
            k.config.clear();
            p.generated.insert(file.into(), main.as_bytes().to_vec());
        }
        p.build(&m).unwrap_or_else(|e| panic!("{lang}: {e}"))
    }

    /// The studio finds the Kit's telemetry through the symbols and the
    /// `.fdbg` in asm, C and BASIC projects: `fr_stats` (version 1, its
    /// pointers to the frame module's counters), the probes, the task
    /// table's layout.
    #[test]
    fn telemetry_in_asm_c_and_basic_kit_builds() {
        for lang in ["asm", "c", "bas"] {
            let b = kit_build(lang);
            let sym = |n: &str| b.symbol(n);
            let t = Telemetry::resolve(&sym, Some(&b.debug)).unwrap_or_else(|| panic!("{lang}: no telemetry"));
            let (at, layout) = t.stats.unwrap_or_else(|| panic!("{lang}: no fr_stats"));
            assert_eq!(layout, StatsLayout::default(), "{lang}: the .fdbg's fr_telemetry");
            let (size, count, fields) =
                record_of(&b.debug, "fr_stats").unwrap_or_else(|| panic!("{lang}: fr_stats not in the .fdbg"));
            assert_eq!((size, count, fields.len()), (11, 1, 6), "{lang}: {fields:?}");
            let (size, count, _) =
                record_of(&b.debug, "FR_TASK_TAB").unwrap_or_else(|| panic!("{lang}: FR_TASK_TAB not in the .fdbg"));
            assert_eq!((size, count), (10, 8), "{lang}");
            let mem = |a: u16| {
                b.image()
                    .iter()
                    .find_map(|(s, d)| d.get(a.wrapping_sub(*s) as usize).copied().filter(|_| a >= *s))
                    .unwrap()
            };
            let word = |a: u16| mem(a) as u16 | (mem(a + 1) as u16) << 8;
            assert_eq!(mem(at), 1, "{lang}: version");
            for (off, name) in [(1, "fr_updates"), (3, "frames"), (5, "overruns"), (7, "fr_rate"), (9, "fr_spare")] {
                assert_eq!(Some(word(at + off)), sym(name), "{lang}: fr_stats +{off} -> {name}");
            }
            assert!(t.update_end.is_some() && t.update_start.is_some() && t.task_call.is_some(), "{lang}: {t:?}");
            let tasks = t.tasks.unwrap_or_else(|| panic!("{lang}: no task table"));
            assert_eq!(
                (tasks.stride, tasks.count, tasks.routine, tasks.flags, tasks.overruns, tasks.budget),
                (10, 8, 0, Some(4), Some(6), Some(8)),
                "{lang}: the .fdbg's FR_TASK_TAB"
            );
            assert_eq!(t.guard.is_some(), lang == "asm", "{lang}: GX_GUARD (Gauges draws with pixel.asm)");
            let probes = t.config().probes;
            assert_eq!(probes.len(), 4);
        }
    }

    /// Gauges on the 48K, recorded and tracked: an update every frame, the
    /// work and the tasks' costs as tests/gauges.rs measures them with
    /// breakpoints, no task overruns, its interrupt within GX_GUARD.
    #[test]
    fn gauges_tracked() {
        let b = kit_build("asm");
        let tel = Telemetry::resolve(&|n| b.symbol(n), Some(&b.debug)).unwrap();
        let out = {
            let p = ferrite_games::gauges::project();
            let m = p.manifest().unwrap();
            p.build(&m).unwrap().output
        };
        let mut m = zx::Machine::new(zx::Model::Spectrum48k);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file("gauges.tap", out.file("gauges.tap").unwrap()).unwrap();
        let mut t = PerfTracker::new();
        t.set_telemetry(Some(tel));
        m.set_perf(Some(t.config()));
        for _ in 0..900 {
            m.run_frame();
            t.after_frame(&mut m);
        }
        let s = t.status();
        assert!(s.telemetry && s.recording);
        assert_eq!(s.rate, Some(1));
        let ups = s.updates_per_s.unwrap();
        assert!((ups - 50.08).abs() < 0.2, "{ups} updates/s");
        assert_eq!(s.pictures_per_s, None, "no flips on the 48K");
        let c = s.cadence.unwrap();
        assert_eq!(
            (c.kind, c.typical, c.target, c.target_source),
            (CycleKind::Updates, 1, 1, TargetSource::FrameModule)
        );
        assert!(c.pass && c.slipped == 0.0 && c.longest_slip == 0, "{c:?}");
        let bu = s.budget.unwrap();
        assert_eq!(bu.available, 69_888);
        // tests/gauges.rs: the main loop 28,276 T average, 44,767 worst
        // (from its own probes; these include the interrupt routine).
        assert!((26_000..31_000).contains(&bu.avg), "{bu:?}");
        assert!((42_000..49_000).contains(&bu.worst), "{bu:?}");
        let isr = s.isr.unwrap();
        assert!(isr.avg > 100 && isr.worst < 3000 && isr.lost == 0 && isr.double == 0, "{isr:?}");
        assert!(s.stack.isr_depth <= s.stack.guard.unwrap(), "{:?}", s.stack);
        let (lo, hi) = s.stack.stack.unwrap();
        let sp = s.stack.main_min.unwrap();
        assert!(sp >= lo && sp < hi, "{:?}", s.stack);
        let name = |a: u16| {
            ["horizon", "dial_speed", "dial_alt", "dial_vs", "dial_head", "clock"]
                .into_iter()
                .find(|n| b.symbol(n) == Some(a))
                .unwrap_or("?")
        };
        let rows: Vec<(&str, u32, u32)> =
            s.tasks.iter().map(|r| (name(r.routine), r.runs_per_s.round() as u32, r.avg)).collect();
        assert_eq!(rows.len(), 6, "{rows:?}");
        for (n, per_s, avg) in &rows {
            // Periods 1, 4 and 25 (main.asm); horizon ~17,000 T a run.
            let want = match *n {
                "horizon" => 50,
                "clock" => 2,
                _ => 13,
            };
            assert!(per_s.abs_diff(want) <= 1, "{n}: {per_s} runs/s ({rows:?})");
            if *n == "horizon" {
                assert!((15_000..19_000).contains(avg), "{rows:?}");
            }
        }
        assert!(s.tasks.iter().all(|r| r.overruns == Some(0)), "{:?}", s.tasks);
        assert!(!s.frames.is_empty() && s.frames.len() <= TIMELINE_FRAMES);
    }

    fn fnv(d: &[u8]) -> u64 {
        d.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
    }

    /// Per-frame hashes of the machine's state and picture over `frames`,
    /// keys pressed in turn (as `ferrite-compat hashes`); with `tel`, the
    /// performance view records (its probes) and tracks, switched off and
    /// on again on the way.
    fn run_hashes(
        model: zx::Model,
        name: &str,
        data: &[u8],
        frames: u64,
        tel: Option<&Telemetry>,
    ) -> (Vec<(u64, u64)>, PerfStatus) {
        let mut m = zx::Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file(name, data).unwrap();
        let keys = [zx::Key::Space, zx::Key::Enter, zx::Key::N0, zx::Key::N1, zx::Key::Q, zx::Key::P];
        let mut t = PerfTracker::new();
        t.set_telemetry(tel.cloned());
        let mut out = Vec::new();
        for f in 0..frames {
            if tel.is_some() {
                let on = !(700..800).contains(&f);
                m.set_perf(on.then(|| t.config()));
            }
            if f >= 300 && f % 150 == 0 {
                m.key(keys[(f / 150) as usize % keys.len()], true);
            }
            if f >= 300 && f % 150 == 6 {
                m.release_all_keys();
            }
            m.run_frame();
            if tel.is_some() {
                t.after_frame(&mut m);
                if f % 50 == 0 {
                    let _ = t.status();
                }
            }
            let fb: Vec<u8> = m.framebuffer().iter().flat_map(|p| p.to_le_bytes()).collect();
            out.push((fnv(&m.save_state()), fnv(&fb)));
        }
        (out, t.status())
    }

    /// Recording never changes emulation: Kit programs (with the Kit's
    /// probes: updates, tasks) and Glimmerwood, 48K and 128K, the same
    /// state and picture every frame with the performance view on and off.
    #[test]
    fn recording_kit_programs_does_not_change_emulation() {
        use ferrite_games::{gauges, vector};
        let of = |b: zxc::project::ProjectBuild| {
            let tap = b.output.files.iter().find(|f| f.name.ends_with(".tap")).unwrap().data.clone();
            let tel = Telemetry::resolve(&|n| b.build.symbol(n), Some(&b.build.debug)).unwrap_or_default();
            (tap, tel)
        };
        let tape = |p: ferrite_games::project::Project| of(p.build(&p.manifest().unwrap()).unwrap());
        let progs = [
            ("gauges 48K", zx::Model::Spectrum48k, tape(gauges::project())),
            ("gauges 128K", zx::Model::Spectrum128k, tape(gauges::project())),
            ("vector 128K", zx::Model::Spectrum128k, tape(vector::project_128())),
            ("vector 48K", zx::Model::Spectrum48k, tape(vector::project())),
            ("Kit C, scheduler", zx::Model::Spectrum48k, of(kit_project("c"))),
            ("Kit BASIC, scheduler", zx::Model::Spectrum128k, of(kit_project("bas"))),
        ];
        for (what, model, (data, tel)) in &progs {
            let (off, _) = run_hashes(*model, "game.tap", data, 1500, None);
            let (on, s) = run_hashes(*model, "game.tap", data, 1500, Some(tel));
            let diff = off.iter().zip(&on).position(|(a, b)| a != b);
            assert_eq!(diff, None, "{what}: recording changed frame {diff:?}");
            // It did record, and found the Kit's telemetry.
            assert!(s.recording && s.telemetry && s.updates_per_s.is_some() && !s.frames.is_empty(), "{what}");
            eprintln!("{what}:\n  {}", summary(&s, 100.0, false).join("\n  "));
            // Contention: every wait state to an instruction; the memory's
            // share at most all of it.
            let c = s.contention.as_ref().unwrap();
            let code: u64 = c.code.iter().map(|x| x.1).sum();
            assert!(code + c.wait <= c.total && c.other + c.wait <= c.total, "{what}: {c:?}");
            let top = c.mem.first().map(|m| format!("{:?} ${:04X} bank {} {} T", m.0, m.2, m.1, m.3));
            eprintln!(
                "  contention {} T a frame, {} waiting, top memory: {top:?}",
                c.per_frame(),
                c.wait / c.frames as u64
            );
            eprintln!(
                "  beam races: {} in {} of {} frames, worst {}",
                s.races.total, s.races.frames_with, s.races.frames, s.races.worst
            );
            // The Kit's `;@ cost` contracts hold, contention left out (the
            // C and BASIC programs call none of them).
            assert!(
                what.starts_with("Kit") || *what == "Glimmerwood" || !s.routines.is_empty(),
                "{what}: no routines timed"
            );
            let wrong: Vec<String> = s
                .routines
                .iter()
                .filter(|r| r.over() || r.under())
                .map(|r| format!("{} {}..{}", r.routine.name, r.min, r.max))
                .collect();
            assert!(wrong.is_empty(), "{what}: outside their ;@ cost: {wrong:?}");
            for r in s.routines.iter().take(3) {
                let c = &r.routine;
                eprintln!(
                    "  routine {} {:.1}/s {}..{} avg {:.0} (+{:.0} contention) declared {}..{} {:?}{}",
                    c.name,
                    r.calls_per_s,
                    r.min,
                    r.max,
                    r.avg,
                    r.contention,
                    c.min,
                    c.max,
                    c.per,
                    if r.over() {
                        " OVER"
                    } else if r.under() {
                        " UNDER"
                    } else {
                        ""
                    }
                );
            }
            if *what == "vector 128K" || *what == "gauges 128K" {
                assert!(s.pictures_per_s.is_some(), "{what}: double buffered, its flips counted");
            }
        }
        let tel = Telemetry::default();
        let (off, _) = run_hashes(crate::demo::MODEL, crate::demo::NAME, crate::demo::TAPE, 2500, None);
        let (on, s) = run_hashes(crate::demo::MODEL, crate::demo::NAME, crate::demo::TAPE, 2500, Some(&tel));
        let diff = off.iter().zip(&on).position(|(a, b)| a != b);
        assert_eq!(diff, None, "Glimmerwood: recording changed frame {diff:?}");
        assert!(s.recording && !s.telemetry && s.cadence.is_some());
        eprintln!("Glimmerwood:\n  {}", summary(&s, 100.0, false).join("\n  "));
    }

    #[test]
    fn numbers() {
        assert_eq!(thousands(212_724), "212,724");
        assert_eq!(thousands(999), "999");
        let mut v = vec![5, 1, 4, 2, 3];
        assert_eq!(quantile(&mut v, 0.99), 5);
    }
}
