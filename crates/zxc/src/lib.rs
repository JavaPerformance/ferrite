//! Ferrite's compiler driver builds Spectrum programs from C, BASIC, Z80
//! assembly or textual IR. Ferrite BASIC independently implements the Boriel
//! ZX BASIC dialect by José Manuel Rodríguez de la Rosa (Boriel).
//!
//! For a `ferrite-game.toml` build, start at [`project::build_project`]. It
//! brings the sources, Game Kit modules and registered assets together.
//!
//! Ferrite's C and BASIC frontends ([`zxc_c`] and [`zxc_basic`]) lower to
//! the same [`zxc_ir`] representation. [`zxc_z80`] selects Z80 instructions.
//! [`z80_asm`] assembles the generated code with runtime routines and the
//! project's assembly. [`debug`] maps final addresses back to source lines
//! for the Studio debugger.

#![forbid(unsafe_code)]

pub mod banking;
pub mod bitlower;
pub mod compact;
pub mod deadfns;
pub mod debug;
#[cfg(feature = "run")]
pub mod differ;

/// The BASIC frontend (for tools: keywords, diagnostics, `check --compat`).
pub use zxc_basic;
pub mod inline_asm;
pub mod kit;
pub mod memmap;
pub mod strip;
pub mod project;
#[cfg(feature = "run")]
pub mod run;
pub mod zxbc;

use std::collections::HashMap;

use zxc_ir::Module;

/// Build profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    /// No optimisation; every statement starts with all values in memory
    /// (exact line stepping, variables always readable and writable).
    #[default]
    Debug,
    /// mem2reg and simplification; variables tracked through `dbg.value`.
    Release,
}

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Profile::Debug => "debug",
            Profile::Release => "release",
        }
    }

    pub fn parse(s: &str) -> Option<Profile> {
        match s {
            "debug" => Some(Profile::Debug),
            "release" => Some(Profile::Release),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub profile: Profile,
    /// Address of the compiled code: default 32768 with a compiled main;
    /// with an asm main, right after the asm unless set.
    pub org: Option<u16>,
    /// Plain `char` is signed.
    pub signed_char: bool,
    pub defines: Vec<(String, String)>,
    /// Source-line comments in the generated assembler.
    pub comments: bool,
    /// Link the start-up code (`__zxc_start` calls `main` and returns to
    /// BASIC with its result). Off for libraries called from assembler.
    pub start: bool,
    /// The start-up: `Rom` returns to BASIC, `Kit` owns the machine.
    pub runtime: zxc_rt::Runtime,
    /// Heap bytes (`[compile] heap`; `None`: 4768).
    pub heap: Option<u16>,
    /// The heap's address (the Kit's layout); `None`: $5E00 in the rom
    /// profile when the code starts above the heap, else after the data.
    pub heap_at: Option<u16>,
    /// `[compile] checks`: the checked heap (reports misuse).
    pub checks: bool,
    /// Compiled code and data must end at or below this address (the
    /// Kit's layout; an assert).
    pub code_limit: Option<u16>,
    /// BASIC options (`[basic]`: array and string base, case, explicit).
    pub basic: zxc_basic::Options,
    /// Optimisation switches of the release profile (`-fno-NAME`).
    pub opt: Opt,
    /// The size profile (`[compile] opt = "size"`, `zxc -Os`): release
    /// optimisations that do not grow the code (no unrolling, inlining
    /// only where it shrinks the program).
    pub size: bool,
    /// Leave out hand-written routines (with contracts) that nothing
    /// references (`[kit] strip`; `strip.rs`).
    pub strip_asm: bool,
    /// `[compile] float = "own"`: zxc's own Float arithmetic (`fown`)
    /// instead of the ROM calculator (`fcalc`).
    pub own_float: bool,
    /// Set by the Kit layout: what of the Kit's map overwrites the system
    /// variables and stack the ROM calculator needs (`SPR_TAB equ $5C00
    /// (2048 bytes)`). Float through the ROM is then a build error.
    pub rom_float_conflict: Option<String>,
    /// A stored profile for profile-guided optimisation (`[compile]
    /// profile`, `zxc --profile-use FILE`; `zxc_ir::passes::pgo`).
    pub pgo: Option<std::sync::Arc<zxc_ir::passes::pgo::Profile>>,
    /// 128K banking (M8, `[compile] banks`; `banking.rs`).
    pub banks: banking::BankOptions,
    /// The newer optimisations (M7.1, M9): on by default since M9 (the
    /// games' goldens re-checked: only timing moved); `[compile] next =
    /// false`, `zxc --no-next` or `ZXC_NEXT=0` (every build) switch them
    /// off, `ZXC_NEXT=1` on everywhere. Release builds only; each one is
    /// in `Opt::names` too (`--fno-NAME`).
    pub next: bool,
    /// The 128K banks the ULA contends on a machine the program runs on
    /// (the 128K and +2: 1, 3, 5, 7; the +2A and +3: 4-7; the project's
    /// `models`): code placed there (and code below $8000) is costed with
    /// contention (M10a). Default: the 128K's.
    pub contended_banks: Vec<u8>,
    /// M11: compact code (`[compile] compact`; `compact.rs`): off by
    /// default.
    pub compact: compact::Compact,
}

/// The release profile's optimisations, each of which can be switched
/// off (`zxc --fno-NAME`, the benchmark's ablation): DESIGN.md section 6.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opt {
    off: Vec<String>,
}

impl Opt {
    /// Every optimisation on.
    pub fn all() -> Opt {
        Opt::default()
    }

    /// The names, in pipeline order.
    pub fn names() -> &'static [&'static str] {
        &[
            "demote", "mem2reg", "simplify", "inline", "tailrec", "globals", "narrow", "rotate", "idioms", "sink", "gvn", "unroll", "split",
            "bytes", "regalloc", "dead-regs", "known-bytes", "next-use", "peephole", "tail", "ipra", "asm-inline",
            // M7.1, with `next` on only:
            "lsr", "mul8", "shift24", "range8", "field-off", "known-consts",
            // M9, with `next` on only:
            "phi8", "flags", "hl-reuse", "search-args",
            // M9 round 2, with `next` on only (Kit runtime):
            "loop-iy",
            // M10a, with `next` on only:
            "djnz",
            // M12b step 1, with `next` on only:
            "call-save", "stack-args",
            // Register allocation round 1, with `next` on only:
            "ptr-chain", "fold-load", "lazy-phi",
            // Register allocation round 2, with `next` on only:
            "cold-calls", "mem-ctr", "chain-walk", "jump-thread",
            "signed-half",
            // M12a, every profile: the runtime linked by routine
            // (`rt-strip`), unreferenced C functions left out (`dead-fns`)
            "rt-strip", "dead-fns",
        ]
    }

    /// This set with `name` switched off.
    pub fn without(mut self, name: &str) -> Opt {
        if !self.off.iter().any(|n| n == name) {
            self.off.push(name.to_string());
        }
        self
    }

    /// Is `name` on?
    pub fn on(&self, name: &str) -> bool {
        !self.off.iter().any(|n| n == name)
    }

    /// The switches that are off.
    pub fn off(&self) -> &[String] {
        &self.off
    }
}

