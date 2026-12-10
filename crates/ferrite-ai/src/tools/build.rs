//! Project tools: new_project, project_info, assemble, build (zx-pack
//! manifest -> tapes), run_build (load the built tape and run the game).
//!
//! Projects build through the compilers' driver (`zxc::project`, the one
//! build path of the studio, the unit tests and ferrite-games): assembler
//! sources with their `include "file"` lines expanded (relative to the
//! including file), C and BASIC sources compiled, the program packaged by
//! zx-pack.
//! Errors are reported against the original files and lines. Every file is
//! read through the workspace: nothing outside the project.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io;

use serde_json::json;
use zx::Model;
use zx_pack::include::normalise;
use zx_pack::{Manifest, ProjectFailure, SourceError, Target};
use zxc::project::ProjectBuild;

use super::machine::{self, screenshot_png};
use super::{ApprovalKind, ApprovalRequest, Args, Effect, Tool, ToolOutput, object};
use crate::keys::InputScript;
use crate::ocr;
use crate::project::{self, NewProject};
use crate::workspace::{BuildInfo, Workspace, split_relative};

pub const MANIFEST: &str = "ferrite-game.toml";
/// Where build writes the tapes.
pub const BUILD_DIR: &str = "build";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "project_info",
            "Summary of the project: directory, manifest settings, source files, last build, the machine's model, \
             and whether the Ferrite Game Kit is available. Call it first in a new session.",
            Effect::ReadOnly,
            object(json!({}), &[]),
            project_info,
        ),
        Tool::new(
            "new_project",
            "Create and build-check a ZX Spectrum game. Choose language asm (default), c or basic and a kit or minimal template. Kit projects include their engine sources. Existing files require overwrite=true.",
            Effect::Writes,
            object(
                json!({
                    "name": {"type": "string", "maxLength": 10, "description": "Tape program name, up to 10 characters (letters, digits, _)."},
                    "title": {"type": "string", "maxLength": 32, "description": "Game title (shown on screen, TZX info)."},
                    "author": {"type": "string", "maxLength": 64},
                    "model": {"type": "string", "enum": ["48k", "128k"], "description": "Target machine. Default 48k."},
                    "language": {"type":"string","enum":["asm","c","basic"],"description":"Default asm."},
                    "template": {"type": "string", "enum": ["kit", "minimal"]},
                    "overwrite": {"type": "boolean", "description": "Replace existing project files. Default false."}
                }),
                &["name"],
            ),
            new_project,
        )
        .approval(|ws, a| {
            let mut v = Vec::new();
            if let Ok((_, template, _)) = prepare_template(ws, a) {
                for (path, _) in template.files.iter().filter(|(path, _)| ws.exists(path)) {
                    v.push(ApprovalRequest {
                        tool: "new_project".into(),
                        kind: ApprovalKind::OverwriteFile { path: path.clone() },
                        summary: format!("replace {path} with a new project template"),
                        proposal: None,
                    });
                }
            }
            if v.is_empty() {
                v.push(ApprovalRequest {
                    tool: "new_project".into(),
                    kind: ApprovalKind::CreateFile { path: MANIFEST.into() },
                    summary: format!("create a new game project '{}'", a.str("name").unwrap_or("")),
                    proposal: None,
                });
            }
            v
        }),
        Tool::new(
            "assemble",
            "Assemble a source file with include expansion (default: the manifest's source, which builds the whole \
             project as build does, C and BASIC sources too, without writing files) and report errors as file:line:col with \
             the offending line, or the memory used (address ranges), the entry point and the symbols. Fast: use it \
             after every edit. Optional: a listing for a line range (addresses and bytes per source line), load=true \
             to poke the code into the machine's memory, run=true to also jump to the entry point (a quick test \
             without building a tape).",
            Effect::Machine,
            object(
                json!({
                    "path": {"type": "string", "description": "Source file. Default: the manifest's source."},
                    "symbols": {"type": "string", "description": "Show symbols containing this text (\"*\" = all). Default: the first 40 by address."},
                    "listing": {
                        "type": "object",
                        "properties": {
                            "file": {"type": "string", "description": "Which source file's lines (default the main file)."},
                            "from_line": {"type": "integer", "minimum": 1},
                            "to_line": {"type": "integer", "minimum": 1}
                        },
                        "additionalProperties": false
                    },
                    "load": {"type": "boolean", "description": "Poke the assembled bytes into memory. Default false."},
                    "run": {"type": "boolean", "description": "Load and set PC to the entry point (the machine must be booted). Default false."}
                }),
                &[],
            ),
            assemble,
        ),
        Tool::new(
            "compile",
            "Compile the project's C and BASIC without writing anything: the errors and warnings at file:line, code \
             and data sizes, the compiled functions (C functions, BASIC SUBs/FUNCTIONs), BASIC features zxc does not \
             compile yet (built by the zxbc fallback, each logged as a gap); with function (a C or BASIC function's \
             name), or file with from_line/to_line, the generated Z80 code with its source lines, addresses and \
             T-states per instruction, and the registers the function takes and returns (its contract under its \
             calling convention).",
            Effect::ReadOnly,
            object(
                json!({
                    "function": {"type": "string", "description": "A compiled C function or BASIC SUB/FUNCTION by name."},
                    "file": {"type": "string", "description": "A C or BASIC file: the code of its lines from_line..to_line."},
                    "from_line": {"type": "integer", "minimum": 1},
                    "to_line": {"type": "integer", "minimum": 1}
                }),
                &[],
            ),
            compile,
        ),
        Tool::new(
            "build",
            "Build the game from ferrite-game.toml: assemble (and compile C and BASIC sources), compress blocks (ZX0), and \
             write the .tap and/or .tzx with a BASIC loader into build/. Returns the build report (blocks, sizes, \
             compression, load addresses, entry, CLEAR, tape playing time) or the errors.",
            Effect::Writes,
            object(json!({}), &[]),
            build,
        )
        .approval(|ws, _| build_approval(ws)),
        Tool::new(
            "run_build",
            "Build, then load the built tape into a freshly reset machine of the manifest's model (LOAD \"\" is typed \
             and the tape plays), run until the game's entry point is reached, then run frames_after more frames \
             (with an optional input script). Returns how long loading took, the status and the screen text; set \
             screenshot=true to see the screen. This is the real end-to-end test of the game.",
            Effect::Writes,
            object(
                json!({
                    "format": {"type": "string", "enum": ["tap", "tzx"], "description": "Which tape to load. Default: tap if built."},
                    "max_load_frames": {"type": "integer", "minimum": 50, "maximum": 30000, "description": "Give up loading after this many frames. Default 3000."},
                    "frames_after": {"type": "integer", "minimum": 0, "maximum": 30000, "description": "Frames to run after the entry point. Default 100."},
                    "inputs": machine::inputs_schema(),
                    "joystick_kind": {"type": "string", "enum": ["kempston", "sinclair1", "sinclair2", "cursor", "fuller"]},
                    "screenshot": {"type": "boolean", "description": "Return a screenshot at the end. Default false."},
                    "scale": machine::scale_schema()
                }),
                &[],
            ),
            run_build,
        )
        .approval(|ws, _| build_approval(ws)),
    ]
}

