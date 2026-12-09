//! Running tests: build the project once, load it into a fresh machine of
//! its model (the tape, through the ROM loader with fast loading, up to
//! the entry point), keep that as the clean state, and run every test
//! from it (after its file's `[setup]`). Each test starts at the same
//! place in a frame, so its T-states are reproducible.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use zx::{Machine, Model};
use zx_pack::ProjectFailure;
use zxc::project::ProjectBuild;

use crate::call::{self, CallSpec, End, Reg, align_to_frame, bitmap_offset, hex_bytes};
use crate::function::{self, FunctionCall};
use crate::input::{self, Data, Num};
use crate::ocr;
use crate::project::ProjectFiles;
use crate::spec::{self, Font, Pattern, ScreenExpect, Stop, TestFile, TestSpec, TextKind};
use crate::symbols::{Symbols, near_label};

/// Frames allowed for loading the tape up to the entry point.
const MAX_LOAD_FRAMES: u32 = 4000;
/// Frames a machine runs before an image is poked in (the ROM is ready).
const BOOT_FRAMES: u32 = 160;

/// How the program gets into the machine.
#[derive(Clone, Debug)]
enum Load {
    /// A .tap, loaded through the ROM (fast loading) up to `entry`.
    Tape(Vec<u8>),
    /// Bytes poked into a booted machine.
    Image(Vec<(u16, Vec<u8>)>),
}

/// The program under test.
#[derive(Clone, Debug)]
pub struct Program {
    /// The project's title (or name).
    pub title: String,
    pub model: Model,
    pub symbols: Symbols,
    pub entry: Option<u16>,
    /// The built project (`zxc::project`, the build path of the studio
    /// and the AI tools): the assembled text with the origin of every line
    /// (where labels are defined), the assembly and the `.fdbg` debug info
    /// (`project.build.debug`: C functions, variables, source lines).
    /// `None` for an image from elsewhere.
    pub project: Option<ProjectBuild>,
    pub build_ms: f64,
    load: Load,
}

impl Program {
    /// Build the project from its `ferrite-game.toml` (the current
    /// sources, asm and C; a `.tap` only, no turbo).
    pub fn build(project: &dyn ProjectFiles) -> Result<Program, ProjectFailure> {
        let t0 = Instant::now();
        let read = |p: &str| project.read(p);
        let mut manifest = zx_pack::read_manifest(&read)?;
        manifest.formats = vec![zx_pack::Format::Tap];
        manifest.turbo = None;
        // (tests call C functions by name: every one is kept, M12a)
        let built = zxc::project::build_project_for_calls(&manifest, &read, &|d| project.list(d))?;
        let tape = built.output.files.first().map(|f| f.data.clone()).unwrap_or_default();
        Ok(Program {
            title: manifest.title.clone().unwrap_or_else(|| manifest.name.clone()),
            model: match manifest.model {
                zx_pack::Target::Spectrum128k => Model::Spectrum128k,
                _ => Model::Spectrum48k,
            },
            symbols: Symbols::new(built.output.symbols.clone()),
            entry: built.output.entry,
            project: Some(built),
            build_ms: t0.elapsed().as_secs_f64() * 1000.0,
            load: Load::Tape(tape),
        })
    }

    /// Code already assembled (a compiler's output): the bytes are poked
    /// into a machine that has booted to BASIC (on 128K models with the
    /// 48K ROM paged, as for a program started from BASIC).
    pub fn from_image(title: &str, model: Model, chunks: Vec<(u16, Vec<u8>)>, symbols: Vec<(String, u16)>) -> Program {
        Program {
            title: title.to_string(),
            model,
            symbols: Symbols::new(symbols),
            entry: None,
            project: None,
            build_ms: 0.0,
            load: Load::Image(chunks),
        }
    }

    /// The `;@` contract of routine `name` (in the project's asm, the
    /// Kit's modules or the runtime).
    pub fn contract(&self, name: &str) -> Option<zxc_contract::Contract> {
        let p = self.project.as_ref()?;
        zxc_contract::parse_source(&p.build.asm).contracts.into_iter().find(|c| c.name == name)
    }

    /// Where a global label is defined: (file, 1-based line).
    pub fn locate(&self, label: &str) -> Option<(String, usize)> {
        let p = self.project.as_ref()?;
        let global = label.split(['+', '-']).next()?.trim();
        let global = global.split('.').next()?;
        let line = crate::routines::label_line(&p.build.asm, global)?;
        p.origin(line)
    }
}

/// What to run.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Only tests whose name or routine contains this (case-insensitive).
    pub filter: Option<String>,
    /// Keep the completed setup and resolved arguments for interactive debugging.
    pub debug_fixtures: bool,
    /// Only this test file (`tests/maths.toml` or `maths.toml`).
    pub file: Option<String>,
    /// Write PNG snapshots that are missing or differ, instead of failing.
    pub update_snapshots: bool,
    pub cancel: Option<Arc<AtomicBool>>,
}

/// The build and setup of the recorded run. Tests in a file share its RAM image.
#[derive(Clone, Debug)]
pub struct DebugFixture {
    setup: Arc<Vec<u8>>,
    call: CallSpec,
}