impl Default for Options {
    fn default() -> Options {
        Options {
            profile: Profile::Debug,
            org: None,
            signed_char: false,
            defines: Vec::new(),
            comments: true,
            start: true,
            runtime: zxc_rt::Runtime::Rom,
            heap: None,
            heap_at: None,
            checks: false,
            code_limit: None,
            basic: zxc_basic::Options::default(),
            opt: Opt::all(),
            size: false,
            strip_asm: false,
            own_float: false,
            rom_float_conflict: None,
            pgo: None,
            banks: banking::BankOptions::default(),
            next: true,
            contended_banks: vec![1, 3, 5, 7],
            compact: compact::Compact::Off,
        }
    }
}

/// A source file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    pub path: String,
    pub text: String,
}

impl SourceFile {
    pub fn new(path: &str, text: &str) -> SourceFile {
        SourceFile { path: path.into(), text: text.into() }
    }
}

/// Hand-written assembler of a build: the files (debug info, error
/// messages) and the pieces of text placed in the program, every line
/// with the file and line it came from (a piece is usually one file with
/// its `include` lines expanded).
#[derive(Clone, Debug, Default)]
pub struct AsmInput {
    pub files: Vec<SourceFile>,
    pub pieces: Vec<AsmPiece>,
}

#[derive(Clone, Debug, Default)]
pub struct AsmPiece {
    pub text: String,
    /// (index into `files`, 1-based line) of every line of `text`.
    pub origins: Vec<(usize, u32)>,
}

impl AsmInput {
    /// Each file is one piece.
    pub fn from_files(files: &[SourceFile]) -> AsmInput {
        let pieces = files
            .iter()
            .enumerate()
            .map(|(i, f)| AsmPiece { text: f.text.clone(), origins: (1..=f.text.lines().count() as u32).map(|l| (i, l)).collect() })
            .collect();
        AsmInput { files: files.to_vec(), pieces }
    }
}

/// Where the parts of a program go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Compiled main (or no main): `org`, start-up, compiled code, the
    /// hand-written asm, runtime, data, zero-initialised data.
    Compiled,
    /// Hand-written main: the asm first, as written (its own `org`, entry
    /// from its END/ENT), then the compiled code as a library (`org` if
    /// set); the asm calls `__zxc_init` before compiled code.
    AsmMain,
}

/// Where a line of the generated assembler came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Driver-generated (org, labels, end).
    Gen,
    /// `Output::code[i]`, `data[i]`, `bss[i]`.
    Code(usize),
    Data(usize),
    Bss(usize),
    /// Line `line` (1-based) of hand-written source `file`.
    Asm { file: usize, line: u32 },
    /// Line of runtime module `module` (index into `zxc_rt::MODULES`).
    Runtime { module: usize, line: u32 },
}

/// What [`Build::listing`] lists.
#[derive(Clone, Debug)]
pub enum ListingOf {
    /// A compiled function, by its C name.
    Function(String),
    /// The code of C lines `from..=to` of `file`.
    Lines { file: String, from: u32, to: u32 },
}

/// Generated code with its C source lines.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub lines: Vec<ListingLine>,
    /// Address of the first instruction.
    pub start: Option<u16>,
    pub bytes: usize,
    /// T-states of every instruction once (conditional ones taken /
    /// not taken: the smaller and the larger).
    pub t_min: u64,
    pub t_max: u64,
}

/// One line: a C source line (`; file:line  text`), a label or an
/// instruction (address, size, T-states taken / not taken).
#[derive(Clone, Debug)]
pub struct ListingLine {
    pub addr: Option<u16>,
    pub text: String,
    pub t: Option<(u16, u16)>,
    pub bytes: usize,
}

impl std::fmt::Display for Listing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for l in &self.lines {
            let t = match l.t {
                Some((a, b)) if a != b => format!("{a}/{b}"),
                Some((a, _)) => a.to_string(),
                None => String::new(),
            };
            match l.addr {
                Some(a) if l.t.is_some() => writeln!(f, "{a:04X} {t:>6}  {}", l.text.trim_start())?,
                _ if l.text.starts_with(';') => writeln!(f, "{}", l.text)?,
                _ => writeln!(f, "            {}", l.text.trim_start())?,
            }
        }
        let t = if self.t_min == self.t_max { self.t_min.to_string() } else { format!("{}..{}", self.t_min, self.t_max) };
        write!(f, "{} bytes, {t} T for each instruction once", self.bytes)
    }
}

/// A finished build.
#[derive(Clone, Debug)]
pub struct Build {
    pub options: Options,
    /// The IR after the profile's passes.
    pub module: Module,
    pub backend: zxc_z80::Output,
    /// The whole assembler source, and where each line came from.
    pub asm: String,
    pub origins: Vec<Origin>,
    pub assembly: z80_asm::Assembly,
    pub debug: zxc_debug::DebugInfo,
    /// Entry point (`__zxc_start`, or the first byte).
    pub entry: u16,
    /// Zero-initialised data: not part of the image, cleared by start-up.
    pub bss: (u16, u16),
    pub warnings: Vec<String>,
    /// Hand-written sources (for debug info).
    pub asm_sources: Vec<SourceFile>,
    /// C sources and headers read (path, text).
    pub c_files: Vec<(String, String)>,
    /// What is in each 128K bank (banked builds only, M8).
    pub bank_map: Option<banking::BankMap>,
}

impl Build {
    /// The memory image: assembled chunks without the zero-initialised
    /// data at the end.
    pub fn image(&self) -> Vec<(u16, Vec<u8>)> {
        let (b0, b1) = self.bss;
        let mut out = Vec::new();
        for (start, bytes) in &self.assembly.chunks {
            let end = *start as u32 + bytes.len() as u32;
            if b1 > b0 && (*start as u32) < b1 as u32 && end > b0 as u32 {
                // Keep what lies outside [b0, b1).
                if *start < b0 {
                    out.push((*start, bytes[..(b0 - start) as usize].to_vec()));
                }
                if end > b1 as u32 {
                    out.push((b1, bytes[(b1 - start) as usize..].to_vec()));
                }
            } else {
                out.push((*start, bytes.clone()));
            }
        }
        out.retain(|(_, b)| !b.is_empty());
        out
    }

    /// A `.tap` with a BASIC loader (CLEAR below the code, LOAD ""CODE,
    /// RANDOMIZE USR entry).
    pub fn tap(&self, name: &str) -> Vec<u8> {
        let mut a = self.assembly.clone();
        a.chunks = self.image();
        a.entry = Some(self.entry);
        a.to_tap(name)
    }

    /// The `.fdbg` file text.
    pub fn fdbg(&self) -> String {
        self.debug.to_json()
    }

    /// Address of a symbol.
    pub fn symbol(&self, name: &str) -> Option<u16> {
        self.assembly.symbol(name)
    }

