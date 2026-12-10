//! Project builds: the one build path of the studio, the AI tools,
//! ferrite-games and zx-unit (DESIGN.md section 2, "Existing crates").
//!
//! A project is a `ferrite-game.toml` manifest and its files, read through
//! a caller's `read` (relative paths; the caller decides what may be read).
//! `source` is where the program starts: `.asm` (assembled as written,
//! `include "file"` lines expanded, exactly as before), `.c` or `.bas`
//! (the runtime's start-up calls `main`, or runs the BASIC program);
//! `sources` adds more files: `.c` (compiled together into one program),
//! `.bas` (SUBs, FUNCTIONs and globals compiled into the same program;
//! BASIC and C call each other by name) and `.asm` (assembled with it; an
//! asm main calls `__zxc_init` before compiled code). `.h` and `.bi` files
//! are read through `#include`. `[compile] opt` picks the profile
//! (`debug`, or `balanced`/`speed`/`size` = release in M1), `[compile]
//! org` the address of compiled code, `[c] signed_char` plain char's
//! signedness, `[basic]` the BASIC options.
//!
//! The zxbc fallback (DESIGN.md decision 8): a BASIC program that zxc
//! cannot compile yet *only* because of features of later milestones is
//! built by an installed zxbc (`[basic] fallback`, on by default) when it
//! is BASIC alone (no C, no Kit). Every such build is reported (warnings)
//! and logged as compatibility gaps in `build/compat-gaps.log` (a
//! generated file), naming each feature and where it is used.
//!
//! The Game Kit (`kit = true`, `[kit]`): the Kit's modules are found in
//! `[kit] path` (listed with the caller's `list`; see
//! [`build_project_with`]), configured and laid out (see [`crate::kit`]);
//! a compiled main gets the kit profile (the Kit owns the machine) and
//! `#include "kit.h"`, generated from the modules' `;@` lines. The
//! generated files (`build/include/kit.h`, `kit.bas`, `asm.h`,
//! `build/kit.asm`) come back in [`ProjectBuild::generated`] for the
//! caller to write.
//!
//! The result has zx-pack's output (tapes, symbols, entry, report), the
//! program (assembler text with the origin of every line, assembly, IR,
//! `.fdbg` debug info) and the list of files read; errors point at the
//! original files and lines.

pub mod assets;

use std::io;
use std::path::{Path, PathBuf};

use zx_pack::include::{MANIFEST, expand_includes, normalise};
use zx_pack::{BuildError, BuildOutput, Manifest, ProjectFailure, SourceError};

use crate::{AsmInput, AsmPiece, Build, Layout, Options, Origin, Profile, SourceFile};

/// A built project.
#[derive(Clone, Debug)]
pub struct ProjectBuild {
    /// Tapes, symbols, entry and report.
    pub output: BuildOutput,
    /// The program: assembler text and origins, assembly, IR, debug info.
    pub build: Build,
    /// Every project file read, in the order first read.
    pub files: Vec<String>,
    /// Generated files (project path, text): bindings and Kit config.
    pub generated: Vec<(String, String)>,
    /// The Kit's part of the build (modules, layout), if it has one.
    pub kit: Option<crate::kit::KitBuild>,
    /// Compatibility gaps: set when zxbc built the program (the zxbc
    /// fallback), one line per feature zxc does not compile yet
    /// (`file:line:col: [B0xxx] message`).
    pub gaps: Vec<String>,
}

impl ProjectBuild {
    /// Project file and 1-based line of a 1-based line of the assembled
    /// text (`build.asm`): hand-written lines map to their file, compiled
    /// code to its C line; generated and runtime lines to `None`.
    pub fn origin(&self, line: usize) -> Option<(String, usize)> {
        let b = &self.build;
        match *b.origins.get(line.wrapping_sub(1))? {
            Origin::Asm { file, line } => Some((b.asm_sources[file].path.clone(), line as usize)),
            Origin::Code(i) => {
                let loc = b.backend.code[i].loc;
                if loc.is_none() {
                    return None;
                }
                Some((b.module.files.get(loc.file as usize)?.path.clone(), loc.line as usize))
            }
            _ => None,
        }
    }

    /// The debug info as `.fdbg` text.
    pub fn fdbg(&self) -> String {
        self.build.fdbg()
    }