impl DebugFixture {
    /// Restore file setup, typed arguments, stack and entry PC without running an instruction.
    pub fn restore(&self, m: &mut Machine) -> Result<(), String> {
        m.load_state(&self.setup)?;
        call::prepare(m, &self.call)?;
        Ok(())
    }
}

/// The result of one test.
#[derive(Clone, Debug, Default)]
pub struct TestResult {
    pub fixture: Option<DebugFixture>,
    pub file: String,
    pub line: usize,
    pub name: String,
    /// The routine as written in the test.
    pub routine: String,
    pub address: Option<u16>,
    /// Where the routine is defined (file, line).
    pub source: Option<(String, usize)>,
    pub passed: bool,
    pub tstates: Option<u64>,
    pub max_cost: Option<u64>,
    pub end: Option<End>,
    /// What did not match (expected vs actual), one line each.
    pub failures: Vec<String>,
    /// Remarks that are not failures (a snapshot written).
    pub notes: Vec<String>,
}

/// The result of a run.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub debug_info: Option<Arc<zxc_debug::DebugInfo>>,
    pub title: String,
    pub model: Option<Model>,
    /// The project did not build.
    pub build_error: Option<ProjectFailure>,
    /// The test files run.
    pub files: Vec<String>,
    pub results: Vec<TestResult>,
    pub build_ms: f64,
    pub load_ms: f64,
    pub total_ms: f64,
    pub cancelled: bool,
}

impl Report {
    pub fn passed(&self) -> usize {
        self.results.iter().filter(|r| r.passed).count()
    }

    pub fn failed(&self) -> usize {
        self.results.len() - self.passed()
    }

    /// Everything ran and passed (no tests at all counts as passing).
    pub fn ok(&self) -> bool {
        self.build_error.is_none() && !self.cancelled && self.failed() == 0
    }

    /// One summary line.
    pub fn summary(&self) -> String {
        if let Some(e) = &self.build_error {
            return format!("build failed: {}", e.message);
        }
        if self.results.is_empty() {
            return "no tests (write tests/*.toml: see the tests section of the docs)".into();
        }
        let n = self.results.len();
        format!(
            "{n} test{} in {} file{}: {} passed, {} failed{} ({:.0} ms: build {:.0}, load {:.0})",
            if n == 1 { "" } else { "s" },
            self.files.len(),
            if self.files.len() == 1 { "" } else { "s" },
            self.passed(),
            self.failed(),
            if self.cancelled { ", cancelled" } else { "" },
            self.total_ms,
            self.build_ms,
            self.load_ms,
        )
    }

    /// The compact text report (command line, AI designer): the summary,
    /// a line per test (passes listed up to `max_passes`), and the
    /// differences of each failure.
    pub fn text(&self, max_passes: usize) -> String {
        let mut s = format!("{}: {}\n", self.title, self.summary());
        if let Some(e) = &self.build_error {
            for x in e.errors.iter().take(20) {
                let _ = writeln!(s, "  {}:{}:{}: {}", x.file, x.line, x.column, x.message);
            }
            return s;
        }
        let passes = self.passed();
        let mut shown = 0;
        for r in &self.results {
            let cost = match (r.tstates, r.max_cost) {
                (Some(t), Some(m)) => format!("  {t} T (max {m})"),
                (Some(t), None) => format!("  {t} T"),
                _ => String::new(),
            };
            if r.passed {
                if passes <= max_passes || shown < max_passes {
                    let _ = writeln!(s, "ok    {}  {}{cost}", r.file, r.name);
                    shown += 1;
                }
                continue;
            }
            let _ = writeln!(s, "FAIL  {}:{}  {}{cost}", r.file, r.line, r.name);
            for f in &r.failures {
                for (i, l) in f.lines().enumerate() {
                    let _ = writeln!(s, "{}{l}", if i == 0 { "      " } else { "        " });
                }
            }
            for n in &r.notes {
                let _ = writeln!(s, "      ({n})");
            }
        }
        if passes > shown {
            let _ = writeln!(s, "ok    ... and {} more passing test{}", passes - shown, if passes - shown == 1 { "" } else { "s" });
        }
        for r in self.results.iter().filter(|r| r.passed && !r.notes.is_empty()) {
            for n in &r.notes {
                let _ = writeln!(s, "note  {}: {n}", r.name);
            }
        }
        s
    }
}

/// Build the project and run its tests.
pub fn run_project(project: &dyn ProjectFiles, opts: &Options) -> Report {
    let t0 = Instant::now();
    let mut report = Report::default();
    let program = match Program::build(project) {
        Ok(p) => p,
        Err(e) => {
            report.title = zx_pack::read_manifest(&|p| project.read(p))
                .map(|m| m.title.unwrap_or(m.name))
                .unwrap_or_else(|_| "project".into());
            report.build_error = Some(e);
            report.total_ms = t0.elapsed().as_secs_f64() * 1000.0;
            return report;
        }
    };
    let files: Vec<TestFile> = project
        .test_files()
        .into_iter()
        .filter(|f| opts.file.as_deref().is_none_or(|w| f == w || f.ends_with(&format!("/{w}")) || f.trim_start_matches("tests/") == w))
        .map(|f| match project.read(&f) {
            Ok(bytes) => spec::parse(&f, &String::from_utf8_lossy(&bytes)),
            Err(e) => TestFile { path: f.clone(), error: Some((1, e.to_string())), ..Default::default() },
        })
        .collect();
    let mut report = run_files(&program, &files, Some(project), opts);
    report.total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    report
}

