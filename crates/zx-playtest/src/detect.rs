//! The detectors: each frame of a run they look at the machine, its
//! performance record (`zx::PerfFrame`: halted time, the main stack's
//! lowest SP, interrupts, paging, beam races), its access map (what was
//! read, written and executed) and the screen, and note findings with
//! the frame, an address or PC and the evidence.

use std::collections::{HashMap, HashSet};

use zx::{Machine, Model, PerfFrame, PerfKind};

use crate::target::{Kit, Target};

/// What a finding is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Crash,
    Reset,
    Basic,
    Hang,
    NeedsKey,
    DiHalt,
    ScreenExec,
    CodeWrite,
    CodeRange,
    StackFloor,
    StackLeak,
    Overrun,
    TaskOverrun,
    LateFrame,
    BeamRace,
    Clash,
    UnreachedRoom,
    UninitRead,
}

/// How bad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn word(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Severity::Error => "✖",
            Severity::Warning => "⚠",
            Severity::Info => "ℹ",
        }
    }
}

impl Kind {
    pub const ALL: [Kind; 18] = [
        Kind::Crash,
        Kind::Reset,
        Kind::Basic,
        Kind::Hang,
        Kind::NeedsKey,
        Kind::DiHalt,
        Kind::ScreenExec,
        Kind::CodeWrite,
        Kind::CodeRange,
        Kind::StackFloor,
        Kind::StackLeak,
        Kind::Overrun,
        Kind::TaskOverrun,
        Kind::LateFrame,
        Kind::BeamRace,
        Kind::Clash,
        Kind::UnreachedRoom,
        Kind::UninitRead,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Crash => "crash",
            Kind::Reset => "reset",
            Kind::Basic => "basic",
            Kind::Hang => "hang",
            Kind::NeedsKey => "needs-key",
            Kind::DiHalt => "di-halt",
            Kind::ScreenExec => "screen-exec",
            Kind::CodeWrite => "code-write",
            Kind::CodeRange => "code-range",
            Kind::StackFloor => "stack-floor",
            Kind::StackLeak => "stack-leak",
            Kind::Overrun => "overrun",
            Kind::TaskOverrun => "task-overrun",
            Kind::LateFrame => "late-frame",
            Kind::BeamRace => "beam-race",
            Kind::Clash => "clash",
            Kind::UnreachedRoom => "unreached-room",
            Kind::UninitRead => "uninit-read",
        }
    }

    pub fn from_id(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == s)
    }

    /// For people.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Crash => "Crash",
            Kind::Reset => "Reset",
            Kind::Basic => "Dropped to BASIC",
            Kind::Hang => "Hang",
            Kind::NeedsKey => "Stuck at a \"stop the tape\" prompt",
            Kind::DiHalt => "HALT with interrupts off",
            Kind::ScreenExec => "Code ran in screen memory",
            Kind::CodeWrite => "Write into code",
            Kind::CodeRange => "Write into the code range",
            Kind::StackFloor => "Stack reached its floor",
            Kind::StackLeak => "Stack keeps growing",
            Kind::Overrun => "Frame overrun",
            Kind::TaskOverrun => "Task overrun",
            Kind::LateFrame => "Late frame",
            Kind::BeamRace => "Beam race",
            Kind::Clash => "Clash hotspot",
            Kind::UnreachedRoom => "Room never reached",
            Kind::UninitRead => "Read of uninitialised memory",
        }
    }

    pub fn severity(self) -> Severity {
        match self {
            Kind::Crash | Kind::Reset | Kind::Basic | Kind::Hang | Kind::NeedsKey | Kind::DiHalt | Kind::ScreenExec => Severity::Error,
            Kind::CodeWrite | Kind::CodeRange | Kind::StackFloor | Kind::StackLeak => Severity::Error,
            Kind::Overrun | Kind::TaskOverrun | Kind::BeamRace | Kind::UnreachedRoom => Severity::Warning,
            Kind::LateFrame | Kind::Clash | Kind::UninitRead => Severity::Info,
        }
    }
}

/// One finding of a run: the first time it happened, how often.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: Kind,
    /// What it is about, within its kind ("$8123 move+4", "cell 12,7",
    /// "cellar"): findings with the same kind and key are one group.
    pub key: String,
    /// The first time (frames since the run began).
    pub frame: u64,
    /// Times seen in the run.
    pub count: u64,
    pub pc: Option<u16>,
    pub addr: Option<u16>,
    pub evidence: String,
    /// A write into code that the program means (an instruction stores
    /// to that address by name: self-modifying code).
    pub deliberate: bool,
    /// The frame it was noted in (a write into code is noted when the
    /// code runs again; some findings at the end of the run).
    pub noted: u64,
}

/// Distinct keys of one kind kept per run.
const MAX_KEYS: usize = 24;
/// Frames before a new screen counts as seen (it must hold still).
const STABLE: u32 = 10;
/// Frames of play before the stack window is learned (games without
/// symbols).
const LEARN_STACK: u64 = 100;
/// Frames per stack-trend window.
const TREND: u64 = 250;

/// The screen's 768 cells: per cell, the bitmap offsets of its 8 lines.
fn cell_offset(col: usize, row: usize, line: usize) -> usize {
    ((row & 0x18) << 8) | (line << 8) | ((row & 7) << 5) | col
}

fn bit(v: &[u64], i: usize) -> bool {
    v.get(i >> 6).is_some_and(|w| w >> (i & 63) & 1 != 0)
}

fn set(v: &mut [u64], i: usize) {
    if let Some(w) = v.get_mut(i >> 6) {
        *w |= 1 << (i & 63);
    }
}

/// Physical memory tracked (bits): covers the 128K's banks.
const PHYS_BITS: usize = 1 << 20;

/// A room visit: (room, first frame, last frame).
pub type Visit = (usize, u64, u64);

