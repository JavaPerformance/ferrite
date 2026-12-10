//! Ferrite’s independent Rust implementation of the Boriel ZX BASIC dialect.
//! José Manuel Rodríguez de la Rosa (“Boriel”) and contributors developed the
//! upstream language and compiler. See `licenses/boriel/README.md` in the
//! repository for credits and the upstream licence terms.
//!
//! Preprocessor ([`pp`]), lexer
//! ([`lex`]), parser ([`parse`]), type checker and lowering to zxc-ir
//! ([`lower`]), the inline-assembler adapter ([`asm`]), the table of
//! features of later milestones ([`unsupported`]) and a generator of
//! typed programs for differential testing ([`fuzz`]).
//!
//! Designed from Boriel's public documentation and from zxbc's
//! observable behaviour only (clean room, see DESIGN.md); every rule the
//! documentation leaves open was settled by an oracle experiment that is
//! a named test in `crates/zxc/tests/basic_oracle.rs`.

#![forbid(unsafe_code)]

pub mod asm;
pub mod ast;
pub mod demote;
pub mod fuzz;
pub mod lex;
pub mod library;
pub mod lower;
pub mod parse;
pub mod pp;
pub mod unsupported;

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub severity: Severity,
    pub message: String,
    /// `B0xxx` for a feature of a later milestone (an "unsupported"
    /// error, which the zxbc fallback may take over).
    pub code: Option<&'static str>,
    /// Extra lines (`note: ...`).
    pub notes: Vec<String>,
}

impl Diagnostic {
    pub fn new(file: &str, line: u32, col: u32, severity: Severity, message: String) -> Diagnostic {
        Diagnostic { file: file.to_string(), line, col, severity, message, code: None, notes: Vec::new() }
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// An "unsupported feature" error (a `B` code).
    pub fn is_unsupported(&self) -> bool {
        self.code.is_some_and(|c| c.starts_with('B'))
    }

    /// A zxc extension zxbc has no equivalent for (a `Z` code; only
    /// `check --compat` reports them).
    pub fn is_extension(&self) -> bool {
        self.code.is_some_and(|c| c.starts_with('Z'))
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let kind = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let code = self.code.map_or(String::new(), |c| format!("[{c}]"));
        write!(f, "{}:{}:{}: {kind}{code}: {}", self.file, self.line, self.col, self.message)?;
        for n in &self.notes {
            write!(f, "\n  note: {n}")?;
        }
        Ok(())
    }
}

/// Options that change a program's meaning (zxbc's command-line options;
/// `[basic]` in the manifest).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// `--array-base`: the default lower bound of arrays (0 or 1).
    pub array_base: u8,
    /// `--string-base`: the index of a string's first character (0 or 1).
    pub string_base: u8,
    /// `--ignore-case`: identifiers are case-insensitive.
    pub ignore_case: bool,
    /// `--explicit`: every variable must be declared with DIM.
    pub explicit: bool,
    /// `--strict`: every declaration must give its type.
    pub strict: bool,
    /// `-D NAME=VALUE`.
    pub defines: Vec<(String, String)>,
    /// Statement markers and variable declarations (always on; kept for
    /// symmetry with the C frontend).
    pub debug: bool,
    /// The first source is the main program (`false`: the program starts
    /// in C or asm and the BASIC sources hold SUBs, FUNCTIONs and globals).
    pub main_program: bool,
    /// `--sinclair`: zxbc's Sinclair compatibility (array and string base
    /// 1, case-insensitive, POINT/ATTR/SCREEN$ without their includes),
    /// and the ROM's graphics exactly: 176 lines, the ROM's line, circle
    /// and arc pixels.
    pub sinclair: bool,
    /// The rom profile: the ROM's tape and printer routines are there
    /// (`false`: a Kit game, which owns the machine).
    pub rom: bool,
    /// Float demotion (`demote.rs`; release builds, `--fno-demote`): a
    /// FOR loop over a Float counter that provably holds 16-bit integers
    /// runs on an integer, with the same bytes wherever they are seen.
    pub demote: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            array_base: 0,
            string_base: 0,
            ignore_case: false,
            explicit: false,
            strict: false,
            defines: Vec::new(),
            debug: true,
            main_program: true,
            sinclair: false,
            rom: true,
            demote: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Source<'a> {
    pub path: &'a str,
    pub text: &'a str,
}

#[derive(Clone, Debug)]
pub struct Output {
    pub module: zxc_ir::Module,
    pub warnings: Vec<Diagnostic>,
    /// Every file read (path, text), for `.fdbg` hashes.
    pub files: Vec<(String, String)>,
    /// Hand-written assembler symbols the program's ASM blocks name (the
    /// driver links the runtime modules and Kit routines they use).
    pub asm_symbols: Vec<String>,
}