/// Run parsed test files against a program (`project` reads and writes
/// PNG snapshots).
pub fn run_files(program: &Program, files: &[TestFile], project: Option<&dyn ProjectFiles>, opts: &Options) -> Report {
    let t0 = Instant::now();
    let mut runner = Runner::new(program);
    runner.cancel = opts.cancel.clone();
    runner.debug_fixtures = opts.debug_fixtures;
    let mut report = Report {
        debug_info: program.project.as_ref().filter(|_| opts.debug_fixtures).map(|p| Arc::new(p.build.debug.clone())),
        title: program.title.clone(),
        model: Some(program.model),
        build_ms: program.build_ms,
        ..Default::default()
    };
    let filter = opts.filter.as_ref().map(|f| f.trim().to_ascii_lowercase()).filter(|f| !f.is_empty());
    for file in files {
        if let Some((line, e)) = &file.error {
            if filter.is_none() {
                report.files.push(file.path.clone());
                report.results.push(TestResult {
                    file: file.path.clone(),
                    line: *line,
                    name: "(the file)".into(),
                    failures: vec![format!("{}:{line}: {e}", file.path)],
                    ..Default::default()
                });
            }
            continue;
        }
        let tests: Vec<&TestSpec> = file
            .tests
            .iter()
            .filter(|t| {
                filter.as_ref().is_none_or(|f| {
                    t.name.to_ascii_lowercase().contains(f)
                        || t.routine.to_string().to_ascii_lowercase().contains(f)
                        || t.function.as_deref().is_some_and(|n| n.to_ascii_lowercase().contains(f))
                })
            })
            .collect();
        if tests.is_empty() {
            continue;
        }
        report.files.push(file.path.clone());
        let results = runner.run_file(file, &tests, project, opts.update_snapshots);
        report.results.extend(results);
        if runner.cancelled() {
            report.cancelled = true;
            break;
        }
    }
    report.load_ms = runner.load_ms;
    report.total_ms = t0.elapsed().as_secs_f64() * 1000.0 + program.build_ms;
    report
}