    /// Is any compiled code in the program?
    pub fn compiled(&self) -> bool {
        !self.build.module.functions.is_empty()
    }
}

fn plain(message: String) -> ProjectFailure {
    ProjectFailure { message, errors: Vec::new() }
}

fn lang(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, e)| e)
}

/// The banks the ULA contends on any of `machines` (M10a's cost model):
/// the 128K and +2 the odd ones, the +2A and +3 banks 4-7.
fn contended_banks(machines: &[zx_pack::Machine]) -> Vec<u8> {
    let mut v: Vec<u8> = Vec::new();
    for mm in machines {
        let b: &[u8] = match mm {
            zx_pack::Machine::Spectrum128k | zx_pack::Machine::SpectrumPlus2 => &[1, 3, 5, 7],
            zx_pack::Machine::SpectrumPlus2A | zx_pack::Machine::SpectrumPlus3 => &[4, 5, 6, 7],
            _ => &[],
        };
        v.extend(b);
    }
    v.sort();
    v.dedup();
    v
}

/// Compiler options from a manifest.
pub fn options(m: &Manifest) -> Options {
    Options {
        profile: if m.compile.opt.as_deref() == Some("debug") { Profile::Debug } else { Profile::Release },
        size: m.compile.opt.as_deref() == Some("size"),
        org: m.compile.org,
        signed_char: m.compile.signed_char,
        heap: m.compile.heap,
        checks: m.compile.checks,
        own_float: m.compile.own_float,
        next: m.compile.next.unwrap_or(Options::default().next),
        contended_banks: contended_banks(&m.machines()),
        compact: m.compile.compact.as_deref().and_then(crate::compact::Compact::parse).unwrap_or_default(),
        banks: crate::banking::BankOptions {
            auto: m.compile.banks.is_some(),
            banks: m.compile.banks.clone().unwrap_or_default(),
            fixed: None,
        },
        basic: zxc_basic::Options {
            array_base: m.basic.array_base,
            string_base: m.basic.string_base,
            ignore_case: m.basic.ignore_case,
            sinclair: m.basic.sinclair,
            explicit: m.basic.explicit,
            strict: m.basic.strict,
            main_program: lang(&m.source).eq_ignore_ascii_case("bas"),
            ..zxc_basic::Options::default()
        },
        ..Options::default()
    }
}

/// A `list` for [`build_project_with`]: the file names in a directory of
/// a project on disk (`root`/`dir`).
pub fn lister(root: &Path) -> impl Fn(&str) -> io::Result<Vec<String>> + use<> {
    let root: PathBuf = root.to_path_buf();
    move |dir: &str| {
        let mut out = Vec::new();
        for e in std::fs::read_dir(root.join(dir))? {
            let e = e?;
            if e.file_type()?.is_file()
                && let Some(n) = e.file_name().to_str()
            {
                out.push(n.to_string());
            }
        }
        out.sort();
        Ok(out)
    }
}

fn no_list(dir: &str) -> io::Result<Vec<String>> {
    Err(io::Error::other(format!("this build cannot list directories (looking for the Kit's modules in {dir})")))
}

/// Parse a compiler diagnostic `file:line:col: error: message` (or
/// `file:line: message`).
fn source_error(e: &str) -> Option<SourceError> {
    let mut it = e.splitn(4, ':');
    let file = it.next()?.to_string();
    let line = it.next()?.trim().parse::<usize>().ok()?;
    let third = it.next()?;
    let (column, message) = match third.trim().parse::<usize>() {
        Ok(c) => (c, it.next().unwrap_or("").trim().to_string()),
        Err(_) => (1, format!("{}{}", third.trim(), it.next().map(|r| format!(":{r}")).unwrap_or_default())),
    };
    let message = message.strip_prefix("error: ").unwrap_or(&message).to_string();
    Some(SourceError { file, line, column, message })
}

fn failure(what: &str, errs: Vec<String>) -> ProjectFailure {
    let errors: Vec<SourceError> = errs.iter().filter_map(|e| source_error(e)).collect();
    let n = errs.len();
    let mut message = format!("{n} {what} error{}", if n == 1 { "" } else { "s" });
    if errors.len() < n {
        // Messages without a place: show them in the summary.
        for e in errs.iter().filter(|e| source_error(e).is_none()).take(5) {
            message += &format!("\n{e}");
        }
    }
    ProjectFailure { message, errors }
}