pub struct Detectors<'a> {
    t: &'a Target,
    pub model: Model,
    hz: f64,
    kit: Option<Kit>,
    pub findings: Vec<Finding>,
    index: HashMap<(Kind, String), usize>,
    keys_per_kind: HashMap<Kind, usize>,
    // Overruns.
    last_overruns: Option<u16>,
    last_task_over: Vec<u8>,
    pub overruns: u64,
    pub updates_start: Option<u16>,
    pub updates_end: Option<u16>,
    halted_frames: u64,
    perf_frames: u64,
    no_halt: Vec<(u64, u32)>,
    // Stack.
    pub stack: Option<(u16, u16)>,
    floor: Option<u16>,
    learned: bool,
    int_sps: Vec<u16>,
    pub max_depth: u16,
    pub max_depth_frame: u64,
    trend: Vec<u16>,
    trend_min: Option<u16>,
    // Code.
    exec: Vec<u64>,
    /// Code (an executed opcode's physical address) written since it last
    /// ran: (frame, the CPU address written).
    written_after: HashMap<u32, (u64, u16)>,
    /// Addresses that instructions which ran store to by name (`LD
    /// (nn),A`, `LD (nn),HL`...): writes there into code are meant.
    smc_targets: HashSet<u16>,
    bases: [Option<u32>; 4],
    // Uninitialised reads.
    init: Option<Vec<u64>>,
    // Screen.
    prev: Vec<u8>,
    /// Frames where most of the screen changed (a new room or scene):
    /// long frames and torn writes there are expected.
    scenes: Vec<u64>,
    last_scene: Option<u64>,
    pub heat: Vec<u32>,
    pub heat_first: Vec<u64>,
    pub clash_frames: u64,
    screen_id: u64,
    screen_stable: u32,
    seen: HashSet<u64>,
    pub new_screens: u32,
    // Races.
    flips: u32,
    double_buffer_seen: bool,
    pub races: u64,
    // Rooms.
    pub rooms: Vec<u64>,
    pub visits: Vec<Visit>,
    pub room: Option<usize>,
    // DI + HALT.
    di_halt_seen: bool,
    /// A stack window learned: the run loop reconfigures the perf record.
    pub want_perf: Option<zx::PerfConfig>,
    /// The frame being looked at (u64::MAX at the end of the run).
    now: u64,
    /// Overruns seen: (frame, how many, busy T, frame T, where), sorted
    /// out at the end (which loop, and whether a new screen was made).
    overrun_log: Vec<(u64, u64, u32, u32, String)>,
    /// The places that call the Kit's frame wait (`frame_sync`,
    /// `fr_update`): (call site, the routine it is in).
    wait_sites: Vec<(u16, String)>,
    /// Kit scenes: the current scene's record (`scn_cur`).
    scene_cur: Option<u16>,
    /// The Kit's scene transitions (the wipe and the fade draw on the
    /// shown screen on purpose): their code's labels.
    transitions: Vec<u16>,
    /// Kit scenes: updates since the scene started (0: its init runs,
    /// drawing the new screen where it is shown).
    scene_ticks: Option<u16>,
    /// Beam races per key: the loop they were in; and per loop, the
    /// frames it ran and the frames it flipped the screens in. A loop that
    /// does not flip (more than now and then, at a switch from another)
    /// draws on the shown screen by design (a menu, a title): its races
    /// are not reported.
    race_loops: HashMap<String, String>,
    flips_by_loop: HashMap<String, (u64, u64)>,
    /// The frame wait (an index in `wait_sites`) in progress at the end
    /// of the last frame.
    wait_prev: Option<usize>,
    /// Beam races in frames that no frame wait ended yet: (frame, races,
    /// their lines); they belong to the loop whose wait comes next.
    pending_races: Vec<(u64, u32, Vec<u16>)>,
    /// Beam races per character row, per key.
    race_rows: HashMap<String, [u64; 24]>,
}

