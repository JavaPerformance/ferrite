//! The source-level profiler: S1's performance recording
//! (`zx::PerfConfig::profile`) gives every frame's T-states and
//! executions per instruction address and its call tree (the CPU's calls,
//! returns and interrupts followed by a shadow stack: the call/return
//! hook); this adds frames up and maps them to source lines and
//! functions through the debug info. Every T-state of a frame is somewhere:
//! on a line, or outside the source (the ROM, asm without lines), so the
//! totals are the machine's T-states (`Profile::total_t`).

use std::collections::{HashMap, VecDeque};

use zx::{CallKind, PerfFrame};
use zxc_debug::{Addr, DebugInfo, SymKind};

/// Frames kept for the per-frame view.
pub const FRAMES_KEPT: usize = 600;

/// One frame of the per-frame view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameCost {
    pub frame: u64,
    /// T-states recorded (the frame's length when complete).
    pub total: u32,
    /// T-states running instructions (not halted).
    pub busy: u32,
    /// The costliest calls of the frame: (routine entry, inclusive T).
    pub top: Vec<(u16, u32)>,
}

/// Accumulates recorded frames.
pub struct Profiler {
    t: Vec<u64>,
    n: Vec<u64>,
    frames: u32,
    total: u64,
    /// Frames whose per-address T-states did not add up to their length
    /// (never, if the recording is right).
    pub mismatched: u32,
    calls: HashMap<u16, (u64, u64, bool)>,
    per_frame: VecDeque<FrameCost>,
}

impl Default for Profiler {
    fn default() -> Self {
        Profiler::new()
    }
}

/// A source line's cost.
#[derive(Clone, Debug, PartialEq)]
pub struct LineCost {
    pub file: String,
    pub line: u32,
    pub function: Option<String>,
    pub t: u64,
    /// Times the line started (its busiest statement start).
    pub count: u64,
    /// Share of all T-states recorded (0..1).
    pub share: f64,
}

/// A function's (or routine's) cost.
#[derive(Clone, Debug, PartialEq)]
pub struct FunctionCost {
    pub name: String,
    pub entry: Option<u16>,
    pub file: Option<String>,
    pub line: u32,
    /// In its own instructions.
    pub self_t: u64,
    /// With everything it called (from the call tree; recursion counted
    /// once). Only known when `entered`: otherwise its own time.
    pub total_t: u64,
    pub calls: u64,
    /// Seen called while recording. A routine running when recording began
    /// (the main loop) or jumped to has no call: what it calls is counted
    /// in the callees' own rows, not in its total (shown as unknown).
    pub entered: bool,
    /// An interrupt routine.
    pub interrupt: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub frames: u32,
    /// Every T-state of the frames recorded.
    pub total_t: u64,
    /// By line, costliest first.
    pub lines: Vec<LineCost>,
    /// By function, costliest (inclusive) first.
    pub functions: Vec<FunctionCost>,
    /// T-states outside any source line, by routine (`ROM`, asm labels).
    pub outside: Vec<(String, u64)>,
    pub per_frame: Vec<FrameCost>,
}

impl Profile {
    /// T-states on source lines.
    pub fn on_lines(&self) -> u64 {
        self.lines.iter().map(|l| l.t).sum()
    }

    /// The heat of a line (0..1, relative to the hottest line).
    pub fn heat(&self, file: &str, line: u32) -> Option<f64> {
        let max = self.lines.first()?.t.max(1) as f64;
        self.lines.iter().find(|l| l.file == file && l.line == line).map(|l| l.t as f64 / max)
    }
}

/// The name of the routine an address is in: its function, else the
/// nearest code label before it, else `ROM` or the address.
pub fn routine_name(d: Option<&DebugInfo>, pc: u16) -> String {
    if let Some(d) = d {
        if let Some(f) = d.function_at(Addr::flat(pc)) {
            return f.name.clone();
        }
        if let Some(s) = d
            .symbols
            .iter()
            .filter(|s| s.kind == SymKind::Code && s.addr.page == 0 && s.addr.addr <= pc && pc - s.addr.addr < 0x1000)
            .max_by_key(|s| s.addr.addr)
        {
            return s.name.clone();
        }
    }
    if pc < 0x4000 { "ROM".into() } else { format!("${pc:04X}") }
}

impl Profiler {
    pub fn new() -> Profiler {
        Profiler {
            t: vec![0; 65536],
            n: vec![0; 65536],
            frames: 0,
            total: 0,
            mismatched: 0,
            calls: HashMap::new(),
            per_frame: VecDeque::new(),
        }
    }

