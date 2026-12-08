//! The source-level debugger engine (docs/compilers/DESIGN.md, M5): the
//! studio's Source panel and the AI tools both drive it, and it has no UI
//! of its own (nothing here prevents a DAP adapter later: requests map to
//! these calls one for one).
//!
//! * breakpoints by `file:line`, with conditions in the file's language
//!   (`p->x > 100`, `lives = 0 AND x > 10`). A condition is compiled at
//!   each address of the line, with the variables' locations there, and
//!   lowered to the emulator's condition language, so it is tested in the
//!   emulation loop at full speed ([`zx::Condition`]); the few it cannot
//!   express (Float, strings) are tested here, each time the address is
//!   hit, still in the emulation thread;
//! * data breakpoints on a variable or any lvalue (`grid[3][4]`,
//!   `p->hp`): emulator watchpoints on its bytes;
//! * stepping by line (into, over, out) and run to a line, as
//!   `Machine::run_to_points`: the statement starts of the program, each
//!   with an emulator condition on the frame (step over stays in this
//!   frame or returns), interrupt routines run through;
//! * stops classified ([`Engine::on_stop`]), the call stack with
//!   arguments, typed locals, watches and hover ([`inspect`]), the mixed
//!   source/disassembly view ([`mixed`]) and the source profile
//!   ([`profile`]).
//!
//! The host owns the machine: it installs [`Engine::machine_breakpoints`]
//! and [`Engine::machine_watchpoints`] (merged with its own), runs frames,
//! and gives every early stop to [`Engine::on_stop`]. [`Engine::run`] does
//! that loop for hosts without breakpoints of their own (the AI tools,
//! tests).

pub mod inspect;
pub mod mixed;
pub mod profile;

use std::sync::Arc;

use zx::{Condition, Machine, StopReason, WatchKind, Watchpoint};
use zxc_debug::expr::{self, Cond, Lowered, Syntax};
use zxc_debug::{Addr, DebugInfo, FrameReg, Lang, Regs};

pub use zxc_debug::expr::Shown;

/// The registers of a machine, as the debug info reads them.
pub fn regs(m: &Machine) -> Regs {
    let c = m.cpu();
    Regs { af: c.af, bc: c.bc, de: c.de, hl: c.hl, ix: c.ix, iy: c.iy, sp: c.sp, pc: c.pc }
}

/// A source position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLoc {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub function: Option<String>,
}

impl std::fmt::Display for SourceLoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.file, self.line)?;
        if let Some(func) = &self.function {
            write!(f, " ({func})")?;
        }
        Ok(())
    }
}

/// How a breakpoint's condition is tested at one address.
#[derive(Clone, Debug, PartialEq)]
pub enum Test {
    Always,
    /// By the emulator, in its condition language.
    Machine(String),
    /// By the engine when the address is hit (the emulator cannot: Float
    /// or string values). The text says why.
    Host(Cond, String),
}

/// One address of a breakpoint.
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub addr: u16,
    pub test: Test,
}

/// A breakpoint on a source line.
#[derive(Clone, Debug, PartialEq)]
pub struct Breakpoint {
    pub id: u32,
    pub file: String,
    /// The line it stops at (the first line with code at or after the one
    /// asked for).
    pub line: u32,
    /// The line asked for.
    pub requested: u32,
    pub condition: Option<String>,
    pub enabled: bool,
    pub hits: u32,
    pub sites: Vec<Site>,
    /// Why it has no sites, or why its condition cannot be used.
    pub error: Option<String>,
}

/// What a data breakpoint watches for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Write,
    Read,
    ReadWrite,
}

impl Access {
    pub fn parse(s: &str) -> Option<Access> {
        Some(match s.to_ascii_lowercase().as_str() {
            "write" | "w" | "change" => Access::Write,
            "read" | "r" => Access::Read,
            "readwrite" | "rw" | "access" | "any" => Access::ReadWrite,
            _ => return None,
        })
    }
}