    /// The generated code of compiled function `name`, or of the C lines
    /// `lines` of `file` (`None`: no such function or no code there).
    pub fn listing(&self, what: ListingOf) -> Option<Listing> {
        // Code line -> (address, size) through the assembled program.
        let mut at: HashMap<usize, (u16, usize)> = HashMap::new();
        for l in &self.assembly.listing {
            if let Some(Origin::Code(i)) = self.origins.get(l.line.wrapping_sub(1)) {
                at.insert(*i, (l.address, l.bytes.len()));
            }
        }
        let file_of = |loc: zxc_ir::Loc| self.module.files.get(loc.file as usize).map(|f| f.path.as_str());
        let mut out = Listing::default();
        let mut inside = matches!(what, ListingOf::Lines { .. });
        let mut idx = None;
        if let ListingOf::Function(name) = &what {
            idx = Some(self.backend.funcs.iter().position(|f| f.name == *name)?);
        }
        let mut last: Option<(String, u32)> = None;
        for (i, l) in self.backend.code.iter().enumerate() {
            if let Some(k) = idx
                && l.events.contains(&zxc_z80::Event::FuncStart(k))
            {
                inside = true;
            }
            let ends = idx.is_some_and(|k| l.events.contains(&zxc_z80::Event::FuncEnd(k)));
            let src = if l.loc.is_none() { None } else { file_of(l.loc).map(|f| (f.to_string(), l.loc.line)) };
            let wanted = match &what {
                ListingOf::Function(_) => inside,
                ListingOf::Lines { file, from, to } => {
                    src.as_ref().is_some_and(|(f, n)| f == file && (*from..=*to).contains(n))
                }
            };
            // The backend's own `; file:line` comments repeat the source lines.
            let line_comment = matches!(&l.item, zxc_z80::Item::Comment(c) if src.as_ref().is_some_and(|(f, n)| c.starts_with(&format!("{f}:{n}"))));
            if wanted && !line_comment {
                if src.is_some() && src != last {
                    let (f, n) = src.clone().unwrap();
                    let text = self.c_files.iter().find(|(p, _)| *p == f).and_then(|(_, t)| t.lines().nth(n as usize - 1));
                    out.lines.push(ListingLine { addr: None, text: format!("; {f}:{n}  {}", text.unwrap_or("").trim()), t: None, bytes: 0 });
                    last = src.clone();
                }
                let (addr, bytes) = at.get(&i).map_or((None, 0), |(a, n)| (Some(*a), *n));
                let t = match &l.item {
                    zxc_z80::Item::Inst(m) => {
                        let c = m.cost();
                        Some((c.t, c.t_not))
                    }
                    _ => None,
                };
                out.bytes += bytes;
                if let Some((t, t_not)) = t {
                    out.t_min += t.min(t_not) as u64;
                    out.t_max += t.max(t_not) as u64;
                }
                if out.start.is_none() {
                    out.start = addr;
                }
                out.lines.push(ListingLine { addr, text: l.text(), t, bytes });
            }
            if ends {
                break;
            }
        }
        if out.bytes == 0 { None } else { Some(out) }
    }

    /// The IR as text.
    pub fn ir(&self) -> String {
        zxc_ir::print::module(&self.module)
    }
}

/// Read `#include <name>`: the runtime's library headers, then the
/// caller's.
fn includer<'a>(user: &'a dyn Fn(&str, bool) -> Option<String>) -> impl Fn(&str, bool) -> Option<String> + 'a {
    move |name: &str, system: bool| {
        if system && let Some(h) = zxc_rt::header(name) {
            return Some(h.to_string());
        }
        user(name, system)
    }
}

/// Compile C sources (each a translation unit) and hand-written assembler
/// sources into one program.
pub fn build_c(
    c: &[SourceFile],
    asm: &[SourceFile],
    include: &dyn Fn(&str, bool) -> Option<String>,
    o: &Options,
) -> Result<Build, Vec<String>> {
    let (m, files, warnings) = compile_c(c, include, o)?;
    let mut b = build_module(m, asm, o, files)?;
    b.warnings.splice(0..0, warnings);
    Ok(b)
}

/// The C frontend: the module, the files read, warnings.
#[allow(clippy::type_complexity)]
pub fn compile_c(
    c: &[SourceFile],
    include: &dyn Fn(&str, bool) -> Option<String>,
    o: &Options,
) -> Result<(Module, Vec<(String, String)>, Vec<String>), Vec<String>> {
    let srcs: Vec<zxc_c::Source> = c.iter().map(|s| zxc_c::Source { path: &s.path, text: &s.text }).collect();
    let copts = zxc_c::Options { signed_char: o.signed_char, defines: o.defines.clone(), debug: o.profile == Profile::Debug };
    let inc = includer(include);
    let out = zxc_c::compile(&srcs, &inc, &copts).map_err(|ds| ds.iter().map(|d| d.to_string()).collect::<Vec<_>>())?;
    let warnings: Vec<String> = out.warnings.iter().map(|d| d.to_string()).collect();
    Ok((out.module, out.files, warnings))
}

/// Compile BASIC sources (the first is the main program) and
/// hand-written assembler sources into one program.
pub fn build_basic(
    bas: &[SourceFile],
    asm: &[SourceFile],
    include: &dyn Fn(&str, bool) -> Option<String>,
    o: &Options,
) -> Result<Build, Vec<String>> {
    let (m, files, warnings) = compile_basic(bas, include, o)?;
    let mut b = build_module(m, asm, o, files)?;
    b.warnings.splice(0..0, warnings);
    Ok(b)
}

/// The BASIC frontend: the module, the files read, warnings.
#[allow(clippy::type_complexity)]
pub fn compile_basic(
    bas: &[SourceFile],
    include: &dyn Fn(&str, bool) -> Option<String>,
    o: &Options,
) -> Result<(Module, Vec<(String, String)>, Vec<String>), Vec<String>> {
    compile_basic_diags(bas, include, o).map_err(|ds| ds.iter().map(|d| d.to_string()).collect::<Vec<_>>())
}

/// [`compile_basic`] with the frontend's diagnostics on failure (the
/// project build tells "unsupported" errors from the others).
#[allow(clippy::type_complexity)]
pub fn compile_basic_diags(
    bas: &[SourceFile],
    include: &dyn Fn(&str, bool) -> Option<String>,
    o: &Options,
) -> Result<(Module, Vec<(String, String)>, Vec<String>), Vec<zxc_basic::Diagnostic>> {
    let srcs: Vec<zxc_basic::Source> = bas.iter().map(|s| zxc_basic::Source { path: &s.path, text: &s.text }).collect();
    let mut bo = o.basic.clone();
    bo.defines.extend(o.defines.iter().cloned());
    bo.debug = o.profile == Profile::Debug;
    bo.rom = o.runtime == zxc_rt::Runtime::Rom;
    // Float demotion (BASIC's frontend; ZXC_OFF as in build_program).
    bo.demote = o.profile == Profile::Release
        && o.opt.on("demote")
        && !std::env::var("ZXC_OFF").is_ok_and(|v| v.split(',').any(|n| n == "demote"));
    let out = zxc_basic::compile(&srcs, include, &bo)?;
    let warnings: Vec<String> = out.warnings.iter().map(|d| d.to_string()).collect();
    Ok((out.module, out.files, warnings))
}

/// `zxc check --compat`: every unsupported BASIC feature of a program
/// (and its other errors), all at once.
pub fn check_basic(bas: &[SourceFile], include: &dyn Fn(&str, bool) -> Option<String>, o: &Options) -> Vec<zxc_basic::Diagnostic> {
    let srcs: Vec<zxc_basic::Source> = bas.iter().map(|s| zxc_basic::Source { path: &s.path, text: &s.text }).collect();
    let mut bo = o.basic.clone();
    bo.defines.extend(o.defines.iter().cloned());
    zxc_basic::check_compat(&srcs, include, &bo)
}

/// Compile IR text.
pub fn build_ir(text: &str, asm: &[SourceFile], o: &Options) -> Result<Build, Vec<String>> {
    let m = zxc_ir::parse::module(text).map_err(|e| vec![e])?;
    zxc_ir::verify::module(&m)?;
    build_module(m, asm, o, Vec::new())
}

/// Hand-written assembler only (with `.fdbg` line table, routines from
/// `;@` contracts and labels).
pub fn build_asm(asm: &[SourceFile], o: &Options) -> Result<Build, Vec<String>> {
    let o = Options { start: false, ..o.clone() };
    build_module(Module::default(), asm, &o, Vec::new())
}