    pub fn clear(&mut self) {
        *self = Profiler::new();
    }

    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// Add a recorded frame (one with `PerfConfig::profile` on).
    pub fn add(&mut self, f: &PerfFrame) {
        if f.profile.is_empty() && f.calls.is_empty() {
            return;
        }
        let mut sum = 0u64;
        for c in &f.profile {
            self.t[c.pc as usize] += c.t as u64;
            self.n[c.pc as usize] += c.count as u64;
            sum += c.t as u64;
        }
        if sum != (f.t_end - f.t_start) as u64 {
            self.mismatched += 1;
        }
        self.frames += 1;
        self.total += sum;
        // Inclusive times: subtrees (children come after their parents).
        let n = f.calls.len();
        let mut sub: Vec<u64> = f.calls.iter().map(|c| c.self_t as u64).collect();
        for i in (1..n).rev() {
            let p = f.calls[i].parent as usize;
            if p < i {
                sub[p] += sub[i];
            }
        }
        for (i, c) in f.calls.iter().enumerate().skip(1) {
            // Recursion: only the outermost call of an entry counts.
            let mut k = c.parent as usize;
            let mut nested = false;
            while k != 0 && k < n {
                if f.calls[k].entry == c.entry {
                    nested = true;
                    break;
                }
                k = f.calls[k].parent as usize;
            }
            let e = self.calls.entry(c.entry).or_insert((0, 0, false));
            e.1 += c.calls as u64;
            e.2 |= c.kind == CallKind::Interrupt;
            if !nested {
                e.0 += sub[i];
            }
        }
        let mut top: Vec<(u16, u32)> = (1..n).filter(|&i| f.calls[i].parent == 0).map(|i| (f.calls[i].entry, sub[i] as u32)).collect();
        top.sort_by_key(|e| std::cmp::Reverse(e.1));
        top.truncate(3);
        self.per_frame.push_back(FrameCost { frame: f.frame, total: sum as u32, busy: f.busy, top });
        while self.per_frame.len() > FRAMES_KEPT {
            self.per_frame.pop_front();
        }
    }

    /// The profile so far as a stored profile for zxc's profile-guided
    /// optimisation (`[compile] profile = "FILE"`).
    pub fn compiler_profile(&self, d: &DebugInfo) -> String {
        d.compiler_profile(&self.t)
    }

    /// The profile so far, mapped to the source through `d`.
    pub fn report(&self, d: Option<&DebugInfo>) -> Profile {
        let mut lines: HashMap<(u32, u32), (u64, u64)> = HashMap::new();
        let mut funcs: HashMap<String, FunctionCost> = HashMap::new();
        let mut outside: HashMap<String, u64> = HashMap::new();
        for pc in 0..65536usize {
            let (t, n) = (self.t[pc], self.n[pc]);
            if t == 0 && n == 0 {
                continue;
            }
            let a = Addr::flat(pc as u16);
            let row = d.and_then(|d| d.line_at(a)).filter(|r| r.line != 0);
            let name = routine_name(d, pc as u16);
            match row {
                Some(r) => {
                    let e = lines.entry((r.file, r.line)).or_insert((0, 0));
                    e.0 += t;
                    if r.is_stmt() && r.start.addr == pc as u16 {
                        e.1 = e.1.max(n);
                    }
                }
                None => *outside.entry(name.clone()).or_insert(0) += t,
            }
            let f = funcs.entry(name.clone()).or_insert_with(|| FunctionCost {
                name: name.clone(),
                entry: None,
                file: None,
                line: 0,
                self_t: 0,
                total_t: 0,
                calls: 0,
                entered: false,
                interrupt: false,
            });
            f.self_t += t;
        }
        for (&entry, &(incl, calls, int)) in &self.calls {
            let name = routine_name(d, entry);
            let f = funcs.entry(name.clone()).or_insert_with(|| FunctionCost {
                name,
                entry: None,
                file: None,
                line: 0,
                self_t: 0,
                total_t: 0,
                calls: 0,
                entered: false,
                interrupt: false,
            });
            f.total_t += incl;
            f.calls += calls;
            f.entered |= calls > 0;
            f.interrupt |= int;
            f.entry.get_or_insert(entry);
        }
        let total = self.total.max(1) as f64;
        let mut lv: Vec<LineCost> = lines
            .into_iter()
            .map(|((file, line), (t, count))| {
                let d = d.expect("lines need debug info");
                let fname = d.files.get(file as usize).map_or_else(String::new, |f| f.path.clone());
                let function = d
                    .lines
                    .iter()
                    .find(|r| r.file == file && r.line == line)
                    .and_then(|r| d.function_at(r.start))
                    .map(|f| f.name.clone());
                LineCost { file: fname, line, function, t, count, share: t as f64 / total }
            })
            .collect();
        lv.sort_by(|a, b| b.t.cmp(&a.t).then_with(|| a.file.cmp(&b.file)).then(a.line.cmp(&b.line)));
        let mut fv: Vec<FunctionCost> = funcs.into_values().collect();
        for f in &mut fv {
            if let Some(func) = d.and_then(|d| d.function(&f.name)) {
                f.entry.get_or_insert(func.entry.addr);
                f.file = d.and_then(|d| d.files.get(func.file as usize)).map(|x| x.path.clone());
                f.line = func.line;
            }
            // A routine never seen called (the main program, code jumped
            // to): its own time is all it has.
            if f.total_t < f.self_t {
                f.total_t = f.self_t;
            }
        }
        fv.sort_by(|a, b| b.total_t.cmp(&a.total_t).then_with(|| b.self_t.cmp(&a.self_t)).then_with(|| a.name.cmp(&b.name)));
        let mut ov: Vec<(String, u64)> = outside.into_iter().collect();
        ov.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Profile { frames: self.frames, total_t: self.total, lines: lv, functions: fv, outside: ov, per_frame: self.per_frame.iter().cloned().collect() }
    }
}