/// A machine per model, with its clean state.
pub struct Runner<'a> {
    debug_fixtures: bool,
    program: &'a Program,
    machines: HashMap<Model, (Machine, Result<Vec<u8>, String>)>,
    pub load_ms: f64,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl<'a> Runner<'a> {
    pub fn new(program: &'a Program) -> Runner<'a> {
        Runner { program, debug_fixtures: false, machines: HashMap::new(), load_ms: 0.0, cancel: None }
    }

    fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// The machine of `model` in its clean state.
    fn clean(&mut self, model: Model) -> Result<&mut Machine, String> {
        if !self.machines.contains_key(&model) {
            let t0 = Instant::now();
            let (m, state) = load(self.program, model, self.cancel.as_deref());
            self.load_ms += t0.elapsed().as_secs_f64() * 1000.0;
            self.machines.insert(model, (m, state));
        }
        let (m, state) = self.machines.get_mut(&model).expect("inserted");
        let state = state.as_ref().map_err(|e| e.clone())?;
        m.load_state(state)?;
        Ok(m)
    }

    /// Run some tests of one file (they share its model and setup).
    pub fn run_file(&mut self, file: &TestFile, tests: &[&TestSpec], project: Option<&dyn ProjectFiles>, update: bool) -> Vec<TestResult> {
        let model = file.model.unwrap_or(self.program.model);
        let program = self.program;
        let cancel = self.cancel.clone();
        // The file's starting state: the clean state after its setup.
        let start: Result<Vec<u8>, String> = match self.clean(model) {
            Err(e) => Err(e),
            Ok(m) => match &file.setup {
                None => Ok(m.save_state()),
                Some(s) => run_setup(m, program, s, cancel.clone()).map(|()| {
                    align_to_frame(m, &[]);
                    m.save_state()
                }),
            },
        };
        let start = start.map(Arc::new);
        let mut out = Vec::new();
        for t in tests {
            if self.cancelled() {
                break;
            }
            let mut r = TestResult {
                file: file.path.clone(),
                line: t.line,
                name: t.name.clone(),
                routine: t.function.clone().unwrap_or_else(|| t.routine.to_string()),
                max_cost: t.expect.max_cost,
                ..Default::default()
            };
            if let Num::Sym(s) = &t.routine {
                r.source = program.locate(s);
            }
            match &start {
                Err(e) => r.failures.push(if file.setup.is_some() && !e.starts_with("the game") { format!("setup: {e}") } else { e.clone() }),
                Ok(state) => {
                    let m = &mut self.machines.get_mut(&model).expect("loaded").0;
                    if let Err(e) = m.load_state(state) {
                        r.failures.push(e);
                    } else {
                        run_test(m, program, t, &mut r, project, update, cancel.clone(), self.debug_fixtures.then_some(state));
                    }
                }
            }
            r.passed = r.failures.is_empty();
            out.push(r);
        }
        out
    }
}

/// A fresh machine of `model` with the program loaded, and its state.
fn load(program: &Program, model: Model, cancel: Option<&AtomicBool>) -> (Machine, Result<Vec<u8>, String>) {
    let mut m = Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    let r = load_into(&mut m, program, cancel);
    let state = r.map(|prelude| {
        // A blank screen (black on white, as after CLS): no loader
        // messages or loading screen in the tests' pictures and text.
        for a in 0x4000..0x5800u16 {
            m.poke(a, 0);
        }
        for a in 0x5800..0x5B00u16 {
            m.poke(a, 0x38);
        }
        align_to_frame(&mut m, &prelude);
        m.save_state()
    });
    (m, state)
}

fn load_into(m: &mut Machine, program: &Program, cancel: Option<&AtomicBool>) -> Result<Vec<u8>, String> {
    let model = m.model();
    match &program.load {
        Load::Tape(tape) => {
            let entry = program.entry.ok_or("the build has no entry point")?;
            m.load_file("test.tap", tape)?;
            m.set_breakpoints(&[entry]);
            let mut reached = false;
            for _ in 0..MAX_LOAD_FRAMES {
                if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                    return Err("cancelled".into());
                }
                if m.run_frame().breakpoint && m.cpu().pc == entry {
                    reached = true;
                    break;
                }
            }
            m.set_breakpoints(&[]);
            if !reached {
                return Err(format!(
                    "the game did not reach its entry point {entry:04X} within {MAX_LOAD_FRAMES} frames of loading on the {}",
                    model.name()
                ));
            }
            // Silence on EAR from now on (a routine reading port FE must
            // not start the tape).
            m.tape_eject();
            Ok(Vec::new())
        }
        Load::Image(chunks) => {
            while m.frame_count() < BOOT_FRAMES as u64 {
                m.run_frame();
            }
            for (addr, data) in chunks {
                for (i, b) in data.iter().enumerate() {
                    m.poke(addr.wrapping_add(i as u16), *b);
                }
            }
            // The 128K models boot into their menu (ROM 0): page the 48K
            // BASIC ROM, bank 0, screen 0, as when BASIC runs a program.
            Ok(if matches!(model, Model::Spectrum16k | Model::Spectrum48k | Model::TimexTc2048) {
                Vec::new()
            } else {
                vec![0x01, 0xFD, 0x7F, 0x3E, 0x10, 0xED, 0x79] // LD BC,$7FFD : LD A,$10 : OUT (C),A
            })
        }
    }
}

fn run_setup(m: &mut Machine, program: &Program, s: &spec::Setup, cancel: Option<Arc<AtomicBool>>) -> Result<(), String> {
    let syms = &program.symbols;
    let regs = input::resolve_registers(&s.registers, syms, "setup.registers")?;
    let pokes = input::resolve_pokes(&s.memory, syms, "setup.memory")?;
    let sp = s.sp.as_ref().map(|n| n.address(syms).map_err(|e| format!("setup.sp: {e}"))).transpose()?;
    match &s.call {
        None => {
            let mut c = m.cpu().clone();
            for (r, v) in &regs {
                r.set(&mut c, *v);
            }
            if let Some(sp) = sp {
                c.sp = sp;
            }
            *m.cpu_mut() = c;
            for (at, b) in &pokes {
                for (i, x) in b.iter().enumerate() {
                    m.poke(at.wrapping_add(i as u16), *x);
                }
            }
            Ok(())
        }
        Some(routine) => {
            let addr = routine.address(syms).map_err(|e| format!("call: {e}"))?;
            let spec = CallSpec {
                routine: addr,
                registers: regs,
                pokes,
                sp,
                interrupts: false,
                max_tstates: s.max_tstates,
                breakpoints: Vec::new(),
                cancel,
                stack: Vec::new(),
                callee_pops: 0,
            };
            let c = call::call(m, &spec)?;
            if !c.returned() {
                return Err(format!("{routine}: {} after {} T-states (PC={:04X})", c.end.why(), c.tstates, c.after.pc));
            }
            Ok(())
        }
    }
}