/// A data breakpoint: a variable's bytes (resolved where it was set).
#[derive(Clone, Debug, PartialEq)]
pub struct DataBreakpoint {
    pub id: u32,
    pub expr: String,
    pub access: Access,
    pub addr: u16,
    pub len: u16,
    pub type_name: String,
    pub enabled: bool,
    pub hits: u32,
    /// The bytes when set or at the last stop (for "old -> new").
    pub last: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    Into,
    Over,
    Out,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StopKind {
    Breakpoint { id: u32 },
    Data { id: u32, addr: u16, value: u8, write: bool, old: Vec<u8>, new: Vec<u8> },
    /// A step or a run to a line finished.
    Step,
    /// A stop the engine does not own (an address breakpoint of the
    /// host's): the host decides.
    Other(StopReason),
}

/// Where and why the machine stopped.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub kind: StopKind,
    /// The PC (for a data breakpoint, the instruction that accessed it).
    pub pc: u16,
    pub at: Option<SourceLoc>,
    /// Stopped inside a statement (a return from a step out, a data
    /// breakpoint), not at its start.
    pub mid_line: bool,
}

/// What the host does after an early stop.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Not a stop for anybody: run on.
    Resume,
    Stop(Stop),
}

#[derive(Clone, Debug, PartialEq)]
struct Stepping {
    kind: Option<StepKind>,
}

/// The debugger engine for one build.
#[derive(Default)]
pub struct Engine {
    info: Option<Arc<DebugInfo>>,
    bps: Vec<Breakpoint>,
    data: Vec<DataBreakpoint>,
    next_id: u32,
    step: Option<Stepping>,
    /// Bumped whenever [`Engine::machine_breakpoints`] or
    /// [`Engine::machine_watchpoints`] change: the host reinstalls them.
    pub generation: u64,
    /// Statement starts by address (addr, row index), skip functions
    /// removed, prologues skipped; built on demand.
    stmts: Vec<(u16, usize)>,
}

/// The language syntax of an address (C when unknown).
pub fn syntax_at(d: &DebugInfo, pc: u16) -> Syntax {
    let lang = d
        .line_at(Addr::flat(pc))
        .and_then(|r| d.files.get(r.file as usize))
        .map(|f| f.lang)
        .or_else(|| d.function_at(Addr::flat(pc)).map(|f| f.lang));
    Syntax::of(lang.unwrap_or(Lang::C))
}

/// The language syntax of a source file.
pub fn syntax_of_file(d: &DebugInfo, file: &str) -> Syntax {
    let lang = d.files.iter().find(|f| f.path == file).map(|f| f.lang);
    Syntax::of(lang.unwrap_or(if file.to_ascii_lowercase().ends_with(".bas") { Lang::Basic } else { Lang::C }))
}

/// A condition the emulator's parser takes as a whole, whatever it
/// starts with (`(HL == 5)` would be a memory read).
fn guard(c: &str) -> String {
    format!("(0 || {c})")
}

/// Merge two lists of machine breakpoints (the host's own and the
/// engine's): one per address, stopping when any of its conditions holds
/// (`None`: always).
pub fn merge_breakpoints(a: &[(u16, Option<String>)], b: &[(u16, Option<String>)]) -> Vec<(u16, Option<String>)> {
    let mut out: Vec<(u16, Option<Vec<String>>)> = Vec::new();
    for (addr, c) in a.iter().chain(b) {
        match out.iter_mut().find(|(x, _)| x == addr) {
            Some((_, conds)) => match (conds.as_mut(), c) {
                (Some(v), Some(c)) => v.push(c.clone()),
                _ => *conds = None,
            },
            None => out.push((*addr, c.clone().map(|c| vec![c]))),
        }
    }
    out.into_iter()
        .map(|(a, c)| (a, c.map(|v| if v.len() == 1 { v[0].clone() } else { v.iter().map(|c| guard(c)).collect::<Vec<_>>().join(" || ") })))
        .collect()
}