/// The include files of `#include <name>` that the runtime provides (in
/// any case, `<MemCopy.bas>`, as zxbc finds them).
pub fn library_include(name: &str) -> Option<&'static str> {
    lower::LIBRARY.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, t)| *t)
}

/// A library include's own name (`<MemCopy.bas>` is `memcopy.bas`), so
/// `#pragma once` sees one file whatever the case.
pub fn library_name(name: &str) -> Option<&'static str> {
    lower::LIBRARY.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(n, _)| *n)
}

/// Preprocess and parse one source (and its includes).
pub fn parse_source(
    src: &Source,
    include: &dyn Fn(&str, bool) -> Option<String>,
    opts: &Options,
) -> (ast::Program, Vec<(String, String)>, Vec<Diagnostic>) {
    let inc = |name: &str, system: bool| -> Option<String> {
        if system && let Some(t) = library_include(name) {
            return Some(t.to_string());
        }
        include(name, system)
    };
    let mut pp = pp::Pp::new(&inc);
    for (n, v) in &opts.defines {
        pp.define(n, v);
    }
    pp.define("__ZXC__", "1");
    pp.run_file(src.path, src.text);
    let mut diags = std::mem::take(&mut pp.diags);
    let files = std::mem::take(&mut pp.files);
    let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    let lx = lex::Lexer::new(&pp.out).run();
    for (f, l, c, m) in &lx.errors {
        diags.push(Diagnostic::new(&names[*f as usize], *l, *c, Severity::Error, m.clone()));
    }
    let mut p = parse::Parser::new(lx.toks, &names);
    let mut prog = p.program();
    prog.missing_library = diags.iter().any(|d| d.code == Some(unsupported::feature("library").code));
    diags.append(&mut p.diags);
    (prog, files, diags)
}

/// Compile a whole program: the first source is the main program, the
/// others are lowered into the same module (their top-level statements
/// are not run; they hold SUBs, FUNCTIONs and globals). Returns every
/// error (`check --compat` lists all unsupported features at once).
pub fn compile(
    sources: &[Source],
    include: &dyn Fn(&str, bool) -> Option<String>,
    opts: &Options,
) -> Result<Output, Vec<Diagnostic>> {
    compile_ext(sources, include, opts).0
}

/// `compile`, and the zxc extensions the program uses.
fn compile_ext(
    sources: &[Source],
    include: &dyn Fn(&str, bool) -> Option<String>,
    opts: &Options,
) -> (Result<Output, Vec<Diagnostic>>, Vec<Diagnostic>) {
    // --sinclair: zxbc's array and string base 1, case-insensitive.
    let mut sopts = opts.clone();
    if opts.sinclair {
        sopts.array_base = 1;
        sopts.string_base = 1;
        sopts.ignore_case = true;
    }
    let opts = &sopts;
    let mut diags = Vec::new();
    let mut units = Vec::new();
    let mut files: Vec<(String, String)> = Vec::new();
    let mut add = |src: &Source, diags: &mut Vec<Diagnostic>, units: &mut Vec<lower::Unit>| {
        let (prog, fs, mut d) = parse_source(src, include, opts);
        diags.append(&mut d);
        units.push(lower::Unit { prog, files: fs.iter().map(|f| f.0.clone()).collect() });
        for f in fs {
            if !files.iter().any(|x| x.0 == f.0) {
                files.push(f);
            }
        }
    };
    for src in sources {
        add(src, &mut diags, &mut units);
    }
    // The Kit's generated bindings outside a project build: that one error
    // (every Kit name would be unknown after it).
    if diags.iter().any(|d| d.message.ends_with(pp::GENERATED)) {
        diags.retain(|d| d.message.ends_with(pp::GENERATED));
        return (Err(diags), Vec::new());
    }
    // zxc's arc routine, when a DRAW has an angle (default graphics).
    let arc = |s: &ast::Stmt| matches!(s, ast::Stmt::Graphics(ast::Graphic::Draw, _, a, _) if a.len() == 3);
    if !opts.sinclair && units.iter().any(|u| u.prog.any_stmt(&arc)) {
        add(&Source { path: "zxc/arc.bas", text: lower::ARC_BAS }, &mut diags, &mut units);
    }
    let (module, asm_symbols, mut d) = lower::program(&units, opts);
    diags.append(&mut d);
    let (mut exts, diags): (Vec<Diagnostic>, Vec<Diagnostic>) = diags.into_iter().partition(|d| d.is_extension());
    // zxc's own library code uses its extensions freely.
    exts.retain(|d| !d.file.starts_with("zxc/"));
    let exts = summarize_generated(exts, &files);
    let (errors, warnings): (Vec<Diagnostic>, Vec<Diagnostic>) = diags.into_iter().partition(|d| d.is_error());
    if !errors.is_empty() {
        let mut all = errors;
        all.extend(warnings);
        return (Err(all), exts);
    }
    if let Err(es) = zxc_ir::verify::module(&module) {
        let file = sources.first().map_or(String::new(), |s| s.path.to_string());
        return (
            Err(es
                .into_iter()
                .map(|m| Diagnostic::new(&file, 0, 0, Severity::Error, format!("internal error: invalid IR: {m}")))
                .collect()),
            exts,
        );
    }
    (Ok(Output { module, warnings, files, asm_symbols }), exts)
}