/// Run one test on a machine in the file's starting state.
fn run_test(
    m: &mut Machine,
    program: &Program,
    t: &TestSpec,
    r: &mut TestResult,
    project: Option<&dyn ProjectFiles>,
    update: bool,
    cancel: Option<Arc<AtomicBool>>,
    debug_setup: Option<&Arc<Vec<u8>>>,
) {
    if let Some(e) = &t.error {
        r.failures.push(e.clone());
        return;
    }
    let syms = &program.symbols;
    // A compiled function: address, argument registers and result from
    // the build's IR and debug info.
    let func = match &t.function {
        None => None,
        Some(name) => {
            let prepared = (|| -> Result<FunctionCall, String> {
                let p = program.project.as_ref().ok_or("function tests need the project's build (C sources)")?;
                let args = t
                    .args
                    .iter()
                    .map(|(n, v)| v.resolve(syms).map(|x| (n.clone(), x)).map_err(|e| format!("args: {e}")))
                    .collect::<Result<Vec<_>, _>>()?;
                function::prepare(&p.build, name, &args)
            })();
            match prepared {
                Ok(fc) => {
                    r.source = fc.defined.clone().map(|(f, l)| (f, l as usize));
                    Some(fc)
                }
                Err(e) => {
                    r.failures.push(e);
                    return;
                }
            }
        }
    };
    // A routine's arguments through its `;@` contract.
    let mut routine_stack = Vec::new();
    let mut routine_regs = Vec::new();
    if func.is_none() && !t.args.is_empty() {
        let placed = (|| -> Result<_, String> {
            let Num::Sym(name) = &t.routine else { return Err("args need the routine's name".into()) };
            let c = program.contract(name).ok_or_else(|| format!("args: {name} has no ;@ contract"))?;
            let args = t
                .args
                .iter()
                .map(|(n, v)| v.resolve(syms).map(|x| (n.clone(), x)).map_err(|e| format!("args: {e}")))
                .collect::<Result<Vec<_>, _>>()?;
            function::place(&c, &args)
        })();
        match placed {
            Ok((regs, stack)) => (routine_regs, routine_stack) = (regs, stack),
            Err(e) => {
                r.failures.push(e);
                return;
            }
        }
    }
    let spec = (|| -> Result<CallSpec, String> {
        let routine = match &func {
            Some(fc) => fc.address,
            None => t.routine.address(syms).map_err(|e| format!("routine: {e}"))?,
        };
        let frame = m.model().frame_tstates() as u64;
        let max_tstates = t.max_tstates.or(t.expect.max_cost.map(|c| (c + frame).max(call::DEFAULT_FRAMES * frame)));
        let mut registers = input::resolve_registers(&t.registers, syms, "registers")?;
        if let Some(fc) = &func {
            registers.extend(fc.registers.iter().copied());
        }
        registers.extend(routine_regs.iter().copied());
        Ok(CallSpec {
            routine,
            registers,
            pokes: input::resolve_pokes(&t.memory, syms, "memory")?,
            sp: t.sp.as_ref().map(|n| n.address(syms).map_err(|e| format!("sp: {e}"))).transpose()?,
            interrupts: t.interrupts,
            max_tstates,
            breakpoints: t
                .breakpoints
                .iter()
                .map(|b| b.address(syms).map_err(|e| format!("breakpoints: {e}")))
                .collect::<Result<_, _>>()?,
            cancel,
            stack: func.as_ref().map_or(routine_stack.clone(), |fc| fc.stack.clone()),
            callee_pops: func.as_ref().map_or(0, |fc| fc.callee_pops),
        })
    })();
    let spec = match spec {
        Ok(s) => s,
        Err(e) => {
            r.failures.push(e);
            return;
        }
    };
    r.address = Some(spec.routine);
    if r.source.is_none() {
        r.source = syms
            .list()
            .iter()
            .find(|(n, v)| *v == spec.routine && !n.contains('.'))
            .and_then(|(n, _)| program.locate(n));
    }
    let c = match call::call(m, &spec) {
        Ok(c) => c,
        Err(e) => {
            r.failures.push(e);
            return;
        }
    };
    if let Some(setup) = debug_setup {
        r.fixture = Some(DebugFixture { setup: setup.clone(), call: spec });
    }
    r.tstates = Some(c.tstates);
    r.end = Some(c.end);
    let f = &mut r.failures;

    // How it ended.
    // An address with its label and, in compiled code or project asm, its
    // source line.
    let line_of = |pc: u16| program.project.as_ref().and_then(|p| function::source_line(&p.build, pc)).map(|(f, l)| format!("{f}:{l}"));
    let at = |pc: u16| {
        let what: Vec<String> = near_label(syms.list(), pc).into_iter().map(|l| l.to_string()).chain(line_of(pc)).collect();
        if what.is_empty() { format!("{pc:04X}") } else { format!("{pc:04X} ({})", what.join(", ")) }
    };
    let ended = match c.end {
        End::Returned => format!("it returned after {} T", c.tstates),
        End::Limit => format!("it did not return within {} T (stopped at {}): a loop that never ends, or raise max_tstates", c.limit, at(c.after.pc)),
        End::HaltDi => format!("it stopped at HALT with interrupts off at {} (interrupts = true if it waits for the frame)", at(c.after.pc.wrapping_sub(1))),
        End::Breakpoint => format!("it stopped at breakpoint {}", at(c.after.pc)),
        End::Cancelled => "cancelled".to_string(),
        e => format!("{} after {} T, PC={:04X}", e.why(), c.tstates, c.after.pc),
    };
    match &t.expect.stop {
        Stop::Returns if c.end != End::Returned => f.push(ended),
        Stop::NotReturns if c.end == End::Returned => f.push(format!("expected not to return, but {ended}")),
        Stop::Is(id) if c.end.id() != id => f.push(format!("expected stop = \"{id}\", but {ended}")),
        _ => {}
    }
    if c.end == End::Cancelled {
        return;
    }

    // Cost.
    if let Some(max) = t.expect.max_cost
        && c.tstates > max
    {
        f.push(format!("cost: {} T > max_cost {max} (+{} T, {:.0} %)", c.tstates, c.tstates - max, 100.0 * (c.tstates - max) as f64 / max.max(1) as f64));
    }

    // A function's result.
    if let Some(want) = &t.expect.result {
        match &func {
            None => f.push("expect.result: only for function tests (use registers for routines)".into()),
            Some(fc) => match (want.resolve(syms), fc.result_value(&c.after)) {
                (Err(e), _) => f.push(format!("expect.result: {e}")),
                (_, None) => f.push(format!("expect.result: {} returns nothing", fc.describe())),
                (Ok(w), Some(got)) if c.end == End::Returned => {
                    let bits = fc.result_bits();
                    let mask = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
                    if (w as u64) & mask != got & mask {
                        let signed = if bits < 64 && got >> (bits - 1) & 1 == 1 { got as i64 - (1i64 << bits) } else { got as i64 };
                        let shown = if w < 0 { signed.to_string() } else { got.to_string() };
                        f.push(format!("result: expected {w}, got {shown} ({})", fc.describe()));
                    }
                }
                _ => {}
            },
        }
    }

    // Registers and flags.
    for e in &t.expect.registers {
        let actual = e.reg.get(&c.after);
        let expected = match e.value.resolve(syms).and_then(|n| e.reg.value(n)) {
            Ok(v) => v,
            Err(err) => {
                f.push(format!("expect.{}: {err}", e.reg.name()));
                continue;
            }
        };
        let mask = e.mask.unwrap_or(0xFFFF);
        if actual & mask != expected & mask {
            f.push(reg_diff(e.reg, expected, actual, e.mask, e.value.label(), syms));
        }
    }
    if !t.expect.flags.is_empty() {
        let fl = c.after.af as u8;
        let wrong: Vec<&(u8, bool, String)> = t.expect.flags.iter().filter(|(b, set, _)| (fl >> b & 1 == 1) != *set).collect();
        if !wrong.is_empty() {
            let want: Vec<&str> = t.expect.flags.iter().map(|(_, _, s)| s.as_str()).collect();
            let got: Vec<String> = t.expect.flags.iter().map(|(b, _, s)| flag_now(*b, fl, s)).collect();
            f.push(format!("flags: expected {}, got {} (F={fl:02X}: {})", want.join(" "), got.join(" "), call::flags_text(fl)));
        }
    }

    // Memory.
    for (i, e) in t.expect.memory.iter().enumerate() {
        let addr = match e.address.address(syms) {
            Ok(a) => a,
            Err(err) => {
                f.push(format!("expect_memory[{i}].address: {err}"));
                continue;
            }
        };
        let want = match e.data.resolve(syms) {
            Ok(b) => b,
            Err(err) => {
                f.push(format!("expect_memory[{i}].{err}"));
                continue;
            }
        };
        let got: Vec<u8> = (0..want.len()).map(|k| m.peek(addr.wrapping_add(k as u16))).collect();
        let mask = e.mask.unwrap_or(0xFF);
        let bad: Vec<usize> = (0..want.len()).filter(|&k| want[k] & mask != got[k] & mask).collect();
        if bad.is_empty() {
            continue;
        }
        let name = match e.address.label() {
            Some(l) => format!("{l} ({addr:04X})"),
            None => near_label(syms.list(), addr).map_or(format!("{addr:04X}"), |l| format!("{addr:04X} ({l})")),
        };
        let masked = if e.mask.is_some() { format!(" (mask {mask:02X})") } else { String::new() };
        f.push(match &e.data {
            Data::Text(_) => format!("{name}: expected {:?}, got {:?}{masked}", String::from_utf8_lossy(&want), got.escape_ascii().to_string()),
            Data::Value { .. } => {
                let val = |b: &[u8]| if b.len() == 2 { b[0] as u32 | (b[1] as u32) << 8 } else { b[0] as u32 };
                let shown = e.data.describe().map(|d| format!(" = {d}")).unwrap_or_default();
                format!("{name}: expected {} ({}{shown}), got {} ({}){masked}", hex_bytes(&want), val(&want), hex_bytes(&got), val(&got))
            }
            Data::Bytes(_) if want.len() <= 16 => format!("{name}: expected {}, got {}{masked}", hex_bytes(&want), hex_bytes(&got)),
            Data::Bytes(_) => {
                let k = bad[0];
                let end = (k + 8).min(want.len());
                format!(
                    "{name}: {} of {} bytes differ{masked}; from +{k} ({:04X}): expected {}, got {}",
                    bad.len(),
                    want.len(),
                    addr.wrapping_add(k as u16),
                    hex_bytes(&want[k..end]),
                    hex_bytes(&got[k..end])
                )
            }
        });
    }

    // Screen text.
    let mut lines_cache: HashMap<String, Vec<String>> = HashMap::new();
    for (i, e) in t.expect.text.iter().enumerate() {
        let (key, extra) = match &e.font {
            None => (String::new(), Vec::new()),
            Some(Font::Linear(n)) | Some(Font::Planes(n)) => match n.address(syms) {
                Ok(a) => {
                    let planes = matches!(e.font, Some(Font::Planes(_)));
                    (format!("{planes}{a}"), vec![if planes { ocr::glyph_planes(m, a) } else { ocr::font_at(m, a) }])
                }
                Err(err) => {
                    f.push(format!("expect_text[{i}]: font: {err}"));
                    continue;
                }
            },
        };
        let lines = lines_cache.entry(key).or_insert_with(|| ocr::screen_text_with(m, &extra));
        let rows: Vec<(usize, &String)> = match e.row {
            Some(r) => vec![(r, &lines[r])],
            None => lines.iter().enumerate().collect(),
        };
        let found = rows.iter().any(|(_, l)| l.contains(&e.text));
        let ok = match e.kind {
            TextKind::Contains => found,
            TextKind::NotContains => !found,
            TextKind::Equals => rows.first().is_some_and(|(_, l)| l.trim_end() == e.text.trim_end()),
        };
        if ok {
            continue;
        }
        let place = e.row.map_or("on the screen".to_string(), |r| format!("in row {r}"));
        f.push(match e.kind {
            TextKind::Contains => format!("screen text: {:?} not found {place}{}", e.text, screen_excerpt(lines, e.row)),
            TextKind::NotContains => format!("screen text: {:?} found {place}{}", e.text, screen_excerpt(lines, e.row)),
            TextKind::Equals => format!("screen row {}: expected {:?}, got {:?}", e.row.unwrap_or(0), e.text, rows[0].1),
        });
    }

    // Screen regions.
    if !t.expect.screen.is_empty() {
        let scr = m.save_screen();
        for e in &t.expect.screen {
            check_screen(&scr, syms, e, f, &mut r.notes, project, update);
        }
    }
}