/// The frontends' "kit.h is generated by the project build: run zxc
/// build ..." (ERGONOMICS §3 #34) is misleading inside a project build
/// that does not make the file: name what does. `kit` (the manifest uses
/// the Kit) and `asm` (the project's asm has `;@` declarations) say what
/// was generated.
fn generated_fix(e: String, kit: bool, asm: bool) -> String {
    let Some(head) = e.strip_suffix(zxc_basic::pp::GENERATED) else { return e };
    let name = head.rsplit(' ').next().unwrap_or("");
    let fix = match name {
        "kit.h" | "kit.bas" if !kit => " is generated from the Game Kit, which ferrite-game.toml does not use: add kit = true (or a [kit] section) to ferrite-game.toml",
        "asm.h" | "asm.bas" if !asm => {
            " is generated from the project's asm files with ;@ declarations, and the project has none (list the .asm file in sources; declare its routines with ;@ lines)"
        }
        _ => return e,
    };
    format!("{head}{fix}")
}

/// Build the project described by `manifest`; `read` reads its files.
/// (A project with the Kit needs [`build_project_with`].)
pub fn build_project(
    manifest: &Manifest,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
) -> Result<ProjectBuild, ProjectFailure> {
    build_project_with(manifest, read, &no_list)
}

/// Add an asm file (includes expanded) as a piece of the program.
fn add_asm(path: &str, read: &dyn Fn(&str) -> io::Result<Vec<u8>>, asm: &mut AsmInput, files: &mut Vec<String>) -> Result<(), ProjectFailure> {
    let ex = expand_includes(path, read).map_err(plain)?;
    let mut idx = Vec::new();
    for f in &ex.files {
        let k = match asm.files.iter().position(|x| x.path == *f) {
            Some(k) => k,
            None => {
                let text = read(f).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
                asm.files.push(SourceFile::new(f, &text));
                asm.files.len() - 1
            }
        };
        idx.push((f.clone(), k));
        if !files.contains(f) {
            files.push(f.clone());
        }
    }
    let origins = ex.origins.iter().map(|(f, l)| (idx.iter().find(|(p, _)| p == f).map_or(0, |x| x.1), *l as u32)).collect();
    asm.pieces.push(AsmPiece { text: ex.text, origins });
    Ok(())
}

/// A generated asm file as a piece of the program.
/// The `extern T name[...] __at(0xADDR);` declarations of a generated
/// header: (name, address).
fn at_addresses(text: &str) -> Vec<(String, u16)> {
    let mut out = Vec::new();
    for l in text.lines().filter(|l| l.starts_with("extern ")) {
        let Some((decl, rest)) = l.split_once(" __at(0x") else { continue };
        let Some(addr) = rest.split(')').next().and_then(|h| u16::from_str_radix(h, 16).ok()) else { continue };
        let decl = decl.split('[').next().unwrap_or(decl);
        if let Some(name) = decl.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().filter(|n| !n.is_empty()) {
            out.push((name.to_string(), addr));
        }
    }
    out
}

fn add_generated(path: &str, text: &str, asm: &mut AsmInput, at: Option<usize>) {
    asm.files.push(SourceFile::new(path, text));
    let k = asm.files.len() - 1;
    let piece = AsmPiece { text: text.to_string(), origins: (1..=text.lines().count() as u32).map(|l| (k, l)).collect() };
    match at {
        Some(i) => asm.pieces.insert(i, piece),
        None => asm.pieces.push(piece),
    }
}

/// Build the project described by `manifest`; `read` reads its files and
/// `list` names the files in one of its directories (the Kit's; see
/// [`lister`]).
pub fn build_project_with(
    manifest: &Manifest,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    list: &dyn Fn(&str) -> io::Result<Vec<String>>,
) -> Result<ProjectBuild, ProjectFailure> {
    build_project_adjusted(manifest, read, list, &|_| {})
}

/// [`build_project_with`] for tools that call the program's functions
/// by name (zx-unit): every compiled function is kept, also those the
/// program never references (M12a's `dead-fns` off; the rest of the build
/// is the project's own).
pub fn build_project_for_calls(
    manifest: &Manifest,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    list: &dyn Fn(&str) -> io::Result<Vec<String>>,
) -> Result<ProjectBuild, ProjectFailure> {
    build_project_adjusted(manifest, read, list, &|o| o.opt = o.opt.clone().without("dead-fns"))
}