/// The expression of an END directive line (`""` for a bare END).
fn end_directive(line: &str) -> Option<&str> {
    let t = line.split(';').next().unwrap_or("").trim();
    let (w, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    w.eq_ignore_ascii_case("end").then_some(rest.trim())
}

/// Identifiers in assembler text (for symbols C code must provide).
fn identifiers(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let code = line.split(';').next().unwrap_or("");
        let mut cur = String::new();
        let mut in_str = false;
        for ch in code.chars() {
            if ch == '"' {
                in_str = !in_str;
            }
            if !in_str && (ch.is_ascii_alphanumeric() || ch == '_' || ch == '.') {
                cur.push(ch);
            } else if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// M10a: the functions whose code is in contended memory on a machine the
/// program runs on: placed in a contended bank (`__bank(n)`, or the plan
/// of `banks = "auto"`), or in main memory below $8000 (`org`).
fn contended_functions(m: &Module, o: &Options) -> Vec<String> {
    let plan = match &o.banks.fixed {
        Some(p) => Some(p.clone()),
        None => banking::explicit_plan(m).ok().flatten(),
    };
    let low = o.org.is_some_and(|a| a < 0x8000);
    m.functions
        .iter()
        .filter(|f| match plan.as_ref().and_then(|p| p.functions.get(&f.name)) {
            Some(b) => o.contended_banks.contains(b),
            None => low,
        })
        .map(|f| f.name.clone())
        .collect()
}

/// Optimise (per profile), generate code, add the runtime, assemble and
/// produce debug info.
pub fn build_module(m: Module, asm: &[SourceFile], o: &Options, c_files: Vec<(String, String)>) -> Result<Build, Vec<String>> {
    build_program(m, &AsmInput::from_files(asm), o, c_files, Layout::Compiled, &|_| None)
}

/// Compile a module and assemble it with hand-written asm in `layout`;
/// `incbin` reads the files asm INCBINs.
pub fn build_program(
    mut m: Module,
    asm: &AsmInput,
    o: &Options,
    c_files: Vec<(String, String)>,
    layout: Layout,
    incbin: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Build, Vec<String>> {
    // `[compile] banks = "auto"`: the module as it came, for the builds
    // with functions placed in banks if this one does not fit.
    let asm_in = asm;
    let auto_retry = o.banks.auto && o.banks.fixed.is_none();
    let again = auto_retry.then(|| (m.clone(), c_files.clone()));
    let mut opt = o.opt.clone();
    // Experiments: ZXC_OFF=a,b switches optimisations off in every build
    // (projects and tests included).
    if let Ok(off) = std::env::var("ZXC_OFF") {
        for n in off.split(',').filter(|n| !n.is_empty()) {
            opt = opt.without(n);
        }
    }
    // ZXC_NEXT=1: the newer optimisations in every build; ZXC_NEXT=0 off
    // even where asked for (tests of the older code).
    let next = match std::env::var("ZXC_NEXT").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => o.next,
    };
    let o = &Options { start: o.start && layout == Layout::Compiled, opt, next, ..o.clone() };
    let nx = |name: &str| o.next && o.profile == Profile::Release && o.opt.on(name);
    // ZXC_NEXT_EXTRA=a,b: transforms still being measured (M9 extra),
    // opt-in only (`no-loop-iy` takes `--next`'s `loop-iy` out, to
    // measure it; `loop-freq`, `loop-ra`: M9 round 2's block weights;
    // `no-djnz`: M10a's counted loops, in `--next`). The IY pointer (`loop-iy`) only with
    // the Kit's runtime (the ROM's IM 1 handler needs IY = $5C3A);
    // `loop-ra-rom` also in the ROM runtime, for tests that run with
    // interrupts off.
    let extra = std::env::var("ZXC_NEXT_EXTRA").unwrap_or_default();
    let ex = |name: &str| o.profile == Profile::Release && extra.split(',').any(|e| e.trim() == name);
    // M10a: counted loops down to zero with DJNZ (`no-djnz` for measurements)
    let djnz = nx("djnz") && !ex("no-djnz") || ex("djnz");
    // M10a: contention in the register search's estimate (opt-in while measured)
    let contention = ex("contention");
    // M12b step 1 (`--next`; `no-call-save`, `no-stack-args` take them
    // out for measurements): values kept across calls (`call-save`),
    // stack parameters copied without saving four pairs (`stack-args`)
    let call_save = nx("call-save") && !ex("no-call-save") || ex("call-save");
    let stack_args = nx("stack-args") && !ex("no-stack-args") || ex("stack-args");
    // Register allocation round 1 (`--next`; `no-ptr-chain`,
    // `no-fold-load`, `no-lazy-phi`, or `no-ra1` for all three, take them
    // out for measurements; `ra1` puts all three in any release build):
    // pointer offsets chained in the IR (`ptr-chain`), single-use loads
    // read by the ALU instruction as `(hl)`/`(ix+d)`/`(iy+d)`
    // (`fold-load`), the bytes of loop-carried values read where they are
    // put together (`lazy-phi`)
    let ra1 = |name: &str| nx(name) && !ex(&format!("no-{name}")) && !ex("no-ra1") || ex(name) || ex("ra1");
    let ptr_chain = ra1("ptr-chain");
    let fold_load = ra1("fold-load");
    let lazy_phi = ra1("lazy-phi");
    // Register allocation round 2 (`--next`; `no-NAME`, or `no-ra2` for
    // all four, take them out for measurements; `ra2` or a single name puts
    // them in any release build): rare calls in table loops weighed as
    // rare by the register search (`cold-calls`), a DJNZ counter left in
    // its home decremented there (`mem-ctr`), an offset after a word store
    // reached from the walked HL (`chain-walk`), jumps to jumps threaded
    // (`jump-thread`)
    let ra2 = |name: &str| nx(name) && !ex(&format!("no-{name}")) && !ex("no-ra2") || ex(name) || ex("ra2");
    let cold_calls = ra2("cold-calls");
    let mem_ctr = ra2("mem-ctr");
    let chain_walk = ra2("chain-walk");
    let jump_thread = ra2("jump-thread");
    // Symbols hand-written assembler (and inline ASM) names: functions it
    // may call are never removed by inlining.
    let mut keep: Vec<String> = Vec::new();
    if o.profile == Profile::Release {
        for s in &asm.pieces {
            keep.extend(identifiers(&s.text));
        }
        for f in &m.functions {
            for bl in &f.blocks {
                for i in &bl.insts {
                    if let zxc_ir::Op::Asm(t) = &i.op {
                        keep.extend(identifiers(t));
                    }
                }
            }
        }
        keep.sort();
        keep.dedup();
    }
    let passes = match o.profile {
        Profile::Debug => zxc_ir::passes::Options::debug(),
        Profile::Release => zxc_ir::passes::Options {
            mem2reg: o.opt.on("mem2reg"),
            simplify: o.opt.on("simplify"),
            globals: o.opt.on("globals"),
            narrow: o.opt.on("narrow"),
            rotate: o.opt.on("rotate"),
            idioms: o.opt.on("idioms"),
            sink: o.opt.on("sink"),
            gvn: o.opt.on("gvn"),
            unroll: o.opt.on("unroll"),
            split: o.opt.on("split"),
            inline: o.opt.on("inline"),
            tailrec: o.opt.on("tailrec"),
            bytes: o.opt.on("bytes"),
            size: o.size,
            keep,
            profile: o.pgo.clone(),
            lsr: nx("lsr"),
            range: nx("range8"),
            phi8: nx("phi8"),
            // M10a (`--next`, switch `djnz`)
            reverse: djnz,
            chain: ptr_chain,
        },
    };
    zxc_ir::passes::run(&mut m, &passes);
    // M10b: `1 << n` on bytes from a table, byte multiplies by constants
    // as shifts and adds when the back end's `mul8` is off (bitlower.rs).
    bitlower::run(&mut m, nx("mul8"));
    // C functions named in assembler sources (and BASIC's inline ASM):
    // their callers are unknown.
    let mut asm_ids: Vec<String> = Vec::new();
    for s in &asm.pieces {
        asm_ids.extend(identifiers(&s.text));
    }
    for f in &m.functions {
        for bl in &f.blocks {
            for i in &bl.insts {
                if let zxc_ir::Op::Asm(t) = &i.op {
                    asm_ids.extend(identifiers(t));
                }
            }
        }
    }
    // M12a: functions nothing references left out (release; deadfns.rs).
    if o.profile == Profile::Release && o.opt.on("dead-fns") {
        let banked: Vec<String> = o.banks.fixed.as_ref().map(|p| p.functions.keys().cloned().collect()).unwrap_or_default();
        deadfns::run(&mut m, &asm_ids, &banked);
    }
    // Debugging aid: ZXC_DUMP_IR=FILE writes the optimised IR there.
    if let Some(p) = std::env::var_os("ZXC_DUMP_IR") {
        let _ = std::fs::write(p, zxc_ir::print::module(&m));
    }
    zxc_ir::verify::module(&m).map_err(|e| e.into_iter().map(|e| format!("internal error after optimisation: {e}")).collect::<Vec<_>>())?;

    let asm_referenced: Vec<String> =
        m.functions.iter().filter(|f| asm_ids.contains(&f.symbol)).map(|f| f.name.clone()).collect();
    let bo = zxc_z80::Options {
        debug: o.profile == Profile::Debug,
        asm_referenced,
        comments: o.comments,
        ix_frames: false,
        regalloc: o.opt.on("regalloc"),
        peephole: o.opt.on("peephole"),
        tail_calls: o.opt.on("tail"),
        ipra: o.opt.on("ipra"),
        known_bytes: o.opt.on("known-bytes"),
        next_use: o.opt.on("next-use"),
        dead_regs: o.opt.on("dead-regs"),
        inline_asm: if o.profile == Profile::Release && o.opt.on("asm-inline") { inline_asm::collect(asm) } else { Vec::new() },
        next: zxc_z80::Next { signed_half: nx("signed-half") && !o.size, mul8: nx("mul8"), shift24: nx("shift24"), field_off: nx("field-off"), consts: nx("known-consts"), phi8: nx("phi8"), flags: nx("flags"), hl_reuse: nx("hl-reuse"), search_args: nx("search-args"), loop_ra: ex("loop-ra") || ex("loop-freq"), loop_ra_iy: (nx("loop-iy") && !ex("no-loop-iy") || ex("loop-ra") || ex("loop-iy")) && (o.runtime == zxc_rt::Runtime::Kit || ex("loop-ra-rom")), djnz, call_save, stack_args, fold_load, lazy_phi, cold_calls, mem_ctr, chain_walk, jump_thread },
        far_entry: banking::far_entry(&m, o.banks.fixed.as_ref()),
        contended: if contention { contended_functions(&m, o) } else { Vec::new() },
    };
    let mut out = zxc_z80::compile(&m, &bo)?;
    // M11: compact code, opt-in (`[compile] compact`).
    compact::apply(&m, o, &mut out);

    // 128K banking (M8): what goes into banks; nothing for a program that
    // neither asks for it nor needs it.
    let plan: Option<banking::Plan> = match &o.banks.fixed {
        Some(p) => Some(p.clone()),
        None => banking::explicit_plan(&m)?,
    };
    let owners = plan.as_ref().map(|_| banking::owners(&m, &out));
    let fsizes = owners.as_ref().map(|own| banking::function_sizes(&m, &out, own)).unwrap_or_default();
    let far = match (&plan, &owners) {
        (Some(p), Some(own)) => {
            banking::check_sizes(&m, p, &fsizes)?;
            banking::check_data_refs(&m, &out, own, p)?;
            let kit_rt = o.runtime == zxc_rt::Runtime::Kit;
            if kit_rt {
                banking::check_paging_calls(&m, p)?;
            }
            if kit_rt && !asm.pieces.iter().any(|x| crate::kit::defines(&x.text, "page_out")) {
                return Err(vec!["banked code under the kit profile pages through the Kit's page_out (core.asm), which this build does not have".into()]);
            }
            Some(banking::far_text(&m, p, kit_rt))
        }
        _ => None,
    };
    let fbanked: Vec<bool> = m.functions.iter().map(|f| plan.as_ref().is_some_and(|p| p.functions.contains_key(&f.name))).collect();
    let gbanked: Vec<bool> = m.globals.iter().map(|g| plan.as_ref().is_some_and(|p| p.globals.contains_key(&g.name))).collect();
    let moved_code = |i: usize| owners.as_ref().is_some_and(|own| own.code[i].is_some_and(|k| fbanked[k]));
    let moved_data = |i: usize| owners.as_ref().is_some_and(|own| own.data[i].is_some_and(|k| gbanked[k]));
    let moved_bss = |i: usize| owners.as_ref().is_some_and(|own| own.bss[i].is_some_and(|k| gbanked[k]));

    // Runtime modules: what the code calls, what hand-written code names,
    // the start-up.
    let mut wanted: Vec<String> = out.runtime.iter().cloned().collect();
    for i in &asm_ids {
        if i.starts_with("__zxc_") && zxc_rt::module_for(i).is_some() && !wanted.contains(i) {
            wanted.push(i.clone());
        }
    }
    // Runtime routines named by the code (calls through contracts,
    // addresses taken).
    let code_text: String = out.code.iter().map(|l| l.text() + "\n").collect();
    // Debugging aid: ZXC_DUMP_ASM=FILE writes the compiled code there
    // (ZXC_DUMP_ASM=DIR/ adds one file per build: 1.asm, 2.asm, ...).
    if let Some(p) = std::env::var_os("ZXC_DUMP_ASM") {
        let p = std::path::PathBuf::from(p);
        if p.to_string_lossy().ends_with('/') {
            let n = (1..).find(|n| !p.join(format!("{n}.asm")).exists()).unwrap_or(0);
            let _ = std::fs::write(p.join(format!("{n}.asm")), &code_text);
        } else {
            let _ = std::fs::write(p, &code_text);
        }
    }
    for i in identifiers(&code_text) {
        if i.starts_with("__zxc_") && zxc_rt::module_for(&i).is_some() && !wanted.contains(&i) {
            wanted.push(i);
        }
    }
    let has_main = m.function("main").is_some();
    if o.start && has_main {
        wanted.push("__zxc_start".into());
    }
    let refs: Vec<&str> = wanted.iter().map(|s| s.as_str()).collect();
    let mods = zxc_rt::closure_for(&refs, o.runtime, o.own_float).map_err(|e| vec![format!("unknown runtime routines: {}", e.join(", "))])?;
    // The ROM calculator under a Kit map that overwrites its system
    // variables: an error naming the conflict.
    if let Some(c) = &o.rom_float_conflict {
        if mods.iter().any(|md| md.name == "bgrom") {
            return Err(vec![format!(
                "--sinclair's CIRCLE and DRAW with an angle are the ROM's own routines, but the Kit's map overwrites the system variables they need ($5C00-$5DFF): {c}. To fix it, build without --sinclair (zxc's own circles and arcs) or keep the ROM's system variables free."
            )]);
        }
        let rom: Vec<&str> = mods.iter().filter(|md| md.name == "fmath" || md.name == "fcalc").map(|md| md.name).collect();
        if !rom.is_empty() {
            let what = if rom.contains(&"fcalc") {
                "Float arithmetic uses the ROM calculator".to_string()
            } else {
                let used: Vec<&str> = wanted.iter().filter(|w| zxc_rt::module_for(w).is_some_and(|md| md.name == "fmath")).map(|w| w.trim_start_matches("__zxc_")).collect();
                format!("these Float operations need the ROM calculator even with float = \"own\" ({}: VAL, STR$, PRINT of a Float, SIN, COS, TAN, ASN, ACS, ATN, LN, EXP, SQR, ^)", used.join(", "))
            };
            let fix = if rom.contains(&"fcalc") { "set float = \"own\" in [compile] (zxc's own + - * / and comparisons, bit-exact with the ROM)" } else { "keep the ROM's system variables free in the Kit's map, or use Fixed" };
            return Err(vec![format!("{what}, but the Kit's map overwrites the system variables and calculator stack it needs ($5C00-$5DFF): {c}. To fix it, {fix}.")]);
        }
    }
    // BASIC graphics draw with the Kit's pixel routines: the program's
    // own Kit module, or zxc's copy (stripped to what is used; its
    // tables in the zeroed data).
    let uses_gfx = mods.iter().any(|md| md.name == "bgfx");
    let own_pixel = uses_gfx && !asm.pieces.iter().any(|p| crate::kit::defines(&p.text, "gx_plot"));
    let with_pixel;
    let asm = if own_pixel {
        let mut a = asm.clone();
        let text = zxc_rt::KIT_PIXEL.to_string();
        let n = text.lines().count();
        a.files.push(SourceFile::new("zxc/kit/pixel.asm", &text));
        a.pieces.push(AsmPiece { text, origins: (1..=n as u32).map(|l| (a.files.len() - 1, l)).collect() });
        with_pixel = a;
        &with_pixel
    } else {
        asm
    };
    let start_name = if o.runtime == zxc_rt::Runtime::Kit { "kitstart" } else { "start" };
    let uses_start = mods.iter().any(|md| md.name == start_name);
    let uses_heap = mods.iter().any(|md| md.name == "heap");
    let heap_size = o.heap.unwrap_or(zxc_rt::DEFAULT_HEAP) & !1;
    if uses_heap && heap_size < 4 {
        return Err(vec![format!("malloc needs a heap: [compile] heap is {}", o.heap.unwrap_or(0))]);
    }

    // The assembler source.
    let mut text = String::new();
    let mut origins = Vec::new();
    let mut put = |text: &mut String, line: &str, o: Origin| {
        text.push_str(line);
        text.push('\n');
        origins.push(o);
    };
    put(&mut text, &format!("; zxc {} ({} profile)", env!("CARGO_PKG_VERSION"), o.profile.name()), Origin::Gen);
    if mods.iter().any(|md| md.name == "heap") {
        put(&mut text, &format!("__ZXC_CHECKS equ {}", o.checks as u8), Origin::Gen);
    }
    if uses_gfx {
        put(&mut text, &format!("__ZXC_GYMAX equ {}", if o.basic.sinclair { 175 } else { 191 }), Origin::Gen);
    }
    if own_pixel {
        put(&mut text, "GX_GUARD equ 64", Origin::Gen);
    }
    if mods.iter().any(|md| md.name == "bstyle") {
        // BOLD/ITALIC: bprint's glyph loop styles every line.
        put(&mut text, "__ZXC_STYLE equ 1", Origin::Gen);
    }
    // With a compiled main, pieces that set their own `org` (data in the
    // 128K mirror, glyph planes) go after everything else, so the rest
    // of the program stays one block.
    let has_org = |p: &AsmPiece| {
        p.text.lines().any(|l| {
            let code = l.split(';').next().unwrap_or("");
            let code = code.split_once(':').map_or(code, |(a, b)| if a.contains(char::is_whitespace) { code } else { b });
            code.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("org"))
        })
    };
    let late: Vec<bool> = asm.pieces.iter().map(|p| layout == Layout::Compiled && has_org(p)).collect();
    // Unreferenced hand-written routines left out (commented out).
    // The Kit's generated step routines are left out unless called.
    let steps = asm.pieces.iter().any(|p| p.origins.first().is_some_and(|(f, _)| asm.files[*f].path == crate::kit::STEPS_FILE));
    // M12a: the runtime is linked by routine (`rt-strip`, every profile):
    // a routine nothing reaches from the program (calls, jumps, tables,
    // through the runtime itself) is left out, a module of which nothing
    // is reached is not linked, and so are zeroed variables only left-out
    // code names (strip.rs).
    let rt_strip = o.opt.on("rt-strip") && !mods.is_empty();
    let strip_any = o.strip_asm || own_pixel || steps;
    let rt_bss: Vec<&(&str, &str, u16)> = zxc_rt::BSS.iter().filter(|(module, _, _)| mods.iter().any(|md| md.name == *module)).collect();
    let bss_text: String = rt_bss.iter().map(|(_, label, n)| format!("{label}: ds {n}\n")).collect();
    let stripped: Option<strip::Plan> = (strip_any || rt_strip).then(|| {
        let path = |p: &AsmPiece| p.origins.first().map_or("", |(f, _)| asm.files[*f].path.as_str());
        let data_text: String = out.data.iter().map(|l| l.text() + "\n").collect();
        let mut banks_text = String::new();
        if let (Some(p), Some(own)) = (&plan, &owners) {
            banking::emit_banks(&m, &out, own, p, &mut |l, _| {
                banks_text.push_str(l);
                banks_text.push('\n');
            });
        }
        // (the entry point)
        let roots = if uses_start { "        jp __zxc_start\n" } else { "" };
        let mut pieces: Vec<strip::Piece> = asm
            .pieces
            .iter()
            .map(|p| {
                let f = path(p);
                let aliases = f.ends_with("build/kit-names.asm") || f.ends_with("build/asm-names.asm");
                // zxc's copy of the Kit's pixel module is always stripped.
                let strippable = if f == "zxc/kit/pixel.asm" || f == crate::kit::STEPS_FILE { true } else { o.strip_asm && !f.starts_with("build/") };
                strip::Piece { text: &p.text, strippable, aliases, runtime: false }
            })
            .collect();
        pieces.push(strip::Piece { text: &code_text, strippable: false, aliases: false, runtime: false });
        if let Some(t) = &far {
            pieces.push(strip::Piece { text: t, strippable: false, aliases: false, runtime: false });
        }
        pieces.push(strip::Piece { text: &banks_text, strippable: false, aliases: false, runtime: false });
        pieces.push(strip::Piece { text: &data_text, strippable: false, aliases: false, runtime: false });
        pieces.push(strip::Piece { text: roots, strippable: false, aliases: false, runtime: false });
        for md in &mods {
            pieces.push(strip::Piece { text: md.source, strippable: rt_strip, aliases: false, runtime: rt_strip });
        }
        if rt_strip {
            pieces.push(strip::Piece { text: &bss_text, strippable: false, aliases: true, runtime: false });
        }
        let p = strip::plan(&pieces);
        // (the runtime's pieces last: their plans by `mods` index)
        let n = p.keep.len() - mods.len() - rt_strip as usize;
        let mut keep = p.keep;
        let mut used = p.used;
        keep.drain(asm.pieces.len()..n);
        used.drain(..n);
        strip::Plan { keep, removed: p.removed, used }
    });
    let keep: Option<&[Vec<bool>]> = stripped.as_ref().filter(|_| strip_any).map(|p| &p.keep[..asm.pieces.len()]);
    // Per runtime module (`mods` order): the lines kept, and whether it is
    // linked at all.
    let na = asm.pieces.len();
    let rt_keep = |j: usize| -> Option<&[bool]> { stripped.as_ref().filter(|_| rt_strip).map(|p| p.keep[na + j].as_slice()) };
    let rt_used = |j: usize| -> bool { !rt_strip || stripped.as_ref().is_none_or(|p| p.used[j]) };
    let bss_keep: Vec<bool> = match stripped.as_ref().filter(|_| rt_strip) {
        Some(p) => p.keep[na + mods.len()].clone(),
        None => vec![true; rt_bss.len()],
    };
    let uses_heap = uses_heap && mods.iter().position(|md| md.name == "heap").is_some_and(rt_used);
    let put_asm = |text: &mut String, put: &mut dyn FnMut(&mut String, &str, Origin), main: bool, which: bool| {
        for (pi, (p, _)) in asm.pieces.iter().zip(&late).enumerate().filter(|(_, (_, l))| **l == which) {
            if let Some((f, _)) = p.origins.first() {
                put(text, &format!("; source: {}", asm.files[*f].path), Origin::Gen);
            }
            let mut ended = false;
            for (k, (l, &(file, line))) in p.text.lines().zip(&p.origins).enumerate() {
                let o = Origin::Asm { file, line };
                if keep.is_some_and(|keep| !keep[pi][k]) {
                    put(text, &format!("; (unused) {l}"), o);
                } else if ended {
                    put(text, &format!("; (after END) {l}"), o);
                } else if main && let Some(e) = end_directive(l) {
                    // Compiled code follows: END becomes ENT.
                    ended = true;
                    put(text, &if e.is_empty() { format!("; {l}") } else { format!("        ent {e}") }, o);
                } else {
                    put(text, l, o);
                }
            }
        }
    };
    let runtime_text = |text: &mut String, put: &mut dyn FnMut(&mut String, &str, Origin), j: usize| {
        let md = mods[j];
        let k = zxc_rt::MODULES.iter().position(|x| x.name == md.name).unwrap();
        if !rt_used(j) {
            put(text, &format!("; runtime: {} (nothing used)", md.name), Origin::Gen);
            return;
        }
        put(text, &format!("; runtime: {}", md.name), Origin::Gen);
        let keep = rt_keep(j);
        for (n, l) in md.source.lines().enumerate() {
            let o = Origin::Runtime { module: k, line: n as u32 + 1 };
            if keep.is_some_and(|keep| !keep[n]) {
                put(text, &format!("; (unused) {l}"), o);
            } else {
                put(text, l, o);
            }
        }
    };
    let start_j = mods.iter().position(|md| md.name == start_name);
    match layout {
        Layout::Compiled => {
            put(&mut text, &format!("        org {}", o.org.unwrap_or(0x8000)), Origin::Gen);
            if let Some(j) = start_j {
                runtime_text(&mut text, &mut put, j);
            }
            for (i, l) in out.code.iter().enumerate() {
                if !moved_code(i) {
                    put(&mut text, &l.text(), Origin::Code(i));
                }
            }
            if let (Some(p), Some(own), Some(t)) = (&plan, &owners, &far) {
                for l in t.lines() {
                    put(&mut text, l, Origin::Gen);
                }
                banking::emit_banks(&m, &out, own, p, &mut |l, o| put(&mut text, l, o));
            }
            put_asm(&mut text, &mut put, false, false);
        }
        Layout::AsmMain => {
            put_asm(&mut text, &mut put, true, false);
            put(&mut text, "; compiled code", Origin::Gen);
            if let Some(org) = o.org {
                put(&mut text, &format!("        org {org}"), Origin::Gen);
            }
            if let Some(j) = start_j {
                runtime_text(&mut text, &mut put, j);
            }
            for (i, l) in out.code.iter().enumerate() {
                if !moved_code(i) {
                    put(&mut text, &l.text(), Origin::Code(i));
                }
            }
            if let (Some(p), Some(own), Some(t)) = (&plan, &owners, &far) {
                for l in t.lines() {
                    put(&mut text, l, Origin::Gen);
                }
                banking::emit_banks(&m, &out, own, p, &mut |l, o| put(&mut text, l, o));
            }
        }
    }
    for (j, md) in mods.iter().enumerate() {
        if md.name != "start" && md.name != "kitstart" {
            runtime_text(&mut text, &mut put, j);
        }
    }
    for (i, l) in out.data.iter().enumerate() {
        if !moved_data(i) {
            put(&mut text, &l.text(), Origin::Data(i));
        }
    }
    // A plain asm program gets nothing added.
    let plain_asm = layout == Layout::AsmMain && m.functions.is_empty() && m.globals.is_empty() && mods.is_empty();
    if !plain_asm {
        put(&mut text, "__zxc_bss:", Origin::Gen);
        for (i, l) in out.bss.iter().enumerate() {
            if !moved_bss(i) {
                put(&mut text, &l.text(), Origin::Bss(i));
            }
        }
        for ((_, label, n), _) in rt_bss.iter().zip(&bss_keep).filter(|(_, k)| **k) {
            put(&mut text, &format!("{label}: ds {n}"), Origin::Gen);
        }
        if own_pixel {
            put(&mut text, "        align 256", Origin::Gen);
            put(&mut text, "GX_TAB: ds 1280", Origin::Gen);
        }
        put(&mut text, "__zxc_bss_end:", Origin::Gen);
    }
    let mut end = "__zxc_bss_end";
    if uses_heap {
        // The heap: the layout's block, $5E00 below compiled code in the
        // rom profile, else after the zeroed data.
        let org = o.org.unwrap_or(0x8000) as u32;
        let at = match o.heap_at {
            Some(a) => format!("${a:04X}"),
            None if layout == Layout::Compiled && o.runtime == zxc_rt::Runtime::Rom && 0x5E00 + heap_size as u32 <= org => "$5E00".into(),
            None => {
                end = "__zxc_heap_end";
                "__zxc_bss_end".into()
            }
        };
        put(&mut text, &format!("__zxc_heap equ {at}"), Origin::Gen);
        put(&mut text, &format!("__zxc_heap_end equ __zxc_heap+{heap_size}"), Origin::Gen);
    }
    // Checked after assembly (the error says by how much).
    let limit = o.code_limit.filter(|_| layout == Layout::Compiled).map(|l| (end, l));
    // Banked: main memory ends below the bank at $C000.
    let limit = if plan.is_some() {
        Some((end, limit.map_or(banking::MAIN_END, |(_, l)| (l as u32).min(banking::MAIN_END))))
    } else {
        limit.map(|(e, l)| (e, l as u32))
    };
    put_asm(&mut text, &mut put, false, true);
    if uses_start {
        // Banked: the start-up check (the banks are there) first.
        put(&mut text, if plan.is_some() { "        end __zxc_bstart" } else { "        end __zxc_start" }, Origin::Gen);
    }

    let assembled = z80_asm::assemble_with(&text, incbin);
    // `banks = "auto"`: a program too big for main memory is built again
    // with functions in banks.
    if auto_retry
        && match &assembled {
            Err(errs) => errs.iter().any(|e| e.message.contains("goes past address $FFFF")),
            Ok(a) => limit.is_some_and(|(e, l)| a.symbol(e).is_some_and(|at| at as u32 > l)),
        }
        && let Some((m0, c0)) = again
    {
        return auto_banks(m0, asm_in, o, c0, layout, incbin, &m, &out, plan.as_ref());
    }
    // Banked: main memory overflowing is the error that says what to do.
    if plan.is_some()
        && let Err(errs) = &assembled
        && errs.iter().any(|e| e.message == "output goes past address $FFFF")
    {
        return Err(vec![
            "the program's main code and data go past $FFFF; in a banked build main memory ends below the bank paged in at $C000. \
             Move more functions into banks (C: __bank(n), BASIC: #pragma zxc_bank = n), or set [compile] banks = \"auto\""
                .into(),
        ]);
    }
    let assembly = assembled.map_err(|errs| {
        // (Split once: a program too big for memory has an error on
        // almost every line.)
        let lines: Vec<&str> = text.lines().collect();
        errs.iter()
            .map(|e| {
                let at = match origins.get(e.line.wrapping_sub(1)) {
                    Some(Origin::Asm { file, line }) => format!("{}:{}", asm.files[*file].path, line),
                    Some(Origin::Runtime { module, line }) => format!("zxc-rt/{}.asm:{}", zxc_rt::MODULES[*module].name, line),
                    _ => format!("generated line {}", e.line),
                };
                let src = lines.get(e.line.wrapping_sub(1)).copied().unwrap_or("").trim();
                format!("{at}: {} ({src})", e.message)
            })
            .collect::<Vec<_>>()
    })?;
    if plan.is_some()
        && let Some((end, limit)) = limit
        && let Some(at) = assembly.symbol(end)
        && at as u32 > limit
    {
        return Err(vec![format!(
            "the program's main code and data end at ${at:04X}, {} bytes past ${limit:04X}: in a banked build main memory ends below the bank paged in at $C000. \
             Move more functions into banks (C: __bank(n), BASIC: #pragma zxc_bank = n), or set [compile] banks = \"auto\"",
            at as u32 - limit
        )]);
    }
    if let Some((end, limit)) = limit
        && let Some(at) = assembly.symbol(end)
        && at as u32 > limit
    {
        return Err(vec![format!(
            "the program's code and data end at ${at:04X}, {} bytes past ${limit:04X} where the Kit's fast RAM blocks start \
             (smaller: [compile] opt = \"size\", or fewer Kit modules)",
            at as u32 - limit
        )]);
    }
    let mut bank_warnings = Vec::new();
    let bank_map = match (&plan, &owners) {
        (Some(p), Some(own)) => {
            banking::check_far_targets(&m, &out, own, p, &assembly)?;
            bank_warnings = banking::data_pointer_warnings(&m, &out, own, p);
            bank_warnings.extend(banking::returned_pointer_warnings(&m, p));
            let srcs: Vec<&str> = asm.pieces.iter().map(|x| x.text.as_str()).collect();
            let hand = banking::hand_info(&m, &srcs, Some(&assembly));
            if o.runtime == zxc_rt::Runtime::Kit {
                bank_warnings.extend(banking::paged_caller_warnings(&m, p, &hand.safe));
                bank_warnings.extend(banking::kit_warnings(&m, &out, own, p, &hand.safe));
            }
            bank_warnings.extend(banking::callback_warnings(&m, p, &hand));
            let start = o.org.unwrap_or(0x8000);
            let main_end = assembly.symbol(end).map_or(0, |a| a as u32);
            Some(banking::bank_map(&m, p, &assembly, (start, main_end, limit.map_or(banking::MAIN_END, |l| l.1)), &fsizes))
        }
        _ => None,
    };
    let entry = assembly.entry.or_else(|| assembly.chunks.first().map(|c| c.0)).unwrap_or(0x8000);
    let bss = (assembly.symbol("__zxc_bss").unwrap_or(0), assembly.symbol("__zxc_bss_end").unwrap_or(0));
    let mut b = Build {
        options: o.clone(),
        module: m,
        backend: out,
        asm: text,
        origins,
        assembly,
        debug: zxc_debug::DebugInfo::new("zxc", o.profile.name()),
        entry,
        bss,
        warnings: bank_warnings,
        asm_sources: asm.files.clone(),
        c_files,
        bank_map,
    };
    b.debug = debug::debug_info(&b);
    Ok(b)
}

/// `[compile] banks = "auto"` for a program too big for main memory: a
/// build with every function that may go into a bank in one, then the
/// final build with those nearest `main` back in main memory while they
/// fit (banking.rs, `auto_all`, `auto_refine`).
#[allow(clippy::too_many_arguments)]
fn auto_banks(
    m0: Module,
    asm: &AsmInput,
    o: &Options,
    c_files: Vec<(String, String)>,
    layout: Layout,
    incbin: &dyn Fn(&str) -> Option<Vec<u8>>,
    m: &Module,
    out: &zxc_z80::Output,
    explicit: Option<&banking::Plan>,
) -> Result<Build, Vec<String>> {
    let srcs: Vec<&str> = asm.pieces.iter().map(|x| x.text.as_str()).collect();
    let marked = banking::hand_info(m, &srcs, None);
    let mut all = banking::auto_all(m, out, explicit, &o.banks.banks, &marked)?;
    let with = |p: banking::Plan| Options { banks: banking::BankOptions { fixed: Some(p), ..o.banks.clone() }, ..o.clone() };
    // M10b: hand-written routines whose code provably never pages nor
    // uses $C000-$FFFF do not keep their callers in main memory. Reading
    // their code needs an assembly: a probe build that takes every
    // hand-written routine but the paging ones as safe (for the layout
    // only), then placement by what the code says.
    if all.kept.iter().any(|(_, w)| w.contains("hand-written")) {
        let every = banking::Hand { safe: banking::hand_routines(m), ..marked.clone() };
        if let Ok(probe) = banking::auto_all(m, out, explicit, &o.banks.banks, &every)
            && let Ok(b) = build_program(m0.clone(), asm, &with(probe), c_files.clone(), layout, incbin)
        {
            let hand = banking::hand_info(m, &srcs, Some(&b.assembly));
            if hand.safe.len() > marked.safe.len()
                && let Ok(again) = banking::auto_all(m, out, explicit, &o.banks.banks, &hand)
            {
                all = again;
            }
        }
    }
    // (M8.1: if it still does not fit, say what placement kept out.)
    let kept_note = |mut e: Vec<String>| {
        if !all.kept.is_empty() {
            let list: Vec<String> = all.kept.iter().take(4).map(|(n, w)| format!("{n} ({w})")).collect();
            let more = if all.kept.len() > 4 { format!(" and {} more", all.kept.len() - 4) } else { String::new() };
            e.push(format!(
                "automatic placement kept {} functions in main memory: {}{more}. Name them __bank(n) where they are safe in a bank",
                all.kept.len(),
                list.join("; ")
            ));
        }
        e
    };
    let first = build_program(m0.clone(), asm, &with(all.clone()), c_files.clone(), layout, incbin).map_err(kept_note)?;
    let Some(map) = &first.bank_map else { return Ok(first) };
    // (64: the return entries' alignment may move.)
    let free = map.main.2 as i64 - map.main.1 as i64 - 64;
    let fin = banking::auto_refine(m, out, &all, free);
    build_program(m0, asm, &with(fin), c_files, layout, incbin)
}