/// How flag bit `b` is now, in the notation the test used.
fn flag_now(b: u8, f: u8, written: &str) -> String {
    let set = f >> b & 1 == 1;
    if let Some((name, _)) = written.split_once('=') {
        return format!("{name}={}", set as u8);
    }
    let (on, off) = match b {
        6 => ("Z", "NZ"),
        0 => ("C", "NC"),
        7 => ("M", "P"),
        2 => ("PE", "PO"),
        _ => ("1", "0"),
    };
    (if set { on } else { off }).to_string()
}

fn reg_diff(reg: Reg, expected: u16, actual: u16, mask: Option<u16>, label: Option<&str>, syms: &Symbols) -> String {
    let fmt = |v: u16| {
        if reg.bits() == 8 {
            format!("{v:02X} ({v})")
        } else {
            format!("{v:04X} ({v})")
        }
    };
    let mut s = format!("{}: expected {}", reg.name(), fmt(expected));
    if let Some(l) = label {
        let _ = write!(s, " = {l}");
    }
    let _ = write!(s, ", got {}", fmt(actual));
    if reg.bits() == 16
        && actual >= 0x4000
        && let Some(l) = near_label(syms.list(), actual)
    {
        let _ = write!(s, " = {l}");
    }
    if reg == Reg::F || reg == Reg::AF {
        let _ = write!(s, " (flags {})", call::flags_text(actual as u8));
    }
    if let Some(m) = mask {
        let _ = write!(s, " (mask {m:X})");
    }
    s
}