fn build_approval(ws: &Workspace) -> Vec<ApprovalRequest> {
    let outputs = ws
        .read_text(MANIFEST)
        .ok()
        .and_then(|t| Manifest::parse(&t).ok())
        .map(|m| output_paths(&m))
        .unwrap_or_default();
    vec![ApprovalRequest {
        tool: "build".into(),
        kind: ApprovalKind::BuildOutput { paths: outputs.clone() },
        summary: format!("write the build output ({})", if outputs.is_empty() { "build/".into() } else { outputs.join(", ") }),
        proposal: None,
    }]
}

fn output_paths(m: &Manifest) -> Vec<String> {
    let mut v: Vec<String> = m
        .formats
        .iter()
        .map(|f| format!("{BUILD_DIR}/{}.{}", m.output_name(), f.extension()))
        .collect();
    // The generated bindings (kit.h, asm.h, kit.bas, ...) of a Kit, C or
    // BASIC project.
    if m.kit.is_some()
        || std::iter::once(&m.source).chain(&m.sources).any(|f| {
            let f = f.to_ascii_lowercase();
            f.ends_with(".c") || f.ends_with(".bas")
        })
    {
        v.push(format!("{BUILD_DIR}/include/ (generated bindings)"));
    }
    v
}

/// What was assembled: the assembler text, where each of its lines came
/// from, and every file read.
#[derive(Clone, Debug, Default)]
pub struct Expanded {
    pub text: String,
    /// (file, 1-based line) of each line of `text` (`?` and the line
    /// itself for lines the build generated).
    pub origins: Vec<(String, usize)>,
    /// Every file read, in order.
    pub files: Vec<String>,
}

impl Expanded {
    /// "file:line" of a line of the text.
    pub fn origin(&self, line: usize) -> (String, usize) {
        self.origins.get(line.wrapping_sub(1)).cloned().unwrap_or_else(|| ("?".into(), line))
    }
}