impl<'a> Detectors<'a> {
    pub fn new(t: &'a Target, m: &Machine, kit: Option<Kit>, init: Option<Vec<u64>>) -> Detectors<'a> {
        let model = m.model();
        let stack = t.stack;
        let floor = t.stack_floor.or(stack.map(|(lo, _)| lo.saturating_add(8)));
        let n_rooms = t.world.as_ref().map_or(0, |w| w.len());
        let tasks = kit.and_then(|k| k.tasks).map_or(0, |(_, n, _)| n as usize);
        Detectors {
            t,
            model,
            hz: model.frame_hz(),
            kit,
            findings: Vec::new(),
            index: HashMap::new(),
            keys_per_kind: HashMap::new(),
            last_overruns: None,
            last_task_over: vec![0; tasks],
            overruns: 0,
            updates_start: None,
            updates_end: None,
            halted_frames: 0,
            perf_frames: 0,
            no_halt: Vec::new(),
            stack,
            floor,
            learned: false,
            int_sps: Vec::new(),
            max_depth: 0,
            max_depth_frame: 0,
            trend: Vec::new(),
            trend_min: None,
            exec: vec![0; PHYS_BITS / 64],
            written_after: HashMap::new(),
            smc_targets: HashSet::new(),
            bases: [None; 4],
            init,
            prev: m.save_screen(),
            scenes: Vec::new(),
            last_scene: None,
            heat: vec![0; 768],
            heat_first: vec![0; 768],
            clash_frames: 0,
            screen_id: 0,
            screen_stable: 0,
            seen: HashSet::new(),
            new_screens: 0,
            flips: m.flip_count(),
            double_buffer_seen: false,
            races: 0,
            rooms: vec![0; n_rooms],
            visits: Vec::new(),
            room: None,
            di_halt_seen: false,
            want_perf: None,
            now: 0,
            overrun_log: Vec::new(),
            race_rows: HashMap::new(),
            wait_sites: wait_sites(t),
            scene_cur: t.sym("scn_cur"),
            transitions: t
                .symbols
                .iter()
                .filter(|(n, _)| ["scn_wipe", "scn2_wipe", "scn_fade", "scn2_fade"].iter().any(|p| n.starts_with(p)))
                .map(|(_, a)| *a)
                .collect(),
            scene_ticks: t.sym("scn_ticks"),
            race_loops: HashMap::new(),
            flips_by_loop: HashMap::new(),
            wait_prev: None,
            pending_races: Vec::new(),
        }
    }

    /// Which loop this frame belongs to, by the Kit's frame wait.
    /// Returns (the loop whose wait was late if the overrun counter went
    /// up in this frame, the loop whose iteration this frame's work was;
    /// None: no wait ran yet, it is the next one's). In a Kit scenes game
    /// both are the current scene's frame routine (`scn_cur`). Otherwise
    /// the call sites of `frame_sync`/`fr_update` that ran (the access
    /// map's opcode fetches) and the one in progress at the frame's end
    /// (its return address on the stack) tell:
    /// * a wait in progress at the end of the last frame that the counter
    ///   went up after crossed into this frame: it was the late one;
    /// * else the frame's first wait was (when two ran, the last one is
    ///   the one still waiting).
    fn attribute(&mut self, m: &Machine, access: &[u8]) -> (String, Option<String>) {
        let word = |a: u16| m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8;
        if let Some(cur) = self.scene_cur {
            let rec = word(cur);
            if rec >= 0x4000 {
                let f = word(rec.wrapping_add(2));
                if f >= 0x4000 {
                    let name = format!("scene {}", routine_name(&self.t.symbolize(f)));
                    return (name.clone(), Some(name));
                }
            }
        }
        if access.len() < 0x10000 || self.wait_sites.is_empty() {
            return (String::new(), Some(String::new()));
        }
        let mut ran: Vec<usize> = (0..self.wait_sites.len()).filter(|&i| access[self.wait_sites[i].0 as usize] & 4 != 0).collect();
        let sp = m.cpu().sp;
        let waiting = (0..16u16).map(|i| word(sp.wrapping_add(2 * i))).find_map(|w| self.wait_sites.iter().position(|(a, _)| a.wrapping_add(3) == w));
        if ran.len() > 1
            && let Some(w) = waiting
            && let Some(p) = ran.iter().position(|&i| self.wait_sites[i].1 == self.wait_sites[w].1)
        {
            ran.remove(p);
        }
        let name = |i: usize| self.wait_sites[i].1.clone();
        let mut names: Vec<String> = ran.iter().map(|&i| name(i)).collect();
        names.sort_unstable();
        names.dedup();
        let first = (!names.is_empty()).then(|| names.join(" / "));
        let late = match self.wait_prev {
            Some(p) => name(p),
            None => first.clone().unwrap_or_default(),
        };
        self.wait_prev = waiting;
        (late, first)
    }

    /// Beam races in frame `frame`, in the loop `at` ("" unknown).
    fn races_in(&mut self, frame: u64, at: &str, races: u32, lines: &[u16]) {
        self.races += races as u64;
        let key = if at.is_empty() { "the shown screen".to_string() } else { format!("the shown screen, in {at}") };
        self.race_loops.insert(key.clone(), at.to_string());
        let first = lines.iter().position(|&n| n > 0).unwrap_or(0);
        let last = lines.iter().rposition(|&n| n > 0).unwrap_or(first);
        let band = first / 8;
        let when = self.secs(frame);
        let why = if self.t.claims.beam { "the game races the beam" } else { "the game double-buffers (it should draw on the hidden screen)" };
        let rows = self.race_rows.entry(key.clone()).or_insert([0; 24]);
        for (line, &n) in lines.iter().enumerate() {
            if n > 0 {
                rows[line / 8] += n as u64;
            }
        }
        let during = if at.is_empty() { String::new() } else { format!(" in {at}") };
        // The first raced line's address in the screen at $4000.
        let y = first as u16;
        let line = 0x4000 | (y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2;
        self.note_n(Kind::BeamRace, key, frame, races as u64, None, Some(line), || {
            format!(
                "{races} writes to the screen being shown landed on the line the beam was drawing (lines {first}-{last}, character row {band}) at {when}{during}; {why}, so a part of them shows torn for a frame"
            )
        });
    }

    /// What the machine's performance record should watch.
    pub fn perf_config(&self) -> zx::PerfConfig {
        zx::PerfConfig { stack: self.stack.map(|(lo, hi)| (lo, hi.saturating_add(1))), ..Default::default() }
    }

    fn secs(&self, frame: u64) -> String {
        let s = frame as f64 / self.hz;
        format!("{}:{:05.2}", (s / 60.0) as u64, s % 60.0)
    }

    /// Note one occurrence (the first one keeps its frame and evidence).
    pub fn note(&mut self, kind: Kind, key: String, frame: u64, pc: Option<u16>, addr: Option<u16>, evidence: impl FnOnce() -> String) {
        self.note_n(kind, key, frame, 1, pc, addr, evidence)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn note_n(&mut self, kind: Kind, key: String, frame: u64, n: u64, pc: Option<u16>, addr: Option<u16>, evidence: impl FnOnce() -> String) {
        if let Some(&i) = self.index.get(&(kind, key.clone())) {
            self.findings[i].count += n;
            return;
        }
        let k = self.keys_per_kind.entry(kind).or_insert(0);
        // Self-modifying code has many places; a stray write must not be
        // crowded out by them.
        let max = if kind == Kind::CodeWrite { 512 } else { MAX_KEYS };
        if *k >= max {
            return;
        }
        *k += 1;
        self.index.insert((kind, key.clone()), self.findings.len());
        self.findings.push(Finding { kind, key, frame, count: n, pc, addr, evidence: evidence(), deliberate: false, noted: self.now });
    }

    /// After frame `frame` (frames since the run began) ran. `perf`: its
    /// performance records; `access`: its access map (may be empty);
    /// `play`: on the play clock.
    pub fn after_frame(&mut self, m: &Machine, frame: u64, perf: &[PerfFrame], access: &[u8], play: bool) {
        self.now = frame;
        let kit = self.kit;
        let (late_at, work_at) = self.attribute(m, access);
        // ---------------------------------------------------- overruns
        if let Some(k) = kit {
            let word = |a: u16| m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8;
            if let Some(u) = k.updates {
                let v = word(u);
                self.updates_start.get_or_insert(v);
                self.updates_end = Some(v);
            }
            if let Some(o) = k.overruns {
                let v = word(o);
                if let Some(last) = self.last_overruns {
                    let d = v.wrapping_sub(last);
                    if d > 0 && d < 1000 {
                        let busy = perf.last().map(|p| p.busy).unwrap_or(0);
                        let total = perf.last().map(|p| p.total).unwrap_or(0);
                        if self.overrun_log.len() < 100_000 {
                            self.overrun_log.push((frame, d as u64, busy, total, late_at.clone()));
                        }
                    }
                }
                self.last_overruns = Some(v);
            }
            if let Some((tab, n, stride)) = k.tasks {
                for i in 0..n as usize {
                    let e = tab + i as u16 * stride;
                    let over = m.peek(e + 6);
                    let last = self.last_task_over[i];
                    self.last_task_over[i] = over;
                    let routine = word(e);
                    if over != last && routine != 0 && frame > 1 {
                        let d = over.wrapping_sub(last) as u64;
                        let name = self.t.symbolize(routine);
                        let when = self.secs(frame);
                        self.note_n(Kind::TaskOverrun, name.clone(), frame, d, Some(routine), Some(e), || {
                            format!("task {name} went over its budget at {when} (task table entry {i})")
                        });
                    }
                }
            }
        }
        for p in perf {
            self.perf_frames += 1;
            if p.halted > 0 {
                self.halted_frames += 1;
            } else if play && self.no_halt.len() < 10_000 {
                self.no_halt.push((frame, p.busy));
            }
        }

        // ---------------------------------------------------- stack
        for p in perf {
            for e in &p.events {
                if e.kind == PerfKind::Int && self.int_sps.len() < 4096 {
                    self.int_sps.push(e.sp);
                }
            }
            if let (Some((_, hi)), Some(sp)) = (self.stack, p.main_sp_min) {
                let depth = hi.saturating_sub(sp);
                if depth > self.max_depth {
                    self.max_depth = depth;
                    self.max_depth_frame = frame;
                }
                self.trend_min = Some(self.trend_min.map_or(sp, |t| t.min(sp)));
                if let Some(floor) = self.floor
                    && sp <= floor
                {
                    let (lo, hi) = self.stack.unwrap();
                    let when = self.secs(frame);
                    self.note(Kind::StackFloor, format!("${lo:04X}-${hi:04X}"), frame, Some(m.cpu().pc), Some(sp), || {
                        format!(
                            "SP went down to ${sp:04X} at {when}: {depth} bytes deep in a stack of {} (${lo:04X}-${hi:04X}), at or below the floor ${floor:04X}",
                            hi - lo
                        )
                    });
                }
            }
        }
        if self.stack.is_none() && !self.learned && play && frame >= LEARN_STACK && self.int_sps.len() >= 20 {
            // The interrupted SP is mostly the main loop's: its highest
            // value is the stack's top.
            let mut v = self.int_sps.clone();
            v.sort_unstable();
            let top = v[v.len() * 9 / 10] | 1;
            if top > 0x5C00 {
                self.stack = Some((top.saturating_sub(1024).max(0x4000), top));
                self.want_perf = Some(self.perf_config());
            }
            self.learned = true;
        }
        if frame.is_multiple_of(TREND)
            && let Some(t) = self.trend_min.take()
        {
            self.trend.push(t);
            let n = self.trend.len();
            if n >= 5 {
                let w = &self.trend[n - 5..];
                if w.windows(2).all(|p| p[1] < p[0]) && w[0] - w[4] >= 16 {
                    let (a, b) = (w[0], w[4]);
                    let when = self.secs(frame);
                    self.note(Kind::StackLeak, "main stack".into(), frame, Some(m.cpu().pc), Some(b), || {
                        format!("the deepest SP went ${a:04X} → ${b:04X} over the last 25 s (to {when}): each 5 s deeper than the last")
                    });
                }
            }
        }

        // ---------------------------------------------------- DI + HALT
        let c = m.cpu();
        if c.halted && !c.iff1 && !self.di_halt_seen && play {
            self.di_halt_seen = true;
            let pc = c.pc.wrapping_sub(1);
            let at = self.t.symbolize(pc);
            let when = self.secs(frame);
            self.note(Kind::DiHalt, at.clone(), frame, Some(pc), None, || {
                format!("HALT at {at} with interrupts off at {when}: the machine stops for good (no NMI)")
            });
        }

        // ---------------------------------------------------- memory
        if access.len() == 65536 && play {
            self.memory(m, frame, perf, access);
        }

        // ---------------------------------------------------- screen
        let scr = m.save_screen();
        if play {
            self.clash(&scr, frame);
        }
        let before = std::mem::replace(&mut self.prev, scr);

        // ---------------------------------------------------- races
        let flips = m.flip_count();
        let flipped = flips != self.flips;
        if flipped {
            self.double_buffer_seen = true;
            self.flips = flips;
        }
        if let Some(at) = work_at.as_ref().filter(|a| !a.is_empty()) {
            if !self.flips_by_loop.contains_key(at) {
                self.flips_by_loop.insert(at.clone(), (0, 0));
            }
            if let Some(e) = self.flips_by_loop.get_mut(at) {
                e.0 += 1;
                e.1 += flipped as u64;
            }
        }
        let scene_init = self.scene_ticks.is_some_and(|a| m.peek(a) == 0 && m.peek(a.wrapping_add(1)) == 0);
        let claims = self.t.claims.beam || (self.t.claims.double_buffer || self.double_buffer_seen) && !self.model.is_48k_class();
        let scene = self.last_scene.is_some_and(|f| frame.saturating_sub(f) <= 2);
        let transition = access.len() >= 0x10000 && self.transitions.iter().any(|&a| access[a as usize] & 4 != 0);
        // Races in frames before this one that no wait had ended: this
        // frame's first wait ended their loop.
        if let Some(at) = &work_at
            && !self.pending_races.is_empty()
        {
            for (f, races, lines) in std::mem::take(&mut self.pending_races) {
                self.races_in(f, at, races, &lines);
            }
        }
        if claims && play && !scene && !transition && !scene_init {
            for p in perf.iter().filter(|p| p.races > 0) {
                // Only lines that look different after the frame: one that
                // shows the same before and after (a black screen being
                // coloured in black on black) cannot show torn.
                let lines: Vec<u16> =
                    p.race_lines.iter().enumerate().map(|(y, &n)| if n > 0 && line_looks_different(&before, &self.prev, y) { n } else { 0 }).collect();
                let races: u32 = lines.iter().map(|&n| n as u32).sum();
                if races == 0 {
                    continue;
                }
                match &work_at {
                    Some(at) => self.races_in(frame, at, races, &lines),
                    None if self.pending_races.len() < 10_000 => self.pending_races.push((frame, races, lines)),
                    None => {}
                }
            }
        }

        // ---------------------------------------------------- rooms
        if let Some(w) = self.t.world.as_ref() {
            let r = m.peek(w.room_var) as usize;
            let room = (r < w.len()).then_some(r);
            if play && let Some(r) = room {
                self.rooms[r] += 1;
                let same = self.room == Some(r) && self.visits.last().is_some_and(|v| v.0 == r);
                if same {
                    if let Some(v) = self.visits.last_mut() {
                        v.2 = frame;
                    }
                } else if self.visits.len() < 4096 {
                    self.visits.push((r, frame, frame));
                }
            }
            self.room = room;
        }
    }

    /// Writes into code, code in screen memory, uninitialised reads.
    fn memory(&mut self, m: &Machine, frame: u64, perf: &[PerfFrame], access: &[u8]) {
        // Where each 16K slot is in physical memory now; slot 3's bank
        // must not have changed during the frame (else its accesses are
        // not attributed).
        let bases: [Option<u32>; 4] = std::array::from_fn(|s| m.physical_address((s as u16) << 14));
        let same = |s: usize| self.bases[s].is_none() || bases[s] == self.bases[s];
        let mut stable = [true, same(1), same(2), same(3)];
        if !self.model.is_48k_class() {
            // $7FFD writes in the frame: slot 3 is attributed only if they
            // all paged the same bank (the one there at both ends).
            let banks: Vec<u16> = perf
                .iter()
                .flat_map(|p| p.events.iter())
                .filter(|e| matches!(e.kind, PerfKind::Paging | PerfKind::Flip))
                .map(|e| e.b & 7)
                .collect();
            if banks.windows(2).any(|w| w[0] != w[1]) {
                stable[3] = false;
            }
        }
        self.bases = bases;
        let phys = |a: usize| -> Option<usize> {
            let s = a >> 14;
            if !stable[s] {
                return None;
            }
            bases[s].map(|b| b as usize + (a & 0x3FFF)).filter(|&p| p < PHYS_BITS)
        };
        // Running in the 48 BASIC ROM's empty space (all $FF): the
        // program jumped somewhere wild (the sweep calls it "wild-pc").
        if let Some(a) = (0x386E..0x3D00).find(|&a| access[a] & 4 != 0)
            && (0x386Eu16..0x3D00).all(|a| m.peek(a) == 0xFF)
        {
            let when = self.secs(frame);
            self.note(Kind::Crash, "wild-pc".into(), frame, Some(a as u16), Some(a as u16), || {
                format!("code ran at ${a:04X}, in the ROM's empty space, at {when}: a jump went somewhere wild")
            });
        }
        let mut reruns: Vec<(u16, u64, u16)> = Vec::new();
        let mut range_writes: Vec<u16> = Vec::new();
        let mut screen_exec: Option<u16> = None;
        let mut uninit: Vec<u16> = Vec::new();
        // 8 bytes at a time: most of memory was not touched.
        for chunk in (0x4000..0x10000).step_by(8) {
            let w = u64::from_le_bytes(access[chunk..chunk + 8].try_into().unwrap());
            if w == 0 {
                continue;
            }
            for a in chunk..chunk + 8 {
                let v = access[a];
                if v == 0 {
                    continue;
                }
                let Some(p) = phys(a) else { continue };
                let (rd, wr, ex) = (v & 1 != 0, v & 2 != 0, v & 4 != 0);
                if ex && a < 0x5B00 && screen_exec.is_none() {
                    screen_exec = Some(a as u16);
                }
                if wr && !self.t.code_ranges.is_empty() && self.t.code_ranges.iter().any(|&(lo, hi)| (lo as usize..=hi as usize).contains(&a)) {
                    range_writes.push(a as u16);
                }
                if ex {
                    if let Some((wf, wa)) = self.written_after.remove(&(p as u32)) {
                        reruns.push((a as u16, wf, wa));
                    } else if wr && bit(&self.exec, p) {
                        // Written and run in the same frame, after running
                        // before: changed code that ran again.
                        reruns.push((a as u16, frame, a as u16));
                    }
                    if !bit(&self.exec, p) {
                        self.learn_store(m, a as u16);
                    }
                    set(&mut self.exec, p);
                } else if wr {
                    if bit(&self.exec, p) {
                        self.written_after.entry(p as u32).or_insert((frame, a as u16));
                    } else {
                        // An operand of an instruction that has run (the
                        // usual self-modifying code, and stray writes into
                        // it): its opcode is 1 to 3 bytes before.
                        for k in 1..=3usize {
                            if (a - k) >> 14 != a >> 14 {
                                break;
                            }
                            let q = p - k;
                            if bit(&self.exec, q) {
                                let (_, len) = m.disassemble((a - k) as u16);
                                if len as usize > k {
                                    self.written_after.entry(q as u32).or_insert((frame, a as u16));
                                }
                                break;
                            }
                        }
                    }
                }
                if let Some(init) = self.init.as_mut() {
                    if rd && !wr && !ex && !bit(init, a) && a >= 0x5D00 && (a < 0xC000 || self.model.is_48k_class()) {
                        uninit.push(a as u16);
                    }
                    if wr {
                        set(init, a);
                    }
                }
            }
        }
        let when = self.secs(frame);
        // Changed code that ran again: one finding per routine.
        let mut done = HashSet::new();
        for (a, wf, wa) in reruns {
            let at = self.t.symbolize(a);
            let key = at.split('+').next().unwrap_or(&at).to_string();
            if !done.insert(key.clone()) {
                continue;
            }
            let wtime = self.secs(wf);
            let what = if wa == a { format!("${a:04X} ({at})") } else { format!("${wa:04X}, part of the instruction at ${a:04X} ({at}),") };
            let meant = self.smc_targets.contains(&wa);
            self.note(Kind::CodeWrite, key.clone(), wf, None, Some(wa), || {
                let why = if meant { "; an instruction stores to it by name (self-modifying code)" } else { "" };
                format!("{what} had run, was written at {wtime} and ran again at {when}{why}")
            });
            if let Some(&i) = self.index.get(&(Kind::CodeWrite, key)) {
                self.findings[i].deliberate |= meant;
            }
        }
        if let Some(&a) = range_writes.first() {
            let (lo, hi) = self.t.code_ranges.iter().copied().find(|&(lo, hi)| (lo..=hi).contains(&a)).unwrap();
            let n = range_writes.len();
            let at = self.t.symbolize(a);
            self.note_n(Kind::CodeRange, format!("${lo:04X}-${hi:04X}"), frame, n as u64, None, Some(a), || {
                format!("{n} byte(s) of the code range ${lo:04X}-${hi:04X} written at {when}, the first ${a:04X} ({at})")
            });
        }
        if let Some(a) = screen_exec {
            let pc = m.cpu().pc;
            self.note(Kind::ScreenExec, format!("${:04X}", a & 0xFF00), frame, Some(pc), Some(a), || {
                format!("code ran at ${a:04X} (screen memory) at {when}")
            });
        }
        if !uninit.is_empty() {
            // Ranges of adjacent addresses.
            let mut ranges: Vec<(u16, u16)> = Vec::new();
            for a in uninit {
                match ranges.last_mut() {
                    Some((_, e)) if *e + 1 == a => *e = a,
                    _ => ranges.push((a, a)),
                }
            }
            for (lo, hi) in ranges {
                let at = self.t.symbolize(lo);
                let key = at.split('+').next().unwrap_or(&at).to_string();
                self.note(Kind::UninitRead, key, frame, Some(m.cpu().pc), Some(lo), || {
                    let what = if lo == hi { format!("${lo:04X}") } else { format!("${lo:04X}-${hi:04X}") };
                    format!(
                        "{what} ({at}) read at {when}, never written since the program loaded and not part of its image (it reads 0 after power-on, \
                         when the ROM clears memory, but not after another program)"
                    )
                });
                if let Some(init) = self.init.as_mut() {
                    // Report each byte once.
                    for a in lo..=hi {
                        set(init, a as usize);
                    }
                }
            }
        }
    }

    /// An instruction run for the first time: if it stores to an address
    /// by name, remember the address (self-modifying code is meant).
    fn learn_store(&mut self, m: &Machine, a: u16) {
        let b = |i: u16| m.peek(a.wrapping_add(i));
        let nn = |i: u16| b(i) as u16 | (b(i + 1) as u16) << 8;
        let (target, wide) = match b(0) {
            0x32 => (nn(1), false),
            0x22 => (nn(1), true),
            0xED if matches!(b(1), 0x43 | 0x53 | 0x63 | 0x73) => (nn(2), true),
            0xDD | 0xFD if b(1) == 0x22 => (nn(2), true),
            _ => return,
        };
        self.smc_targets.insert(target);
        if wide {
            self.smc_targets.insert(target.wrapping_add(1));
        }
    }

    /// Cells where moving pixels cross into a cell of another colour.
    fn clash(&mut self, scr: &[u8], frame: u64) {
        let prev = &self.prev;
        if prev.len() < 6912 || scr.len() < 6912 {
            return;
        }
        let attrs = &scr[6144..6912];
        // Screen identity (for the explorer): the colours, the room.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in attrs.iter().step_by(1) {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
        h ^= self.room.map_or(0xFFFF, |r| r as u64) << 48;
        if h == self.screen_id {
            self.screen_stable += 1;
            if self.screen_stable == STABLE && self.seen.insert(h) {
                self.new_screens += 1;
            }
        } else {
            self.screen_id = h;
            self.screen_stable = 0;
        }
        // Changed cells and their edges.
        let mut changed = [false; 768];
        let mut n_changed = 0;
        for row in 0..24 {
            for col in 0..32 {
                let c = row * 32 + col;
                if (0..8).any(|l| {
                    let o = cell_offset(col, row, l);
                    scr[o] != prev[o]
                }) {
                    changed[c] = true;
                    n_changed += 1;
                }
            }
        }
        // A new picture (a room or scene change), not sprites moving.
        if n_changed > 384 {
            self.last_scene = Some(frame);
            if self.scenes.len() < 10_000 {
                self.scenes.push(frame);
            }
        }
        if n_changed == 0 || n_changed > 384 {
            return;
        }
        let visible = |a: u8| (a & 7) != ((a >> 3) & 7);
        let ink = |a: u8| (a & 7) | (a & 0x40);
        let mut hit = [false; 768];
        for row in 0..24 {
            for col in 0..32 {
                let c = row * 32 + col;
                if !changed[c] || !visible(attrs[c]) {
                    continue;
                }
                // The neighbour to the right.
                if col < 31 && changed[c + 1] && visible(attrs[c + 1]) && ink(attrs[c]) != ink(attrs[c + 1]) {
                    let touch = (0..8).any(|l| scr[cell_offset(col, row, l)] & 1 != 0 && scr[cell_offset(col + 1, row, l)] & 0x80 != 0);
                    if touch {
                        hit[c] = true;
                        hit[c + 1] = true;
                    }
                }
                // The neighbour below.
                if row < 23 && changed[c + 32] && visible(attrs[c + 32]) && ink(attrs[c]) != ink(attrs[c + 32]) {
                    let touch = scr[cell_offset(col, row, 7)] & scr[cell_offset(col, row + 1, 0)] != 0;
                    if touch {
                        hit[c] = true;
                        hit[c + 32] = true;
                    }
                }
            }
        }
        let mut any = false;
        for c in 0..768 {
            if hit[c] {
                if self.heat[c] == 0 {
                    self.heat_first[c] = frame;
                }
                self.heat[c] += 1;
                any = true;
            }
        }
        if any {
            self.clash_frames += 1;
        }
    }

    /// A stable screen not seen before in this run appeared this frame.
    pub fn new_screen_now(&self) -> bool {
        self.screen_stable == STABLE && self.seen.contains(&self.screen_id) && self.new_screens > 0
    }

    /// The end of the run: findings that need the whole run.
    /// `derail`: the game left its code then (a crash): long frames
    /// in the second before it and after are part of that.
    pub fn finish(&mut self, play_frames: u64, derail: Option<u64>) {
        self.now = u64::MAX;
        let until = derail.map_or(u64::MAX, |d| d.saturating_sub(self.hz as u64));
        // Overruns: in play, or within half a second of a new screen (a
        // level decompressed and drawn, a scene set up).
        let log = std::mem::take(&mut self.overrun_log);
        for (frame, d, busy, total, at) in log {
            if frame >= until {
                continue;
            }
            let i = self.scenes.partition_point(|&s| s + 5 < frame);
            let scene = self.scenes.get(i).is_some_and(|&s| s <= frame + 25);
            let key = match (at.is_empty(), scene) {
                (true, false) => "in play".to_string(),
                (true, true) => "around a new screen".to_string(),
                (false, false) => format!("in {at}"),
                (false, true) => format!("in {at}, around a new screen"),
            };
            self.overruns += d;
            let when = self.secs(frame);
            let wait = if at.is_empty() { String::new() } else { format!("; the loop that waited late: {at}") };
            self.note_n(Kind::Overrun, key, frame, d, None, None, || {
                format!(
                    "the Kit's overrun counter went up by {d} at {when} (frame {frame}): the loop reached its frame wait after the frame had ended{wait}; that frame was busy {} of {}",
                    fmt_t(busy),
                    fmt_t(total)
                )
            });
        }
        // Beam races: the last ones no wait ended; by character row.
        for (f, races, lines) in std::mem::take(&mut self.pending_races) {
            self.races_in(f, "", races, &lines);
        }
        for (key, rows) in std::mem::take(&mut self.race_rows) {
            let Some(&i) = self.index.get(&(Kind::BeamRace, key)) else { continue };
            let mut rows: Vec<(usize, u64)> = rows.iter().copied().enumerate().filter(|(_, n)| *n > 0).collect();
            rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let list: Vec<String> = rows.iter().take(6).map(|(r, n)| format!("row {r} ({n})")).collect();
            self.findings[i].evidence += &format!("; by character row: {}", list.join(", "));
        }
        // A double-buffered game's loops that do not flip the screens
        // draw where they are seen on purpose (menus, titles, banners):
        // flips in at least 5 % of their frames (and 5) make a loop
        // double-buffered. That is known at the end of the run, so these
        // findings are noted then.
        if !self.t.claims.beam {
            let flips = |l: &str| self.flips_by_loop.get(l).is_some_and(|&(frames, flips)| flips >= 5 && flips * 20 >= frames);
            let single: HashSet<String> = self.race_loops.iter().filter(|(_, l)| !l.is_empty() && !flips(l)).map(|(k, _)| k.clone()).collect();
            for f in self.findings.iter_mut().filter(|f| f.kind == Kind::BeamRace) {
                f.noted = u64::MAX;
            }
            if !single.is_empty() {
                let mut dropped = 0;
                self.findings.retain(|f| {
                    let keep = f.kind != Kind::BeamRace || !single.contains(&f.key);
                    if !keep {
                        dropped += f.count;
                    }
                    keep
                });
                self.races -= dropped;
                self.index = self.findings.iter().enumerate().map(|(i, f)| ((f.kind, f.key.clone()), i)).collect();
            }
        }
        // Generic late frames: a game without Kit telemetry that halts in
        // nearly every frame, and some frames where it never did.
        if self.kit.and_then(|k| k.overruns).is_none() && self.perf_frames >= 500 {
            let share = self.halted_frames as f64 / self.perf_frames as f64;
            // Not where the picture was redrawn (a new room or scene).
            let scenes = &self.scenes;
            let near_scene = |f: u64| {
                let i = scenes.partition_point(|&s| s + 3 < f);
                scenes.get(i).is_some_and(|&s| s <= f + 3)
            };
            let late: Vec<(u64, u32)> =
                std::mem::take(&mut self.no_halt).into_iter().filter(|&(f, _)| f > 100 && f < until && !near_scene(f)).collect();
            if share >= 0.9 && !late.is_empty() {
                let (f, busy) = late[0];
                let n = late.len() as u64;
                let when = self.secs(f);
                let pct = share * 100.0;
                self.note_n(Kind::LateFrame, "frames without a HALT".into(), f, n, None, None, || {
                    format!(
                        "the game halts in {pct:.1} % of frames (it waits for the interrupt there); the first frame with no HALT at {when} was busy {}",
                        fmt_t(busy)
                    )
                });
            }
        }
        // Clash hotspots: the cells clashing in at least 2 % of the frames.
        let min = (play_frames / 50).max(25) as u32;
        let mut cells: Vec<usize> = (0..768).filter(|&c| self.heat[c] >= min).collect();
        cells.sort_by_key(|&c| (std::cmp::Reverse(self.heat[c]), c));
        for &c in cells.iter().take(5) {
            let (col, row) = (c % 32, c / 32);
            let n = self.heat[c];
            let pct = n as f64 * 100.0 / play_frames.max(1) as f64;
            let when = self.secs(self.heat_first[c]);
            let addr = 0x5800 + c as u16;
            self.note_n(Kind::Clash, format!("cell {col},{row}"), self.heat_first[c], n as u64, None, Some(addr), || {
                format!("moving graphics crossed into a cell of another ink in {n} frames ({pct:.1} % of play), first at {when}; attribute ${addr:04X}")
            });
        }
    }
}

/// Does paper line `y` show different colours in the two screens (6912
/// bytes each)? FLASH is left out.
fn line_looks_different(a: &[u8], b: &[u8], y: usize) -> bool {
    if a.len() < 6912 || b.len() < 6912 || y >= 192 {
        return true;
    }
    let off = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2);
    let row = 0x1800 + (y / 8) * 32;
    (0..32).any(|c| {
        let (pa, pb, aa, ab) = (a[off + c], b[off + c], a[row + c], b[row + c]);
        if pa == pb && aa == ab {
            return false;
        }
        let colour = |attr: u8, ink: bool| {
            let c = if ink { attr & 7 } else { (attr >> 3) & 7 };
            // Bright black is black.
            if c == 0 { 0 } else { c | ((attr >> 6) & 1) << 3 }
        };
        (0..8).any(|bit| colour(aa, pa >> bit & 1 != 0) != colour(ab, pb >> bit & 1 != 0))
    })
}

/// The calls (and jumps) to the Kit's frame wait in the program's image.
fn wait_sites(t: &Target) -> Vec<(u16, String)> {
    let waits: Vec<u16> = ["frame_sync", "fr_update"].iter().filter_map(|n| t.sym(n)).collect();
    let mut out = Vec::new();
    if waits.is_empty() {
        return out;
    }
    for (start, data) in &t.image {
        for i in 0..data.len().saturating_sub(2) {
            // CALL nn, CALL cc,nn, JP nn.
            let op = data[i];
            if !(op == 0xCD || op == 0xC3 || (op & 0xC7) == 0xC4) {
                continue;
            }
            let to = data[i + 1] as u16 | (data[i + 2] as u16) << 8;
            if waits.contains(&to) {
                let site = start.wrapping_add(i as u16);
                out.push((site, routine_name(&t.symbolize(site))));
            }
        }
    }
    out
}

/// "game_frame" from "$8123 game_frame+3" (or "game_frame.late").
fn routine_name(s: &str) -> String {
    let n = s.split_once(' ').map_or(s, |(_, n)| n);
    let n = n.split('+').next().unwrap_or(n);
    let n = if n.starts_with('.') { n } else { n.split('.').next().unwrap_or(n) };
    n.to_string()
}

/// "70,908 T".
pub fn fmt_t(t: u32) -> String {
    let s = t.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out + " T"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands() {
        assert_eq!(fmt_t(70908), "70,908 T");
        assert_eq!(fmt_t(512), "512 T");
        assert_eq!(fmt_t(1234567), "1,234,567 T");
    }

    #[test]
    fn loops_by_their_frame_wait() {
        assert_eq!(routine_name("$8123 game_frame+3"), "game_frame");
        assert_eq!(routine_name("$8E43 beeper_idle.hw"), "beeper_idle");
        assert_eq!(routine_name("$9000 title_scene"), "title_scene");
        // CALL frame_sync in two routines, JP fr_update in a third; a
        // CALL elsewhere and data that is no call are not sites.
        let mut t = Target::file("t", "t.tap", Vec::new());
        t.symbols = vec![("frame_sync".into(), 0x8000), ("fr_update".into(), 0x8010), ("game".into(), 0x9000), ("title".into(), 0x9100), ("menu".into(), 0x9200)];
        let mut img = vec![0u8; 0x300];
        img[0x05..0x08].copy_from_slice(&[0xCD, 0x00, 0x80]);
        img[0x110..0x113].copy_from_slice(&[0xCD, 0x00, 0x80]);
        img[0x200..0x203].copy_from_slice(&[0xC3, 0x10, 0x80]);
        img[0x210..0x213].copy_from_slice(&[0xCD, 0x00, 0x70]);
        t.image = vec![(0x9000, img)];
        let sites = wait_sites(&t);
        assert_eq!(sites, vec![(0x9005, "game".to_string()), (0x9110, "title".to_string()), (0x9200, "menu".to_string())]);
    }

    #[test]
    fn lines_that_look_the_same() {
        let a = vec![0u8; 6912];
        let mut b = a.clone();
        // Ink changes on empty cells, black paper made bright: the same.
        b[0x1800] = 0x05;
        b[0x1801] = 0x40;
        assert!(!line_looks_different(&a, &b, 0));
        // Paper turns blue: different on all 8 lines of the row only.
        b[0x1802] = 0x08;
        assert!(line_looks_different(&a, &b, 0) && line_looks_different(&a, &b, 7) && !line_looks_different(&a, &b, 8));
        // A pixel set in a cell with ink 5 on line 0 of row 1 (y 8).
        let mut c = a.clone();
        c[0x1820] = 0x05;
        assert!(!line_looks_different(&a, &c, 8));
        c[0x0020] = 0x80;
        assert!(line_looks_different(&a, &c, 8) && !line_looks_different(&a, &c, 9));
    }

    #[test]
    fn kinds_round_trip() {
        for k in Kind::ALL {
            assert_eq!(Kind::from_id(k.id()), Some(k));
        }
    }
}