fn reg_name(r: FrameReg) -> &'static str {
    match r {
        FrameReg::Ix => "IX",
        FrameReg::Sp => "SP",
    }
}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }

    /// Use a build's debug information (None: no build). Breakpoints are
    /// kept by file and line and resolved again; data breakpoints are
    /// dropped (their addresses belong to the old build).
    pub fn set_debug_info(&mut self, info: Option<Arc<DebugInfo>>) {
        self.info = info;
        self.stmts.clear();
        self.data.clear();
        self.step = None;
        let bps = std::mem::take(&mut self.bps);
        for mut b in bps {
            self.resolve(&mut b);
            self.bps.push(b);
        }
        self.generation += 1;
    }

    pub fn debug_info(&self) -> Option<&Arc<DebugInfo>> {
        self.info.as_ref()
    }

    /// The source position of an address.
    pub fn location(&self, pc: u16) -> Option<SourceLoc> {
        let d = self.info.as_deref()?;
        let r = d.line_at(Addr::flat(pc))?;
        if r.line == 0 {
            return None;
        }
        Some(SourceLoc {
            file: d.files.get(r.file as usize)?.path.clone(),
            line: r.line,
            col: r.col,
            function: d.function_at(Addr::flat(pc)).map(|f| f.name.clone()),
        })
    }

    // ------------------------------------------------------------ breakpoints

    /// Resolve a breakpoint against the debug info: its line (or the next
    /// one with code, up to 50 lines on), its addresses and how each
    /// tests the condition.
    fn resolve(&self, b: &mut Breakpoint) {
        b.sites.clear();
        b.error = None;
        b.line = b.requested;
        let Some(d) = self.info.as_deref() else {
            b.error = Some("no build".into());
            return;
        };
        if d.file_id(&b.file).is_none() {
            b.error = Some(format!("{} is not part of the build", b.file));
            return;
        }
        let mut addrs = Vec::new();
        for line in b.requested..b.requested + 50 {
            addrs = d.breakpoints(&b.file, line);
            if !addrs.is_empty() {
                b.line = line;
                break;
            }
        }
        if addrs.is_empty() {
            b.error = Some(format!("no code at {}:{} or below", b.file, b.requested));
            return;
        }
        let syntax = syntax_of_file(d, &b.file);
        for a in addrs {
            // A line's first statement of a function stops after the
            // prologue (parameters are in their homes there).
            let mut addr = a.addr;
            if let Some(f) = d.function_at(a)
                && f.entry == a
                && let Some(p) = f.prologue_end
            {
                addr = p.addr;
            }
            let test = match b.condition.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                None => Test::Always,
                Some(text) => match expr::compile(d, text, syntax, Addr::flat(addr)) {
                    Ok(c) => match c.lower() {
                        Lowered::Machine(s) => Test::Machine(s),
                        Lowered::Host(why) => Test::Host(c, why),
                    },
                    Err(e) => {
                        b.error = Some(format!("condition: {e}"));
                        b.sites.clear();
                        return;
                    }
                },
            };
            if !b.sites.iter().any(|s| s.addr == addr) {
                b.sites.push(Site { addr, test });
            }
        }
    }

    /// Add a breakpoint at `file:line` (the first line with code at or
    /// below it), stopping when `condition` holds. Returns its id; an
    /// error if the line has no code or the condition is wrong.
    pub fn add_breakpoint(&mut self, file: &str, line: u32, condition: Option<&str>) -> Result<u32, String> {
        self.next_id += 1;
        let mut b = Breakpoint {
            id: self.next_id,
            file: file.to_string(),
            line,
            requested: line,
            condition: condition.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()),
            enabled: true,
            hits: 0,
            sites: Vec::new(),
            error: None,
        };
        self.resolve(&mut b);
        if let Some(e) = &b.error {
            return Err(e.clone());
        }
        // One breakpoint per line: a second one replaces the condition.
        if let Some(old) = self.bps.iter_mut().find(|o| o.file == b.file && o.line == b.line) {
            old.condition = b.condition;
            old.sites = b.sites;
            old.enabled = true;
            self.generation += 1;
            return Ok(old.id);
        }
        let id = b.id;
        self.bps.push(b);
        self.generation += 1;
        Ok(id)
    }

    /// Change a breakpoint's condition (None or "" removes it).
    pub fn set_condition(&mut self, id: u32, condition: Option<&str>) -> Result<(), String> {
        let i = self.bps.iter().position(|b| b.id == id).ok_or("no such breakpoint")?;
        let mut b = self.bps[i].clone();
        b.condition = condition.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
        self.resolve(&mut b);
        if let Some(e) = &b.error {
            return Err(e.clone());
        }
        self.bps[i] = b;
        self.generation += 1;
        Ok(())
    }

    pub fn set_enabled(&mut self, id: u32, on: bool) {
        if let Some(b) = self.bps.iter_mut().find(|b| b.id == id) {
            b.enabled = on;
            self.generation += 1;
        }
        if let Some(b) = self.data.iter_mut().find(|b| b.id == id) {
            b.enabled = on;
            self.generation += 1;
        }
    }

    /// Remove a breakpoint or data breakpoint.
    pub fn remove(&mut self, id: u32) -> bool {
        let n = self.bps.len() + self.data.len();
        self.bps.retain(|b| b.id != id);
        self.data.retain(|b| b.id != id);
        let removed = n != self.bps.len() + self.data.len();
        if removed {
            self.generation += 1;
        }
        removed
    }

    /// A breakpoint on this line removed, or one added (the editor's
    /// gutter click). Returns the id added.
    pub fn toggle(&mut self, file: &str, line: u32) -> Result<Option<u32>, String> {
        if let Some(b) = self.bps.iter().find(|b| b.file == file && (b.line == line || b.requested == line)) {
            let id = b.id;
            self.remove(id);
            return Ok(None);
        }
        self.add_breakpoint(file, line, None).map(Some)
    }

    pub fn clear(&mut self) {
        self.bps.clear();
        self.data.clear();
        self.generation += 1;
    }

    pub fn breakpoints(&self) -> &[Breakpoint] {
        &self.bps
    }

    pub fn data_breakpoints(&self) -> &[DataBreakpoint] {
        &self.data
    }

    /// The breakpoint stopping at a line.
    pub fn breakpoint_at(&self, file: &str, line: u32) -> Option<&Breakpoint> {
        self.bps.iter().find(|b| b.file == file && b.line == line)
    }

    /// Watch a variable (or any lvalue: `grid[3][4]`, `p->hp`) for
    /// writes or reads, resolved in the frame the machine is stopped in.
    pub fn add_data_breakpoint(&mut self, text: &str, access: Access, m: &Machine) -> Result<u32, String> {
        let d = self.info.as_deref().ok_or("no build")?;
        let r = regs(m);
        let mem = |a: u16| m.peek(a);
        let scope = expr::Scope { regs: r, mem: &mem, outer: false };
        let (addr, len, ty) = expr::address_of(d, text, syntax_at(d, r.pc), &scope)?;
        let last = (0..len).map(|i| m.peek(addr.wrapping_add(i))).collect();
        self.next_id += 1;
        self.data.push(DataBreakpoint {
            id: self.next_id,
            expr: text.trim().to_string(),
            access,
            addr,
            len,
            type_name: expr::type_name(d, &ty),
            enabled: true,
            hits: 0,
            last,
        });
        self.generation += 1;
        Ok(self.next_id)
    }

    /// The execution breakpoints the machine needs: (address, condition
    /// in its language). `None`: stop always (no condition, or one the
    /// engine tests). Several breakpoints at one address are OR-ed.
    pub fn machine_breakpoints(&self) -> Vec<(u16, Option<String>)> {
        let list: Vec<(u16, Option<String>)> = self
            .bps
            .iter()
            .filter(|b| b.enabled)
            .flat_map(|b| {
                b.sites.iter().map(|s| {
                    (
                        s.addr,
                        match &s.test {
                            Test::Machine(t) => Some(t.clone()),
                            _ => None,
                        },
                    )
                })
            })
            .collect();
        merge_breakpoints(&list, &[])
    }

    /// The watchpoints the machine needs.
    pub fn machine_watchpoints(&self) -> Vec<Watchpoint> {
        let mut out = Vec::new();
        for b in self.data.iter().filter(|b| b.enabled) {
            let end = b.addr.saturating_add(b.len.max(1) - 1);
            if matches!(b.access, Access::Write | Access::ReadWrite) {
                out.push(Watchpoint::memory(WatchKind::Write, b.addr, end));
            }
            if matches!(b.access, Access::Read | Access::ReadWrite) {
                out.push(Watchpoint::memory(WatchKind::Read, b.addr, end));
            }
        }
        out
    }

    /// Install the breakpoints and watchpoints on a machine that has none
    /// of its own (replacing what it has).
    pub fn install(&self, m: &mut Machine) {
        let bps = self.machine_breakpoints();
        let pcs: Vec<u16> = bps.iter().map(|(a, _)| *a).collect();
        m.clear_breakpoint_conditions();
        m.set_breakpoints(&pcs);
        for (a, c) in &bps {
            let _ = m.set_breakpoint_condition(*a, c.as_deref());
        }
        m.set_watchpoints(&self.machine_watchpoints());
    }

    // ------------------------------------------------------------ stepping

    /// Statement starts the steps stop at: user code only (functions
    /// marked `skip`, the runtime and the Kit, are stepped over), a
    /// function's first statement moved past its prologue.
    fn statements(&mut self) -> &[(u16, usize)] {
        if self.stmts.is_empty()
            && let Some(d) = self.info.as_deref()
        {
            let mut v: Vec<(u16, usize)> = Vec::new();
            for (i, r) in d.lines.iter().enumerate() {
                if !r.is_stmt() || r.line == 0 {
                    continue;
                }
                let f = d.function_at(r.start);
                if f.is_some_and(|f| f.skip) {
                    continue;
                }
                let mut addr = r.start.addr;
                if let Some(f) = f
                    && let Some(p) = f.prologue_end
                    && f.entry.addr <= addr
                    && addr < p.addr
                {
                    addr = p.addr;
                }
                if !v.iter().any(|(a, _)| *a == addr) {
                    v.push((addr, i));
                }
            }
            v.sort();
            self.stmts = v;
        }
        &self.stmts
    }

    /// The frame's canonical frame address (where its return address is)
    /// at `pc`, from the unwind table.
    fn cfa(d: &DebugInfo, pc: u16, r: &Regs) -> Option<u16> {
        let a = Addr::flat(pc);
        let u = d.unwind.iter().find(|u| u.start.contains(u.len, a))?;
        let base = match u.cfa_reg {
            FrameReg::Ix => r.ix,
            FrameReg::Sp => r.sp,
        };
        Some(base.wrapping_add(u.cfa_off as u16))
    }

    fn cfa_text(d: &DebugInfo, pc: u16) -> Option<String> {
        let a = Addr::flat(pc);
        let u = d.unwind.iter().find(|u| u.start.contains(u.len, a))?;
        Some(if u.cfa_off < 0 {
            format!("{} - {}", reg_name(u.cfa_reg), u.cfa_off.unsigned_abs())
        } else {
            format!("{} + {}", reg_name(u.cfa_reg), u.cfa_off)
        })
    }

    /// Start a step by source line. The host then runs the machine and
    /// gives its stops to [`Engine::on_stop`].
    pub fn begin_step(&mut self, m: &mut Machine, kind: StepKind) -> Result<(), String> {
        let info = self.info.clone().ok_or("no build: step by instruction instead")?;
        let d = &*info;
        let r = regs(m);
        let pc = r.pc;
        let here = Addr::flat(pc);
        let row = d.line_at(here).cloned();
        let func = d.function_at(here).map(|f| f.entry);
        let site = row.as_ref().and_then(|r| r.inline);
        // Does a row's inline chain include `site`?
        let within = |k: Option<u32>, s: u32| {
            let mut k = k;
            for _ in 0..64 {
                match k {
                    Some(x) if x == s => return true,
                    Some(x) => k = d.inline_sites.get(x as usize).and_then(|i| i.parent),
                    None => return false,
                }
            }
            false
        };
        let points: Vec<(u16, Option<Condition>)> = match kind {
            StepKind::Into | StepKind::Over => {
                let cfa_now = Self::cfa(d, pc, &r);
                let stmts = self.statements().to_vec();
                let mut v = Vec::with_capacity(stmts.len());
                for (a, i) in stmts {
                    let rr = &d.lines[i];
                    // This line's statements (a `for` line's condition and
                    // increment, a loop on one line) run on in this frame:
                    // only a deeper call (recursion, stepping into) stops
                    // on them.
                    let same_line = row.as_ref().is_some_and(|cur| {
                        rr.file == cur.file && rr.line == cur.line && d.function_at(Addr::flat(a)).map(|f| f.entry) == func
                    });
                    if same_line {
                        if kind == StepKind::Into
                            && let (Some(t), Some(c)) = (Self::cfa_text(d, a), cfa_now)
                        {
                            v.push((a, Some(Condition::parse(&format!("{t} < {c}"))?)));
                        }
                        continue;
                    }
                    let cond = match kind {
                        StepKind::Into => None,
                        _ => {
                            let text = match (Self::cfa_text(d, a), cfa_now) {
                                (Some(t), Some(c)) => format!("{t} >= {c}"),
                                (Some(t), None) => format!("{t} >= {}", r.sp),
                                (None, Some(c)) => format!("SP > {c}"),
                                (None, None) => format!("SP >= {}", r.sp),
                            };
                            Some(Condition::parse(&text)?)
                        }
                    };
                    v.push((a, cond));
                }
                v
            }
            StepKind::Out => {
                if let Some(s) = site {
                    // Out of an inlined routine: the next statement of
                    // this frame outside it.
                    let cfa_now = Self::cfa(d, pc, &r);
                    let stmts = self.statements().to_vec();
                    let mut v = Vec::new();
                    for (a, i) in stmts {
                        if within(d.lines[i].inline, s) {
                            continue;
                        }
                        let text = match (Self::cfa_text(d, a), cfa_now) {
                            (Some(t), Some(c)) => format!("{t} >= {c}"),
                            (Some(t), None) => format!("{t} >= {}", r.sp),
                            (None, Some(c)) => format!("SP > {c}"),
                            (None, None) => format!("SP >= {}", r.sp),
                        };
                        v.push((a, Some(Condition::parse(&text)?)));
                    }
                    v
                } else {
                    let mem = |a: u16| m.peek(a);
                    let frames = d.unwind(&r, &mem);
                    let caller = frames.iter().find(|f| f.pc != pc || f.sp != r.sp).ok_or("this is the outermost frame: nothing to return to")?;
                    vec![(caller.pc, Some(Condition::parse(&format!("SP >= {}", caller.sp))?))]
                }
            }
        };
        if points.is_empty() {
            return Err("no source lines to step to".into());
        }
        m.run_to_points(&points, true);
        self.step = Some(Stepping { kind: Some(kind) });
        Ok(())
    }

    /// Run until a line is reached (run to cursor). Interrupt routines are
    /// not skipped: the line may be in one.
    pub fn run_to_line(&mut self, m: &mut Machine, file: &str, line: u32) -> Result<u32, String> {
        let d = self.info.clone().ok_or("no build")?;
        let mut found = (line, Vec::new());
        for l in line..line + 50 {
            let a = d.breakpoints(file, l);
            if !a.is_empty() {
                found = (l, a);
                break;
            }
        }
        if found.1.is_empty() {
            return Err(format!("no code at {file}:{line} or below"));
        }
        let points: Vec<(u16, Option<Condition>)> = found
            .1
            .iter()
            .map(|a| {
                let mut addr = a.addr;
                if let Some(f) = d.function_at(*a)
                    && f.entry == *a
                    && let Some(p) = f.prologue_end
                {
                    addr = p.addr;
                }
                (addr, None)
            })
            .collect();
        m.run_to_points(&points, false);
        self.step = Some(Stepping { kind: None });
        Ok(found.0)
    }

    /// A step or run to a line is in progress.
    pub fn stepping(&self) -> bool {
        self.step.is_some()
    }

    /// Abandon a step.
    pub fn cancel_step(&mut self, m: &mut Machine) {
        if self.step.take().is_some() {
            m.cancel_step();
        }
    }

    // ------------------------------------------------------------ stops

    /// Classify an early stop of `run_frame` (`FrameStatus::breakpoint`).
    /// A breakpoint whose condition the engine tests and that does not
    /// hold resumes; a stop the engine does not own is `Other` (the host's
    /// own breakpoint; a step in progress is kept).
    pub fn on_stop(&mut self, m: &mut Machine) -> Verdict {
        let Some(reason) = m.stop_reason() else { return Verdict::Resume };
        let stop = |kind, pc, at, mid_line| Verdict::Stop(Stop { kind, pc, at, mid_line });
        match reason {
            StopReason::Step { pc } => {
                let Some(s) = self.step.take() else { return stop(StopKind::Other(reason), pc, self.location(pc), false) };
                let mid = s.kind == Some(StepKind::Out) && !self.is_statement(pc);
                stop(StopKind::Step, pc, self.location(pc), mid)
            }
            StopReason::Breakpoint { pc } => {
                let r = regs(m);
                let mem = |a: u16| m.peek(a);
                let cpu = m.cpu();
                let mut hit = None;
                let mut mine = false;
                for b in self.bps.iter().filter(|b| b.enabled) {
                    for s in b.sites.iter().filter(|s| s.addr == pc) {
                        mine = true;
                        let holds = match &s.test {
                            Test::Always => true,
                            Test::Machine(t) => {
                                Condition::parse(t).map(|c| c.value(cpu, &mem, m.frame_tstate(), m.frame_count()) != 0).unwrap_or(true)
                            }
                            Test::Host(c, _) => c.eval(&r, &mem).unwrap_or(true),
                        };
                        if holds && hit.is_none() {
                            hit = Some(b.id);
                        }
                    }
                }
                match hit {
                    Some(id) => {
                        if let Some(b) = self.bps.iter_mut().find(|b| b.id == id) {
                            b.hits += 1;
                        }
                        self.cancel_step(m);
                        stop(StopKind::Breakpoint { id }, pc, self.location(pc), false)
                    }
                    // Ours, and no condition holds: run on (unless the host
                    // has a breakpoint here too: it checks `Other`).
                    None if mine => Verdict::Resume,
                    None => stop(StopKind::Other(reason), pc, self.location(pc), false),
                }
            }
            StopReason::Watch { kind, address, value, pc } => {
                let write = kind == WatchKind::Write;
                let found = self.data.iter_mut().find(|b| {
                    b.enabled
                        && address.wrapping_sub(b.addr) < b.len.max(1)
                        && match b.access {
                            Access::Write => write,
                            Access::Read => kind == WatchKind::Read,
                            Access::ReadWrite => matches!(kind, WatchKind::Read | WatchKind::Write),
                        }
                });
                match found {
                    Some(b) => {
                        b.hits += 1;
                        let new: Vec<u8> = (0..b.len).map(|i| m.peek(b.addr.wrapping_add(i))).collect();
                        let old = std::mem::replace(&mut b.last, new.clone());
                        let id = b.id;
                        self.cancel_step(m);
                        stop(StopKind::Data { id, addr: address, value, write, old, new }, pc, self.location(pc), true)
                    }
                    None => stop(StopKind::Other(reason), pc, self.location(pc), true),
                }
            }
        }
    }

    fn is_statement(&self, pc: u16) -> bool {
        self.info.as_deref().is_some_and(|d| d.line_at(Addr::flat(pc)).is_some_and(|r| r.is_stmt() && r.start.addr == pc))
    }

    /// Run up to `frames` frames, stopping at the engine's breakpoints,
    /// data breakpoints and step targets (for hosts with no breakpoints of
    /// their own: install with [`Engine::install`] first). `None`: the
    /// frames ran out.
    pub fn run(&mut self, m: &mut Machine, frames: u32) -> Option<Stop> {
        for _ in 0..frames {
            loop {
                let st = m.run_frame();
                if !st.breakpoint {
                    break;
                }
                match self.on_stop(m) {
                    Verdict::Resume => continue,
                    Verdict::Stop(s) => return Some(s),
                }
            }
        }
        None
    }

    /// Function entries for the profiler's call tree
    /// (`zx::PerfConfig::entries`).
    pub fn entries(&self) -> Vec<u16> {
        let Some(d) = self.info.as_deref() else { return Vec::new() };
        let mut v: Vec<u16> = d.functions.iter().map(|f| f.entry.addr).collect();
        v.sort();
        v.dedup();
        v
    }

    // ------------------------------------------------------------ step back

    /// Step back by line: the last statement start (as stepping into
    /// stops) executed before instruction `until`, found by running `m`
    /// from the state it holds (a saved state from before) up to there.
    /// Returns that instruction count, for `go_to_instruction`; `None` if
    /// there is none between the state and `until` (try an older state).
    /// `from` is the line stepped back from: its other statements are
    /// passed over, as stepping forward does.
    pub fn last_statement_before(&mut self, m: &mut Machine, until: u64, from: Option<&SourceLoc>, from_sp: u16) -> Option<u64> {
        let info = self.info.clone()?;
        let d = &*info;
        let mut map = vec![0u64; 1024];
        for (a, _) in self.statements() {
            map[(*a >> 6) as usize] |= 1 << (*a & 63);
        }
        let mut best = None;
        // (Statements of skip functions, the runtime's and the Kit's, are
        // not in the map; an interrupt routine written in C would be
        // stepped back into: DESIGN.md lists the limits.)
        while m.instruction_count() < until {
            let pc = m.cpu().pc;
            if map[(pc >> 6) as usize] & (1 << (pc & 63)) != 0 {
                let same = from.is_some_and(|f| {
                    d.line_at(Addr::flat(pc)).is_some_and(|r| {
                        d.files.get(r.file as usize).is_some_and(|x| x.path == f.file) && r.line == f.line
                    }) && m.cpu().sp == from_sp
                });
                if !same {
                    best = Some(m.instruction_count());
                }
            }
            m.step_instruction();
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_keeps_conditions_whole() {
        let c = Condition::parse(&guard("HL == 5")).unwrap();
        let mut m = Machine::new_boxed(zx::Model::Spectrum48k);
        m.cpu_mut().hl = 5;
        assert_eq!(c.value(m.cpu(), &|_| 0, 0, 0), 1);
        m.cpu_mut().hl = 6;
        assert_eq!(c.value(m.cpu(), &|_| 0, 0, 0), 0);
    }
}