impl From<zx_pack::Expanded> for Expanded {
    fn from(e: zx_pack::Expanded) -> Expanded {
        Expanded { text: e.text, origins: e.origins, files: e.files }
    }
}

impl From<&ProjectBuild> for Expanded {
    fn from(b: &ProjectBuild) -> Expanded {
        let origins = (1..=b.build.origins.len()).map(|l| b.origin(l).unwrap_or_else(|| ("?".into(), l))).collect();
        Expanded { text: b.build.asm.clone(), origins, files: b.files.clone() }
    }
}

/// Read a project file for a build, through the workspace (no links, not
/// the designer's own directory); a path that climbs out of the project
/// (`include "../x"`) is refused.
pub(super) fn reader(ws: &Workspace) -> impl Fn(&str) -> io::Result<Vec<u8>> + '_ {
    move |p: &str| {
        let rel = normalise(p);
        if rel.split('/').next() == Some("..") {
            return Err(io::Error::other("outside the project"));
        }
        // The callers name the file.
        ws.read(&rel).map_err(|e| io::Error::other(e.strip_prefix(&format!("'{rel}': ")).unwrap_or(&e).to_string()))
    }
}

/// List a project directory for the build (the Kit's modules): inside the
/// project only, like `reader`.
pub(super) fn lister(ws: &Workspace) -> impl Fn(&str) -> io::Result<Vec<String>> + '_ {
    move |d: &str| {
        let rel = normalise(d);
        if rel.split('/').next() == Some("..") {
            return Err(io::Error::other("outside the project"));
        }
        let p = if rel.is_empty() { ws.root().to_path_buf() } else { ws.resolve(&rel).map_err(io::Error::other)? };
        let mut out = Vec::new();
        for e in std::fs::read_dir(&p)? {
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

/// Expand `include "file"` lines recursively (paths relative to the
/// including file).
pub fn expand_includes(ws: &Workspace, file: &str) -> Result<Expanded, String> {
    let file = split_relative(file)?.join("/");
    zx_pack::include::expand_includes(&file, &reader(ws)).map(Expanded::from)
}

/// A failed build as text: the summary, then each error at its file and
/// line with that line of the source.
fn failure_text(ws: &Workspace, f: &ProjectFailure) -> String {
    if f.errors.is_empty() {
        return format!("build failed: {}", f.message);
    }
    let (head, rest) = f.message.split_once('\n').unwrap_or((&f.message, ""));
    let mut s = format!("{head}:\n");
    let mut texts: HashMap<&str, Option<String>> = HashMap::new();
    for e in f.errors.iter().take(30) {
        let _ = writeln!(s, "{}:{}:{}: {}", e.file, e.line, e.column, e.message);
        let text = texts.entry(&e.file).or_insert_with(|| ws.read_text(&e.file).ok());
        if let Some(src) = text.as_deref().and_then(|t| t.lines().nth(e.line.wrapping_sub(1))) {
            let _ = writeln!(s, "    {:5} | {}", e.line, src.trim_end());
        }
    }
    if f.errors.len() > 30 {
        let _ = writeln!(s, "[... {} more errors]", f.errors.len() - 30);
    }
    if !rest.is_empty() {
        let _ = writeln!(s, "{rest}");
    }
    s
}

pub(crate) fn read_manifest(ws: &Workspace) -> Result<Manifest, String> {
    let text = ws.read_text(MANIFEST).map_err(|e| format!("{e} (create a project with new_project)"))?;
    Manifest::parse(&text).map_err(|e| format!("{MANIFEST}: {e}"))
}

/// The manifest for a quick build of the program only (assemble,
/// call_routine): no compression (ZX0 is most of a build's time), no
/// tapes, no binary blocks or loading screen.
fn quick(m: &Manifest) -> Manifest {
    let mut m = m.clone();
    m.compress = false;
    m.blocks.retain(|b| b.file.is_none());
    for b in &mut m.blocks {
        b.compress = Some(false);
    }
    m.screen = None;
    m.formats.clear();
    m.turbo = None;
    m
}

/// Assemble `path`: the project when it is the manifest's source (built
/// like `build`, C and `sources` too, without writing anything), else that
/// one assembler file with its includes and INCBINs.
pub(crate) fn assemble_file(ws: &Workspace, path: &str) -> Result<(z80_asm::Assembly, Expanded), String> {
    let path = split_relative(path)?.join("/");
    if let Ok(m) = read_manifest(ws)
        && path == normalise(&m.source)
    {
        // (every function kept: call_routine calls them by name, M12a)
        let b = zxc::project::build_project_for_calls(&quick(&m), &reader(ws), &lister(ws)).map_err(|f| failure_text(ws, &f))?;
        let mut asm = b.build.assembly.clone();
        asm.chunks = b.build.image();
        asm.entry = b.output.entry;
        return Ok((asm, Expanded::from(&b)));
    }
    let read = reader(ws);
    let ex = zx_pack::include::expand_includes(&path, &read)?;
    let incbin = |name: &str| read(name).ok();
    z80_asm::assemble_with(&ex.text, &incbin).map(|a| (a, ex.clone().into())).map_err(|errors| {
        let errors: Vec<SourceError> = errors
            .iter()
            .map(|e| {
                let (file, line) = ex.origin(e.line).map_or(("?".into(), e.line), |(f, l)| (f.to_string(), l));
                SourceError { file, line, column: e.column, message: e.message.clone() }
            })
            .collect();
        let n = errors.len();
        failure_text(ws, &ProjectFailure { message: format!("{n} assembler error{}", if n == 1 { "" } else { "s" }), errors })
    })
}

/// Build the project (`zxc::project`). Does not write anything.
pub(crate) fn build_project(ws: &Workspace) -> Result<(ProjectBuild, Manifest), String> {
    let manifest = read_manifest(ws)?;
    let b = zxc::project::build_project_with(&manifest, &reader(ws), &lister(ws)).map_err(|f| failure_text(ws, &f))?;
    Ok((b, manifest))
}

/// [`build_project`] for the tools that show and call compiled functions
/// by name (compile, routines, call_routine): every function is kept,
/// also those the program never calls, which a release build leaves out
/// (M12a's `dead-fns`), as zx-unit does.
pub(crate) fn build_project_for_calls(ws: &Workspace) -> Result<(ProjectBuild, Manifest), String> {
    let manifest = read_manifest(ws)?;
    let b = zxc::project::build_project_for_calls(&manifest, &reader(ws), &lister(ws)).map_err(|f| failure_text(ws, &f))?;
    Ok((b, manifest))
}

fn model_for(m: &Manifest) -> Model {
    match m.model {
        Target::Spectrum128k => Model::Spectrum128k,
        _ => Model::Spectrum48k,
    }
}

fn chunks_text(a: &z80_asm::Assembly) -> String {
    let mut s = String::new();
    let total: usize = a.chunks.iter().map(|(_, d)| d.len()).sum();
    let _ = writeln!(s, "{} bytes in {} block{}:", total, a.chunks.len(), if a.chunks.len() == 1 { "" } else { "s" });
    for (addr, data) in a.chunks.iter().take(20) {
        let end = *addr as usize + data.len().max(1) - 1;
        let _ = writeln!(s, "  {addr:04X}-{end:04X}  {} bytes", data.len());
    }
    s
}

fn symbols_text(symbols: &[(String, u16)], filter: Option<&str>) -> String {
    let mut by_addr: Vec<&(String, u16)> = symbols.iter().collect();
    by_addr.sort_by_key(|(n, v)| (*v, n.clone()));
    let (list, note): (Vec<&(String, u16)>, String) = match filter {
        Some("*") => (by_addr.clone(), String::new()),
        Some(f) => {
            let f = f.to_ascii_lowercase();
            (by_addr.iter().copied().filter(|(n, _)| n.to_ascii_lowercase().contains(&f)).collect(), String::new())
        }
        None => {
            let globals: Vec<&(String, u16)> = by_addr.iter().copied().filter(|(n, _)| !n.contains('.')).collect();
            let n = globals.len();
            let list: Vec<&(String, u16)> = globals.into_iter().take(40).collect();
            let note = if n > 40 { format!(" (first 40 of {n} global labels; pass symbols=\"*\" or a filter)") } else { String::new() };
            (list, note)
        }
    };
    let mut s = format!("symbols{note}:\n");
    let items: Vec<String> = list.iter().take(400).map(|(n, v)| format!("{v:04X} {n}")).collect();
    for row in items.chunks(4) {
        let _ = writeln!(s, "  {}", row.join("   "));
    }
    s
}

fn assemble(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let path = match a.str("path") {
        Some(p) => p.to_string(),
        None => read_manifest(ws)?.source,
    };
    let (asm, ex) = match assemble_file(ws, &path) {
        Ok(r) => r,
        Err(e) => return Ok(ToolOutput::error(e)),
    };
    ws.build.symbols = asm.symbols.clone();
    ws.build.debug = None;
    ws.build.entry = asm.entry.or(asm.chunks.first().map(|c| c.0));
    let mut s = format!(
        "assembled {path}{}: {}",
        if ex.files.len() > 1 { format!(" (+{} included files)", ex.files.len() - 1) } else { String::new() },
        chunks_text(&asm)
    );
    if let Some(e) = ws.build.entry {
        let _ = writeln!(s, "entry {e:04X}{}", ws.label_at(e).map(|l| format!(" ({l})")).unwrap_or_default());
    }
    s.push_str(&symbols_text(&asm.symbols, a.str("symbols")));
    if let Some(l) = a.value("listing").and_then(|v| v.as_object()) {
        let l = Args(l);
        let file = l.str("file").map(str::to_string).unwrap_or_else(|| ex.files[0].clone());
        let from = l.u64_or("from_line", 1) as usize;
        let to = l.u64_or("to_line", from as u64 + 60) as usize;
        let _ = writeln!(s, "listing {file}:{from}-{to}:");
        let mut shown = 0;
        for ll in &asm.listing {
            let (f, line) = ex.origin(ll.line);
            if f == file && line >= from && line <= to {
                let bytes: Vec<String> = ll.bytes.iter().take(6).map(|b| format!("{b:02X}")).collect();
                let more = if ll.bytes.len() > 6 { "+" } else { " " };
                let _ = writeln!(s, "{:04X} {:<17}{more}{line:5}| {}", ll.address, bytes.join(" "), ll.source.trim_end());
                shown += 1;
                if shown >= 400 {
                    s.push_str("[listing cut at 400 lines]\n");
                    break;
                }
            }
        }
    }
    let run = a.bool_or("run", false);
    if a.bool_or("load", false) || run {
        if run {
            while ws.machine.frame_count() < 160 {
                ws.machine.run_frame();
            }
        }
        let mut rom = false;
        for (addr, data) in &asm.chunks {
            for (i, b) in data.iter().enumerate() {
                let at = addr.wrapping_add(i as u16);
                rom |= at < 0x4000;
                ws.machine.poke(at, *b);
            }
        }
        let _ = writeln!(s, "loaded into memory{}", if rom { " (bytes below 4000 hit the ROM and were ignored)" } else { "" });
        if run && let Some(e) = ws.build.entry {
            let cpu = ws.machine.cpu_mut();
            cpu.pc = e;
            cpu.halted = false;
            let _ = writeln!(s, "PC set to {e:04X}; use run_frames to run it");
        }
    }
    Ok(ToolOutput::text(s))
}

/// Lines of generated code `compile` shows.
const LISTING_LINES: usize = 400;

fn compile(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let (p, _) = build_project_for_calls(ws)?;
    let mut s = String::new();
    // BASIC built by zxbc (features zxc does not compile yet).
    if !p.gaps.is_empty() {
        let _ = writeln!(
            s,
            "{} BASIC feature{} zxc does not compile yet: the program was built by zxbc (the fallback; \
             build/compat-gaps.log lists them; [basic] fallback = \"none\" makes them errors):",
            p.gaps.len(),
            if p.gaps.len() == 1 { "" } else { "s" }
        );
        for g in p.gaps.iter().take(20) {
            let _ = writeln!(s, "  {g}");
        }
    }
    if !p.compiled() {
        if !p.gaps.is_empty() {
            return Ok(ToolOutput::text(s));
        }
        return Err("no C or BASIC in this project (compile is for C and BASIC sources; assemble lists asm)".into());
    }
    let b = &p.build;
    if b.warnings.is_empty() {
        s.push_str("compiled: no warnings\n");
    } else {
        let _ = writeln!(s, "compiled with {} warning{}:", b.warnings.len(), if b.warnings.len() == 1 { "" } else { "s" });
        for w in b.warnings.iter().take(20) {
            let _ = writeln!(s, "  {w}");
        }
    }
    let functions: Vec<&zxc_debug::Function> = b
        .debug
        .functions
        .iter()
        .filter(|f| f.lang == zxc_debug::Lang::C || f.lang == zxc_debug::Lang::Basic && !f.name.starts_with("__"))
        .collect();
    let size = |f: &zxc_debug::Function| f.ranges.iter().map(|r| r.1 as usize).sum::<usize>();
    let code: usize = functions.iter().map(|f| size(f)).sum();
    let _ = writeln!(s, "code: {code} bytes in {} functions; zero-initialised data: {} bytes", functions.len(), b.bss.1.saturating_sub(b.bss.0));
    let what = match (a.str("function"), a.str("file")) {
        // BASIC names in any case (`Fact` is `fact`).
        (Some(f), _) => Some(zxc::ListingOf::Function(
            zx_unit::function::find(b, f.trim()).map_or_else(|| f.trim().to_string(), |x| x.name.clone()),
        )),
        (None, Some(file)) => {
            let from = a.int("from_line").ok_or("file needs from_line (and to_line)")?.max(1) as u32;
            let to = a.int("to_line").map_or(from, |t| t.max(from as i64) as u32);
            Some(zxc::ListingOf::Lines { file: split_relative(file)?.join("/"), from, to })
        }
        (None, None) => None,
    };
    match what {
        None => {
            s.push_str("functions (file:line, bytes):\n");
            for f in functions.iter().take(80) {
                let file = b.debug.files.get(f.file as usize).map_or("?", |x| x.path.as_str());
                let _ = writeln!(s, "  {} {file}:{} {} bytes", f.name, f.line, size(f));
            }
            s.push_str("function=NAME shows one function's code.");
        }
        Some(w) => {
            let l = b.listing(w.clone()).ok_or_else(|| match &w {
                zxc::ListingOf::Function(n) => {
                    let names: Vec<&str> = functions.iter().map(|f| f.name.as_str()).take(20).collect();
                    format!("no compiled function {n} (functions: {})", names.join(", "))
                }
                zxc::ListingOf::Lines { file, from, to } => format!("no code from {file}:{from}-{to}"),
            })?;
            if let zxc::ListingOf::Function(n) = &w
                && let Ok(c) = zx_unit::function::contract(b, n)
            {
                let _ = writeln!(s, "contract: {}", c.to_line());
            }
            let text = l.to_string();
            let lines: Vec<&str> = text.lines().collect();
            if lines.len() > LISTING_LINES + 1 {
                for x in &lines[..LISTING_LINES] {
                    let _ = writeln!(s, "{x}");
                }
                let _ = writeln!(s, "[... {} more lines]\n{}", lines.len() - LISTING_LINES - 1, lines[lines.len() - 1]);
            } else {
                s.push_str(&text);
            }
            s.push_str("\n(T-states: taken/not taken for conditional instructions; uncontended)");
        }
    }
    Ok(ToolOutput::text(s))
}

/// Build and write the tapes; returns the report text.
fn build_and_write(ws: &mut Workspace) -> Result<(String, Manifest), String> {
    let (b, manifest) = build_project(ws)?;
    let out = &b.output;
    let mut written = Vec::new();
    for f in &out.files {
        let path = format!("{BUILD_DIR}/{}", f.name);
        ws.write(&path, &f.data)?;
        written.push(format!("{path} ({} bytes)", f.data.len()));
    }
    // Generated bindings (build/include/kit.h, ...) for reading.
    for (path, text) in &b.generated {
        ws.write(path, text.as_bytes())?;
        written.push(path.clone());
    }
    ws.build = BuildInfo {
        symbols: out.symbols.clone(),
        entry: out.entry,
        outputs: out.files.iter().map(|f| format!("{BUILD_DIR}/{}", f.name)).collect(),
        model: Some(match manifest.model {
            Target::Spectrum128k => "128k".into(),
            _ => "48k".into(),
        }),
        debug: Some(std::sync::Arc::new(b.build.debug.clone())),
    };
    let report = format!("{}\nwrote {}", out.report, written.join(", "));
    Ok((report, manifest))
}

fn build(ws: &mut Workspace, _a: &Args) -> Result<ToolOutput, String> {
    match build_and_write(ws) {
        Ok((report, _)) => Ok(ToolOutput::text(report)),
        Err(e) => Ok(ToolOutput::error(e)),
    }
}

fn run_build(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let (report, manifest) = match build_and_write(ws) {
        Ok(r) => r,
        Err(e) => return Ok(ToolOutput::error(e)),
    };
    let want = a.str("format");
    let tape = ws
        .build
        .outputs
        .iter()
        .find(|p| match want {
            Some(f) => p.ends_with(&format!(".{f}")),
            None => p.ends_with(".tap"),
        })
        .or_else(|| ws.build.outputs.first())
        .cloned()
        .ok_or("the build wrote no tape")?;
    let data = ws.read(&tape)?;
    let model = model_for(&manifest);
    if ws.machine.model() != model {
        ws.machine.set_model(model);
    } else {
        ws.machine.reset(true);
    }
    ws.machine.set_cpu_speed(1);
    ws.machine.release_all_keys();
    ws.machine.set_watchpoints(&[]);
    let info = ws.machine.load_file(tape.rsplit('/').next().unwrap_or(&tape), &data)?;
    let entry = ws.build.entry;
    let mut s = String::new();
    let first_line = report.lines().next().unwrap_or("");
    let _ = writeln!(s, "built ({}); loading {tape} on the {}: {}", first_line.trim(), model.name(), info.message.unwrap_or_default());
    let max_load = a.u64_or("max_load_frames", 3000);
    let mut reached = false;
    if let Some(e) = entry {
        ws.machine.set_breakpoints(&[e]);
        let o = machine::run(ws, max_load, &mut InputScript::new(Vec::new(), zx::JoystickKind::Kempston), None, |_| true);
        reached = o.breakpoint && ws.machine.cpu().pc == e;
        ws.machine.set_breakpoints(&ws.breakpoints.clone());
        if reached {
            let _ = writeln!(s, "entry {e:04X} reached after {} frames ({:.1} s emulated)", o.frames, o.frames as f64 / 50.0);
        } else {
            let _ = writeln!(
                s,
                "entry {e:04X} NOT reached within {} frames{}: the loader or the program is stuck (check the screen)",
                o.frames,
                o.stop.map(|x| format!(" ({x})")).unwrap_or_default()
            );
        }
    }
    let after = a.u64_or("frames_after", 100);
    if reached || entry.is_none() {
        let mut script = machine::parse_script(a)?;
        let o = machine::run(ws, after, &mut script, None, |_| true);
        let _ = writeln!(s, "ran {} frames after the entry point{}", o.frames, o.stop.map(|x| format!(", stopped: {x}")).unwrap_or_default());
    }
    let _ = writeln!(s, "{}", machine::registers_text(ws).lines().next().unwrap_or(""));
    let lines = ocr::screen_text(&ws.machine);
    let _ = write!(s, "screen text:\n{}", ocr::format_lines(&lines));
    let mut out = if reached || entry.is_none() { ToolOutput::text(s) } else { ToolOutput::error(s) };
    if a.bool_or("screenshot", false) {
        let (png, w, h) = screenshot_png(&ws.machine, machine::scale(a), false);
        out = out.with_image(png, w, h);
    }
    Ok(out)
}

fn project_info(ws: &mut Workspace, _a: &Args) -> Result<ToolOutput, String> {
    let mut s = format!("project directory: {}\n", ws.root().display());
    match ws.read_text(MANIFEST) {
        Ok(t) => match Manifest::parse(&t) {
            Ok(m) => {
                let _ = writeln!(
                    s,
                    "manifest: name {:?}, title {:?}, model {}, source {}, outputs {}",
                    m.name,
                    m.title.clone().unwrap_or_default(),
                    if m.model == Target::Spectrum128k { "128k" } else { "48k" },
                    m.source,
                    output_paths(&m).join(", ")
                );
                let _ = writeln!(s, "source languages: {}", m.source_languages().join(", "));
                match &m.kit {
                    Some(k) => { let _ = writeln!(s, "manifest Kit: {} (modules: {})", k.path,
                        k.modules.as_ref().map_or_else(|| "all".to_owned(), |v| v.join(", "))); }
                    None => s.push_str("no [kit] section (assembly can include Kit modules directly)\n"),
                }
                // The main source, `sources`, and the files they include.
                let (mut files, mut lines) = (Vec::<String>::new(), 0);
                for src in std::iter::once(&m.source).chain(&m.sources) {
                    match expand_includes(ws, src) {
                        Ok(ex) => {
                            lines += ex.origins.len();
                            for f in ex.files {
                                if !files.contains(&f) {
                                    files.push(f);
                                }
                            }
                        }
                        Err(e) => {
                            let _ = writeln!(s, "sources: {e}");
                        }
                    }
                }
                if !files.is_empty() {
                    let _ = writeln!(s, "sources: {} ({lines} lines)", files.join(", "));
                }
            }
            Err(e) => {
                let _ = writeln!(s, "manifest error: {e}");
            }
        },
        Err(_) => s.push_str("no ferrite-game.toml: use new_project to start a game\n"),
    }
    if ws.exists("DESIGN.md") {
        s.push_str("design document: DESIGN.md\n");
    }
    if !ws.build.outputs.is_empty() {
        let _ = writeln!(s, "last build: {} (entry {:04X?})", ws.build.outputs.join(", "), ws.build.entry);
    }
    let _ = writeln!(
        s,
        "machine: {} at frame {}, speed x{}; saved states: {}",
        ws.machine.model().name(),
        ws.machine.frame_count(),
        ws.machine.cpu_speed(),
        if ws.states.is_empty() { "none".to_string() } else { ws.states.keys().cloned().collect::<Vec<_>>().join(", ") }
    );
    let _ = writeln!(
        s,
        "game kit: {}",
        match &ws.kit_dir {
            Some(d) => format!("available ({})", d.display()),
            None => "not found (new_project uses the minimal template)".into(),
        }
    );
    let _ = writeln!(s, "music: {}", super::music::status());
    let _ = writeln!(s, "sound effects: beeper effects for every model via sound_effect (file {})", super::sfx::DEFAULT_FILE);
    Ok(ToolOutput::text(s))
}

fn sanitize_name(name: &str) -> Result<String, String> {
    let n: String = name.trim().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(10).collect();
    if n.is_empty() {
        return Err("name needs at least one letter or digit".into());
    }
    Ok(n)
}

fn prepare_template(ws: &Workspace, a: &Args) -> Result<(NewProject, project::Template, String), String> {
    let name = sanitize_name(a.req_str("name")?)?;
    let p = NewProject {
        title: a.str("title").map(str::to_string).unwrap_or_else(|| name.clone()),
        author: a.str("author").unwrap_or("Ferrite AI designer").to_string(),
        model: a.str("model").unwrap_or("48k").to_string(),
        year: 2026,
        name,
    };
    let language = a.str("language").unwrap_or("asm");
    let wanted = a.str("template");
    let kit = ws.kit_dir.as_deref().filter(|_| wanted != Some("minimal"));
    let mut note = String::new();
    let template = if language == "asm" {
        kit.and_then(|dir| project::kit(&p, dir)).unwrap_or_else(|| project::minimal(&p))
    } else {
        if wanted == Some("kit") && kit.is_none() {
            return Err("Install the Game Kit or choose template=minimal.".into());
        }
        project::compiled(&p, language == "basic", kit)?
    };
    if wanted == Some("kit") && template.kind == "minimal" {
        note.push_str("the Game Kit was not found; the minimal template was used; ");
    }
    Ok((p, template, note))
}

/// Build only from the proposed files. A broken template must be detected
/// before it can overwrite an existing project.
fn check_template(t: &project::Template) -> Result<(String, usize), String> {
    let read = |p: &str| {
        let path = normalise(p);
        t.files
            .iter()
            .find(|(name, _)| name == &path)
            .map(|(_, d)| d.clone())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path))
    };
    let list = |d: &str| {
        let dir = normalise(d);
        let mut names: Vec<_> = t
            .files
            .iter()
            .filter_map(|(path, _)| {
                let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
                (dir == parent).then(|| name.to_owned())
            })
            .collect();
        names.sort();
        Ok(names)
    };
    let text = read(MANIFEST).map_err(|e| e.to_string())?;
    let m = Manifest::parse(std::str::from_utf8(&text).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let b = zxc::project::build_project_with(&m, &read, &list).map_err(|e| format!("{} {:?}", e.message, e.errors))?;
    Ok((m.source, b.output.report.blocks.iter().map(|b| b.len).sum()))
}

fn new_project(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let (p, mut template, mut note) = prepare_template(ws, a)?;
    let (source, total) = match check_template(&template) {
        Err(e) if template.kind == "kit" && a.str("language").unwrap_or("asm") == "asm" => {
            let _ = write!(note, "the kit template did not build ({e}), so the minimal template was used; ");
            template = project::minimal(&p);
            check_template(&template)?
        }
        other => other?,
    };
    let mut previous = Vec::new();
    for (path, _) in &template.files {
        let dest = ws.resolve(path)?;
        if dest.exists() && !a.bool_or("overwrite", false) {
            return Err(format!("{path} already exists (pass overwrite=true to replace it)"));
        }
        previous.push(if dest.exists() { Some(ws.read(path)?) } else { None });
    }
    for (i, (path, data)) in template.files.iter().enumerate() {
        if let Err(mut err) = ws.write(path, data) {
            for ((path, _), before) in template.files[..i].iter().zip(&previous).rev() {
                let restored = match before {
                    Some(bytes) => ws.write(path, bytes).map(|_| ()),
                    None => ws.resolve(path).and_then(|p| std::fs::remove_file(p).map_err(|e| e.to_string())),
                };
                if let Err(e) = restored {
                    let _ = write!(err, "; could not restore {path}: {e}");
                }
            }
            return Err(err);
        }
    }
    Ok(ToolOutput::text(format!(
        "{note}created a {} project '{}' for the {}. The source is {source}; the template builds ({total} bytes of code and data). Edit {source} and use run_build.",
        template.kind, p.title, p.model
    )))
}