/// A file the project build generated (kit.bas, asm.bas: their first
/// line says so).
fn is_generated(text: &str) -> bool {
    let first = text.lines().next().unwrap_or("");
    first.starts_with("' build/") && first.contains(" - generated from ") && first.ends_with(" - do not edit")
}

/// The zxc extensions in generated bindings, one line per file (ERGONOMICS
/// F17): `kit.bas (generated): 96 DECLARE ... CONTRACT (Z0104), ...:
/// zxc-only; zxbc cannot build this program`, before the uses in the
/// program's own files, which stay one per line.
fn summarize_generated(exts: Vec<Diagnostic>, files: &[(String, String)]) -> Vec<Diagnostic> {
    let generated: Vec<&str> = files.iter().filter(|(_, t)| is_generated(t)).map(|(p, _)| p.as_str()).collect();
    let (gen_exts, own): (Vec<Diagnostic>, Vec<Diagnostic>) = exts.into_iter().partition(|d| generated.contains(&d.file.as_str()));
    let mut out = Vec::new();
    for g in generated {
        // Counts by code, the declarations first.
        let mut counts: Vec<(&'static str, usize)> = Vec::new();
        for d in gen_exts.iter().filter(|d| d.file == g) {
            let c = d.code.unwrap_or("");
            match counts.iter_mut().find(|x| x.0 == c) {
                Some(x) => x.1 += 1,
                None => counts.push((c, 1)),
            }
        }
        if counts.is_empty() {
            continue;
        }
        let rank = |c: &str| ["Z0104", "Z0103", "Z0101", "Z0102"].iter().position(|x| *x == c).unwrap_or(4);
        counts.sort_by_key(|(c, _)| (rank(c), *c));
        let parts: Vec<String> = counts.iter().map(|(c, n)| format!("{n} {} ({c})", unsupported::extension_short(c))).collect();
        let base = g.rsplit('/').next().unwrap_or(g).trim_start_matches('<').trim_end_matches('>');
        let mut d = Diagnostic::new(
            g,
            1,
            1,
            Severity::Warning,
            format!("{base} (generated): {}: zxc-only; zxbc cannot build this program", parts.join(", ")),
        );
        d.code = Some(unsupported::GENERATED_CODE);
        out.push(d);
    }
    out.extend(own);
    out
}

/// Compile one source with no include files (tests, tools).
pub fn compile_one(path: &str, text: &str) -> Result<Output, Vec<Diagnostic>> {
    compile(&[Source { path, text }], &|_, _| None, &Options::default())
}

/// `zxc check --compat`: every unsupported feature of the program (all
/// of them, not just the first), and the other errors.
pub fn check_compat(
    sources: &[Source],
    include: &dyn Fn(&str, bool) -> Option<String>,
    opts: &Options,
) -> Vec<Diagnostic> {
    let (r, exts) = compile_ext(sources, include, opts);
    let mut ds = match r {
        Ok(o) => o.warnings,
        Err(ds) => ds,
    };
    ds.extend(exts);
    // Graphics: the default pixels are the Kit's (user decision,
    // 2026-12-07), which differ from the ROM's at ties.
    if !opts.sinclair {
        for src in sources {
            let (prog, _, _) = parse_source(src, include, opts);
            // The first graphics statement, also inside loops and SUBs.
            let first = std::cell::Cell::new(None);
            let gfx = |st: &ast::Stmt| {
                let hit = matches!(st, ast::Stmt::Graphics(..));
                if hit {
                    first.set(Some(st.loc()));
                }
                hit
            };
            if prog.any_stmt(&gfx) {
                let l = first.get().unwrap_or(zxc_ir::Loc { file: 0, line: 1, col: 1 });
                ds.push(Diagnostic::new(
                    src.path,
                    l.line,
                    l.col,
                    Severity::Warning,
                    "graphics: zxc draws with the Kit's fast pixel routines, which can choose other pixels than the ROM's (and zxbc's) where a line ties; programs that rely on the ROM's exact pixels, such as POINT tests after DRAW, should use --sinclair".into(),
                ));
                break;
            }
        }
    }
    ds
}