/// A few rows of the screen text for a failure.
fn screen_excerpt(lines: &[String], row: Option<usize>) -> String {
    let rows: Vec<(usize, &String)> = match row {
        Some(r) => vec![(r, &lines[r])],
        None => lines.iter().enumerate().filter(|(_, l)| !l.trim().is_empty()).take(8).collect(),
    };
    if rows.is_empty() {
        return "; the screen has no text".into();
    }
    let mut s = String::from("; the screen reads:");
    for (i, l) in rows {
        let _ = write!(s, "\n{i:2}|{l}");
    }
    s
}

#[allow(clippy::too_many_arguments)]
fn check_screen(
    scr: &[u8],
    syms: &Symbols,
    e: &ScreenExpect,
    f: &mut Vec<String>,
    notes: &mut Vec<String>,
    project: Option<&dyn ProjectFiles>,
    update: bool,
) {
    let place = e.describe();
    let compare = |what: &str, want: &Pattern, got: &[u8], at: &dyn Fn(usize) -> String| -> Option<String> {
        let wanted: Vec<u8> = match want {
            Pattern::All(n) => match n.resolve(syms) {
                Ok(b) if (-128..=255).contains(&b) => vec![b as u8; got.len()],
                Ok(b) => return Some(format!("screen {what} ({place}): {n} = {b} is not a byte")),
                Err(e) => return Some(format!("screen {what} ({place}): {e}")),
            },
            Pattern::Bytes(b) => b.clone(),
        };
        if wanted.len() != got.len() {
            return Some(format!("screen {what} ({place}): {} bytes given for a region of {} bytes", wanted.len(), got.len()));
        }
        let bad: Vec<usize> = (0..got.len()).filter(|&k| wanted[k] != got[k]).collect();
        let k = *bad.first()?;
        Some(if got.len() <= 16 {
            format!("screen {what} ({place}): expected {}, got {}", hex_bytes(&wanted), hex_bytes(got))
        } else {
            format!(
                "screen {what} ({place}): {} of {} bytes differ; first at {}: expected {:02X}, got {:02X}",
                bad.len(),
                got.len(),
                at(k),
                wanted[k],
                got[k]
            )
        })
    };
    let (cx0, cx1, cy0, cy1) = (e.x / 8, (e.x + e.w - 1) / 8, e.y / 8, (e.y + e.h - 1) / 8);
    if let Some(want) = &e.attrs {
        let cols = cx1 - cx0 + 1;
        let got: Vec<u8> = (cy0..=cy1).flat_map(|y| (cx0..=cx1).map(move |x| (x, y))).map(|(x, y)| scr[6144 + y * 32 + x]).collect();
        let at = |k: usize| format!("cell {},{}", cx0 + k % cols, cy0 + k / cols);
        if let Some(d) = compare("attrs", want, &got, &at) {
            f.push(d);
        }
    }
    if let Some(want) = &e.pixels {
        let (bx0, bw) = (e.x / 8, e.w / 8);
        let got: Vec<u8> = (e.y..e.y + e.h).flat_map(|y| (bx0..bx0 + bw).map(move |x| scr[bitmap_offset(x, y)])).collect();
        let at = |k: usize| format!("pixel row {}, byte column {}", e.y + k / bw, bx0 + k % bw);
        if let Some(d) = compare("pixels", want, &got, &at) {
            f.push(d);
        }
    }
    if let Some(path) = &e.png {
        let img = match zx_gfx::Screen::from_scr(scr) {
            Ok(s) => s.render(false).crop(e.x, e.y, e.w, e.h),
            Err(err) => {
                f.push(format!("screen ({place}): {err}"));
                return;
            }
        };
        let Some(project) = project else {
            f.push(format!("screen ({place}) vs {path}: no project to read snapshots from"));
            return;
        };
        let write = |why: &str, notes: &mut Vec<String>, f: &mut Vec<String>| match project.write(path, &img.encode_png()) {
            Ok(()) => notes.push(format!("{why}: wrote {path} ({place})")),
            Err(err) => f.push(format!("screen ({place}): cannot write {path}: {err}")),
        };
        match project.read(path) {
            Err(_) if update => write("new snapshot", notes, f),
            Err(_) => f.push(format!("screen ({place}): no snapshot {path} yet (run with update_snapshots to write it)")),
            Ok(bytes) => match zx_gfx::Image::decode_png(&bytes) {
                Err(err) if update => {
                    let _ = err;
                    write("snapshot replaced", notes, f)
                }
                Err(err) => f.push(format!("screen ({place}): {path}: {err}")),
                Ok(want) => {
                    let diff = if want.width != img.width || want.height != img.height {
                        Some(format!("{path} is {}x{}, the region {}x{}", want.width, want.height, img.width, img.height))
                    } else {
                        let mut n = 0usize;
                        let mut first = None;
                        for y in 0..img.height {
                            for x in 0..img.width {
                                if want.rgb(x, y) != img.rgb(x, y) {
                                    n += 1;
                                    first.get_or_insert((x, y));
                                }
                            }
                        }
                        first.map(|(x, y)| {
                            let c = |p: [u8; 3]| format!("#{:02x}{:02x}{:02x}", p[0], p[1], p[2]);
                            format!(
                                "{n} pixel{} differ from {path}; first at {},{}: expected {}, got {}",
                                if n == 1 { "" } else { "s" },
                                e.x + x,
                                e.y + y,
                                c(want.rgb(x, y)),
                                c(img.rgb(x, y))
                            )
                        })
                    };
                    match diff {
                        None => {}
                        Some(_) if update => write("snapshot updated", notes, f),
                        Some(d) => f.push(format!("screen ({place}): {d}")),
                    }
                }
            },
        }
    }
}

/// A skeleton `[[test]]` for a routine, with its header comment as
/// comments (for "New test for..." helpers).
pub fn skeleton(routine: &str, comment: &[String]) -> String {
    let mut s = String::from("\n");
    for c in comment.iter().take(8) {
        let _ = writeln!(s, "# {c}");
    }
    let _ = write!(
        s,
        "[[test]]\n\
         name = \"{routine}\"\n\
         routine = \"{routine}\"\n\
         registers = {{ }}               # inputs, e.g. {{ A = 7, HL = \"buffer\" }}\n\
         # memory = [{{ address = \"var\", value = 1 }}]\n\
         expect = {{ }}                  # outputs, e.g. {{ A = 42, flags = \"Z NC\" }}\n\
         # expect_memory = [{{ address = \"var\", value = 2 }}]\n\
         # max_cost = 1000              # T-states\n"
    );
    s
}