/// [`build_project_with`] with the compiler's options changed first
/// (tests that need a switch off in one build).
pub fn build_project_adjusted(
    manifest: &Manifest,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    list: &dyn Fn(&str) -> io::Result<Vec<String>>,
    adjust: &dyn Fn(&mut Options),
) -> Result<ProjectBuild, ProjectFailure> {
    let assets = assets::Assets::prepare(manifest,read)?;
    let read = &|name: &str| assets.read(name,read);
    let mut files: Vec<String> = Vec::new();
    let mut asm = AsmInput::default();
    let mut c: Vec<SourceFile> = Vec::new();
    let mut bas: Vec<SourceFile> = Vec::new();
    let main_lang = lang(&manifest.source).to_ascii_lowercase();
    let all: Vec<&String> = std::iter::once(&manifest.source).chain(&manifest.sources).collect();
    for path in all {
        let l = lang(path).to_ascii_lowercase();
        match l.as_str() {
            "c" | "bas" => {
                let bytes = read(path).map_err(|e| plain(format!("{path}: {e}")))?;
                let text = String::from_utf8(bytes).map_err(|_| plain(format!("{path}: not UTF-8 text")))?;
                files.push(normalise(path));
                let f = SourceFile::new(&normalise(path), &text);
                if l == "c" { c.push(f) } else { bas.push(f) }
            }
            "h" | "bi" => {} // read through #include
            _ => add_asm(path, read, &mut asm, &mut files)?,
        }
    }
    let mut o = options(manifest);
    adjust(&mut o);
    // `[compile] profile`: PGO from a stored profile (release builds; the
    // file is watched like a source).
    if let Some(p) = &manifest.compile.profile
        && o.profile == Profile::Release
    {
        let bytes = read(p).map_err(|e| plain(format!("[compile] profile = \"{p}\": {e} (write one with `zxc run --profile-out {p}` or the studio's profiler, or remove the key)")))?;
        let prof = zxc_ir::passes::pgo::Profile::parse(&String::from_utf8_lossy(&bytes)).map_err(|e| plain(format!("{p}: {e}")))?;
        o.pgo = Some(std::sync::Arc::new(prof));
        files.push(normalise(p));
    }
    let compiled = !c.is_empty() || !bas.is_empty();
    let layout = if main_lang == "c" || main_lang == "bas" { Layout::Compiled } else { Layout::AsmMain };
    let mut generated: Vec<(String, String)> = Vec::new();
    let mut headers: Vec<(String, String)> = Vec::new();

    // The Kit: configuration first, the modules the game does not include
    // itself after the game's asm, then the C names of its variables.
    let game_text: String = asm.pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
    // `[kit] strip = true`: leave out unreferenced routines. Off by
    // default: tools (the AI's call_routine, zx-unit) call routines by
    // name that the program itself never references, and asm-only builds
    // stay byte-identical.
    let kit = match &manifest.kit {
        Some(spec) => {
            let mut spec = spec.clone();
            let flag = |k: &str| spec.config.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(k)).map(|(_, v, _)| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off"));
            let (strip, inline) = (flag("strip"), flag("inline"));
            spec.config.retain(|(n, _, _)| !n.eq_ignore_ascii_case("strip") && !n.eq_ignore_ascii_case("inline"));
            o.strip_asm = strip.unwrap_or(false);
            // `[kit] inline = false`: Kit routines are always called.
            if inline == Some(false) {
                o.opt = o.opt.clone().without("asm-inline");
            }
            let spec = &spec;
            let heap = if layout == Layout::Compiled { o.heap.unwrap_or(zxc_rt::DEFAULT_HEAP) } else { 0 };
            let kb = crate::kit::prepare(spec, &game_text, heap, read, list).map_err(|e| failure("Kit", e))?;
            if compiled && !kb.binding_errors.is_empty() {
                return Err(failure("Kit binding", kb.binding_errors.clone()));
            }
            add_generated("build/kit.asm", &kb.config, &mut asm, Some(0));
            for m in &kb.modules {
                if !files.contains(&m.path) {
                    add_asm(&m.path, read, &mut asm, &mut files)?;
                }
            }
            if compiled {
                add_generated("build/kit-names.asm", &kb.aliases, &mut asm, None);
            }
            // The step routines (left out when nothing calls them).
            if !kb.steps.is_empty() {
                add_generated(crate::kit::STEPS_FILE, &kb.steps, &mut asm, None);
                generated.push((crate::kit::STEPS_FILE.into(), kb.steps.clone()));
            }
            if layout == Layout::Compiled {
                o.runtime = zxc_rt::Runtime::Kit;
                o.heap_at = kb.heap_at;
                o.code_limit = kb.code_limit;
                o.rom_float_conflict = kb.rom_float_conflict();
            }
            generated.push(("build/include/kit.h".into(), kb.header.clone()));
            generated.push(("build/include/kit.bas".into(), kb.basic.clone()));
            generated.push(("build/kit.asm".into(), kb.config.clone()));
            headers.push(("kit.h".into(), kb.header.clone()));
            headers.push(("kit.bas".into(), kb.basic.clone()));
            Some(kb)
        }
        None => None,
    };
    assets.attach(&mut asm, &mut files, &mut generated, &mut headers);
    // `asm.h`: the project's own asm routines with `;@` contracts.
    let mut asm_h_warnings: Vec<String> = Vec::new();
    if compiled {
        let kit_files: Vec<&str> = kit.iter().flat_map(|k| k.modules.iter().map(|m| m.path.as_str())).collect();
        let own: Vec<(&SourceFile, zxc_contract::Declarations)> = asm
            .files
            .iter()
            .filter(|f| !kit_files.contains(&f.path.as_str()) && !f.path.starts_with("build/"))
            .map(|f| (f, zxc_contract::parse_source(&f.text)))
            .filter(|(_, d)| !(d.contracts.is_empty() && d.vars.is_empty() && d.consts.is_empty() && d.structs.is_empty()))
            .collect();
        if !own.is_empty() {
            let texts: Vec<&str> = own.iter().map(|(f, _)| f.text.as_str()).collect();
            let values = zxc_contract::bind::values(&texts, &kit.as_ref().map(|k| k.values.clone()).unwrap_or_default());
            let sources: Vec<zxc_contract::bind::Source> =
                own.iter().map(|(f, d)| zxc_contract::bind::Source { file: &f.path, decls: d, text: &f.text }).collect();
            let style = match &kit {
                Some(k) => zxc_contract::bind::Style::asm_with_kit(&k.records),
                None => zxc_contract::bind::Style::asm(),
            };
            let b = zxc_contract::bind::generate(&sources, &|n| values.get(n).copied(), &style);
            // Declarations asm.h leaves out (an unknown type, a bad size):
            // warnings, so a project that built before still builds.
            asm_h_warnings.extend(b.errors.iter().map(|e| format!("{e} (left out of asm.h)")));
            let mut names = String::from("; generated: C names of the project's asm variables\n");
            for (sym, target) in &b.aliases {
                if !crate::kit::defines(&game_text, sym) {
                    names.push_str(&format!("{sym} equ {target}\n"));
                }
            }
            add_generated("build/asm-names.asm", &names, &mut asm, None);
            generated.push(("build/include/asm.h".into(), b.c.clone()));
            generated.push(("build/include/asm.bas".into(), b.basic.clone()));
            headers.push(("asm.h".into(), b.c));
            headers.push(("asm.bas".into(), b.basic));
        }
    }
    // Debugging aid: ZXC_DUMP_GENERATED=DIR writes the generated files
    // there (by their base names) before anything is compiled.
    if let Some(dir) = std::env::var_os("ZXC_DUMP_GENERATED") {
        for (p, text) in &generated {
            let base = p.rsplit('/').next().unwrap_or(p);
            let _ = std::fs::write(std::path::Path::new(&dir).join(base), text);
        }
    }
    let include = |name: &str, system: bool| -> Option<String> {
        // The generated bindings, as "kit.h" or <kit.h> (kit.bas, ...).
        let base = name.strip_prefix("build/include/").unwrap_or(name);
        if let Some((_, h)) = headers.iter().find(|(n, _)| n == base) {
            return Some(h.clone());
        }
        if system {
            return None;
        }
        let bytes = read(name).ok()?;
        String::from_utf8(bytes).ok()
    };
    let has_asm_h = headers.iter().any(|(n, _)| n == "asm.h");
    let (module, mut c_files, mut warnings) = if c.is_empty() {
        (zxc_ir::Module::default(), Vec::new(), Vec::new())
    } else {
        crate::compile_c(&c, &include, &o).map_err(|e| failure("C", e.into_iter().map(|e| generated_fix(e, kit.is_some(), has_asm_h)).collect()))?
    };
    let module = if bas.is_empty() {
        module
    } else {
        let (m, b_files, b_warnings) = match crate::compile_basic_diags(&bas, &include, &o) {
            Ok(x) => x,
            Err(ds) => {
                let alone = c.is_empty() && kit.is_none() && asm.pieces.is_empty() && bas.len() == 1 && main_lang == "bas";
                if manifest.basic.fallback && alone && ds.iter().filter(|d| d.is_error()).all(|d| d.is_unsupported()) {
                    return fallback(manifest, &bas[0], &ds, read, &include, files, generated);
                }
                return Err(failure("BASIC", ds.iter().filter(|d| d.is_error()).map(|d| generated_fix(d.to_string(), kit.is_some(), has_asm_h)).collect()));
            }
        };
        warnings.extend(b_warnings);
        c_files.extend(b_files);
        if module.functions.is_empty() && module.globals.is_empty() {
            m
        } else {
            zxc_ir::link::link(m, module).map_err(|e| failure("link", e))?
        }
    };
    for (p, _) in &c_files {
        if !p.starts_with('<') && !files.contains(p) {
            files.push(p.clone());
        }
    }
    let incbin = |name: &str| read(name).ok();
    let mut build = if layout == Layout::AsmMain && c.is_empty() {
        // Plain asm project: nothing compiled, assembled as written.
        crate::build_program(module, &asm, &Options { start: false, ..o }, c_files, layout, &incbin)
    } else {
        crate::build_program(module, &asm, &o, c_files, layout, &incbin)
    }
    .map_err(|e| failure("build", e))?;
    // kit.h and asm.h give the compiler the addresses of tables at EQUs
    // (`__at`): they must be what the assembler made of them.
    let mut at_errors = Vec::new();
    for (h, text) in &headers {
        for (name, addr) in at_addresses(text) {
            match build.assembly.symbol(&format!("_{name}")) {
                Some(a) if a != addr => at_errors.push(format!("{h}: {name} __at(0x{addr:04X}), but the assembler put it at ${a:04X} (internal error: please report)")),
                _ => {}
            }
        }
    }
    if !at_errors.is_empty() {
        return Err(failure("Kit binding", at_errors));
    }
    // 128K banking (M8): only on machines that page $7FFD.
    if build.bank_map.is_some() {
        use zx_pack::{Machine, Target};
        let small: Vec<Machine> =
            manifest.machines().into_iter().filter(|x| matches!(x, Machine::Spectrum16k | Machine::Spectrum48k | Machine::TimexTc2048)).collect();
        if manifest.model != Target::Spectrum128k || !small.is_empty() {
            let what = if manifest.model != Target::Spectrum128k { "model is \"48k\"".to_string() } else { format!("models has {}", small.iter().map(|x| x.id()).collect::<Vec<_>>().join(", ")) };
            return Err(failure(
                "build",
                vec![format!(
                    "this program has code or data in 128K banks, but the manifest's {what}: set model = \"128k\" (and models to 128K machines only)"
                )],
            ));
        }
    }
    build.warnings.splice(0..0, asm_h_warnings.into_iter().chain(warnings));

    // Package the image (without the zero-initialised data).
    let mut assembly = build.assembly.clone();
    assembly.chunks = build.image();
    if layout == Layout::Compiled {
        assembly.entry = Some(build.entry);
    }
    let output = zx_pack::package(manifest, &assembly, read).map_err(|e| match e {
        BuildError::Manifest { line, message } => ProjectFailure {
            message: format!("{MANIFEST} line {line}: {message}"),
            errors: vec![SourceError { file: MANIFEST.into(), line, column: 1, message }],
        },
        e => plain(e.to_string()),
    })?;
    Ok(ProjectBuild { output, build, files, generated, kit, gaps: Vec::new() })
}

/// The zxbc fallback: build a BASIC-only program with an installed zxbc
/// (whole program, `-f bin` at `[compile] org`) and package the binary as
/// the program's one block; every unsupported feature is a gap.
fn fallback(
    manifest: &Manifest,
    main: &SourceFile,
    diags: &[zxc_basic::Diagnostic],
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    include: &dyn Fn(&str, bool) -> Option<String>,
    mut files: Vec<String>,
    mut generated: Vec<(String, String)>,
) -> Result<ProjectBuild, ProjectFailure> {
    let unsupported: Vec<&zxc_basic::Diagnostic> = diags.iter().filter(|d| d.is_error()).collect();
    let Some(zxbc) = crate::zxbc::find_for_project(manifest.basic.zxbc.as_deref()) else {
        let mut f = failure("BASIC", unsupported.iter().map(|d| d.to_string()).collect());
        f.message += "\nno zxbc found for the fallback: install zxbc and set [basic] zxbc = \"/path/to/zxbc\" (or fallback = \"none\")";
        return Err(f);
    };
    // The files zxbc needs: the main program and what it includes.
    let o = options(manifest);
    let (_, read_files, _) = zxc_basic::parse_source(&zxc_basic::Source { path: &main.path, text: &main.text }, include, &o.basic);
    for (p, _) in &read_files {
        if !files.contains(p) {
            files.push(p.clone());
        }
    }
    let org = manifest.compile.org.unwrap_or(0x8000);
    let zo = crate::zxbc::ZxbcOptions {
        org,
        heap: manifest.compile.heap,
        array_base: o.basic.array_base,
        string_base: o.basic.string_base,
        ignore_case: o.basic.ignore_case,
        explicit: o.basic.explicit,
        strict: o.basic.strict,
        ..Default::default()
    };
    let out = crate::zxbc::compile(&zxbc, &read_files, &zo).map_err(|e| {
        let mut f = failure("zxbc", e.lines().map(str::to_string).collect());
        f.message = format!("the zxbc fallback failed:\n{}", f.message);
        f
    })?;
    let gaps: Vec<String> = unsupported
        .iter()
        .map(|d| format!("{}:{}:{}: [{}] {}", d.file, d.line, d.col, d.code.unwrap_or(""), d.message))
        .collect();
    let log = format!(
        "# Compatibility gaps: zxc cannot compile these features yet, so zxbc {} built {} (fallback).\n{}\n",
        out.version,
        main.path,
        gaps.join("\n")
    );
    generated.push(("build/compat-gaps.log".into(), log));
    // The binary as an asm program: one INCBIN at its origin, zxbc's
    // labels for the debugger and tests.
    let bin_name = "build/zxbc.bin";
    let mut text = format!("; generated: {} built by zxbc {} (the zxbc fallback)\n        org {org}\n__zxbc_start:\n        incbin \"{bin_name}\"\n", main.path, out.version);
    let mut seen = std::collections::HashSet::new();
    for (n, a) in &out.map {
        let ok = n.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && n != "__zxbc_start";
        if ok && seen.insert(n.clone()) {
            text += &format!("{n} equ {a}\n");
        }
    }
    let mut asm = AsmInput::default();
    add_generated("build/zxbc.asm", &text, &mut asm, None);
    let bin = out.bin.clone();
    let incbin = move |name: &str| if name == bin_name { Some(bin.clone()) } else { None };
    let mut build = crate::build_program(zxc_ir::Module::default(), &asm, &Options { start: false, ..o }, Vec::new(), Layout::AsmMain, &incbin)
        .map_err(|e| failure("build", e))?;
    build.entry = org;
    build.warnings.push(format!(
        "built by zxbc {} (the zxbc fallback): {} compatibility gap{}, logged in build/compat-gaps.log",
        out.version,
        gaps.len(),
        if gaps.len() == 1 { "" } else { "s" }
    ));
    for g in &gaps {
        build.warnings.push(format!("{g} (built by zxbc {}: a compatibility gap)", out.version));
    }
    build.warnings.extend(out.messages.iter().map(|m| format!("zxbc: {m}")));
    let mut assembly = build.assembly.clone();
    assembly.chunks = build.image();
    assembly.entry = Some(org);
    let output = zx_pack::package(manifest, &assembly, read).map_err(|e| plain(e.to_string()))?;
    Ok(ProjectBuild { output, build, files, generated, kit: None, gaps })
}
