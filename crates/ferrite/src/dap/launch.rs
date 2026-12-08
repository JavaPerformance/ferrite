//! `launch`: a game project (built here, as the studio builds it: tapes and
//! `.fdbg` written to its `build/`), or a tape or snapshot with its
//! `.fdbg`, loaded into a headless machine and run to its start.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use zx::{Machine, Model};
use zxc_debug::{Addr, DebugInfo};

use super::util::parse_number;

/// The launch request's options (docs/studio/DAP.md).
#[derive(Clone, Debug, Default)]
pub struct LaunchArgs {
    /// A project folder (or its ferrite-game.toml), a .tap/.tzx, or a
    /// .z80/.sna/.szx snapshot.
    pub program: PathBuf,
    pub machine: Option<String>,
    pub stop_on_entry: bool,
    /// The debug info for a tape or snapshot (default: next to it, with
    /// the same name, or `<name>.fdbg` in the same folder).
    pub fdbg: Option<PathBuf>,
    /// Where the debug info's project-relative paths are (default: the
    /// project folder; for a `.fdbg` in a `build/` folder, its parent).
    pub source_root: Option<PathBuf>,
    /// For tapes: the address or symbol where the program starts.
    pub entry: Option<String>,
    /// `realtime` (50 frames a second, the default) or `fast`.
    pub fast: bool,
    /// Do not write the build's outputs into the project's `build/`.
    pub no_write: bool,
    /// A window was asked for (not available: reported).
    pub window: bool,
}

impl LaunchArgs {
    pub fn parse(a: &Value, cwd: Option<&Path>) -> Result<LaunchArgs, String> {
        let s = |k: &str| a.get(k).and_then(Value::as_str).map(str::to_string);
        let b = |k: &str| a.get(k).and_then(Value::as_bool).unwrap_or(false);
        let path = |p: String| {
            let p = PathBuf::from(p);
            match (p.is_relative(), cwd) {
                (true, Some(c)) => c.join(p),
                _ => p,
            }
        };
        let program =
            s("program").ok_or("launch: \"program\" is missing (a project folder, or a .tap, .tzx, .z80 or .sna)")?;
        let pacing = s("pacing").unwrap_or_else(|| "realtime".into());
        if !matches!(pacing.as_str(), "realtime" | "fast") {
            return Err(format!("launch: pacing is \"realtime\" or \"fast\", not \"{pacing}\""));
        }
        Ok(LaunchArgs {
            program: path(program),
            machine: s("machine"),
            stop_on_entry: b("stopOnEntry"),
            fdbg: s("fdbg").map(path),
            source_root: s("sourceRoot").map(path),
            entry: s("entry").or_else(|| a.get("entry").and_then(Value::as_u64).map(|n| n.to_string())),
            fast: pacing == "fast",
            no_write: b("noWrite"),
            window: b("window") || s("display").is_some_and(|d| d == "window"),
        })
    }
}

/// A machine name of the launch request.
pub fn model_of(name: &str) -> Result<Model, String> {
    let n = name.trim().to_ascii_lowercase().replace([' ', '_', '-'], "");
    Ok(match n.as_str() {
        "16k" | "16" => Model::Spectrum16k,
        "48k" | "48" | "spectrum48k" => Model::Spectrum48k,
        "128k" | "128" | "spectrum128k" => Model::Spectrum128k,
        "+2" | "plus2" | "2" => Model::SpectrumPlus2,
        "+2a" | "plus2a" | "2a" => Model::SpectrumPlus2A,
        "+3" | "plus3" | "3" => Model::SpectrumPlus3,
        "pentagon" | "pentagon128" => Model::Pentagon128,
        "tc2048" | "timex" => Model::TimexTc2048,
        _ => return Err(format!("machine \"{name}\": one of 48k, 128k, +2, +2A, +3, pentagon (or 16k, tc2048)")),
    })
}

/// A loaded program.
pub struct Program {
    pub machine: Box<Machine>,
    pub info: Option<Arc<DebugInfo>>,
    /// Where the debug info's paths are.
    pub root: PathBuf,
    pub symbols: Vec<(String, u16)>,
    /// Where it starts (a project's entry, `entry`, a snapshot's PC).
    pub entry: Option<u16>,
    pub name: String,
    /// Lines for the Debug Console (what was built and loaded).
    pub notes: Vec<String>,
}

/// Why a launch failed: the message, and build errors as
/// (file, line, column, message) for the Debug Console.
pub struct Failure {
    pub message: String,
    pub errors: Vec<(String, usize, usize, String)>,
}

impl From<String> for Failure {
    fn from(message: String) -> Failure {
        Failure { message, errors: Vec::new() }
    }
}

fn new_machine(model: Model) -> Box<Machine> {
    let mut m = Machine::new_boxed(model);
    m.set_options(zx::Options {
        tape_fast_load: true,
        tape_sound: false,
        tape_128_mode: zx::Tape128Mode::Auto,
        ..Default::default()
    });
    m
}

fn is_project(p: &Path) -> bool {
    (p.is_dir() && p.join(crate::project::MANIFEST).is_file())
        || p.file_name().is_some_and(|n| n == crate::project::MANIFEST)
}

/// Build or read the program and load it into a new machine (not run).
pub fn load(a: &LaunchArgs) -> Result<Program, Failure> {
    if is_project(&a.program) {
        load_project(a)
    } else if a.program.is_dir() {
        Err(format!(
            "{}: no {} here (a game project's folder), and not a file",
            a.program.display(),
            crate::project::MANIFEST
        )
        .into())
    } else {
        load_file(a)
    }
}

fn load_project(a: &LaunchArgs) -> Result<Program, Failure> {
    let p = crate::project::Project::open(&a.program)?;
    let b = p.build().map_err(|f| Failure {
        message: format!("the build failed: {}", f.message),
        errors: f.errors.iter().map(|e| (e.file.clone(), e.line, e.column, e.message.clone())).collect(),
    })?;
    let mut notes = vec![format!("built {} in {:.0} ms", p.dir.display(), b.millis)];
    for w in &b.project.build.warnings {
        notes.push(format!("warning: {w}"));
    }
    if !a.no_write {
        match p.write_outputs(&b.project) {
            Ok((dir, names)) => notes.push(format!("wrote {} into {}", names.join(", "), dir.display())),
            Err(e) => notes.push(format!("could not write the build: {e}")),
        }
    }
    let model = match &a.machine {
        Some(m) => model_of(m)?,
        None => match p.manifest.model {
            zx_pack::Target::Spectrum128k => Model::Spectrum128k,
            _ => Model::Spectrum48k,
        },
    };
    let out = &b.project.output;
    let tape = out
        .files
        .iter()
        .find(|f| f.name.ends_with(".tap"))
        .or_else(|| out.files.iter().find(|f| f.name.ends_with(".tzx")))
        .ok_or_else(|| "the project makes no .tap or .tzx (formats in ferrite-game.toml)".to_string())?;
    let mut m = new_machine(model);
    m.load_file(&tape.name, &tape.data).map_err(|e| format!("{}: {e}", tape.name))?;
    notes.push(format!("loaded {} on the {}", tape.name, model_name(m.model())));
    Ok(Program {
        machine: m,
        info: Some(Arc::new(b.project.build.debug.clone())),
        root: a.source_root.clone().unwrap_or_else(|| p.dir.clone()),
        symbols: b.image.symbols.clone(),
        entry: b.image.entry,
        name: p.manifest.output_name().to_string(),
        notes,
    })
}

fn load_file(a: &LaunchArgs) -> Result<Program, Failure> {
    let path = &a.program;
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // The debug info: given, or next to the file.
    let fdbg = a.fdbg.clone().or_else(|| {
        let p = path.with_extension("fdbg");
        p.is_file().then_some(p)
    });
    let mut notes = Vec::new();
    let info = match &fdbg {
        Some(f) => {
            let text = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
            let d = DebugInfo::from_json(&text).map_err(|e| format!("{}: {e}", f.display()))?;
            notes.push(format!("debug info from {}", f.display()));
            Some(Arc::new(d))
        }
        None => {
            notes.push(format!("no .fdbg next to {name}: debugging by address only (give \"fdbg\")"));
            None
        }
    };
    let model = match (&a.machine, &info) {
        (Some(m), _) => model_of(m)?,
        (None, Some(d)) => model_of(&d.model).unwrap_or(Model::Spectrum48k),
        (None, None) => Model::Spectrum48k,
    };
    let mut m = new_machine(model);
    let li = m.load_file(&name, &data).map_err(|e| format!("{name}: {e}"))?;
    notes.push(format!("loaded {name} on the {}", model_name(m.model())));
    let symbols: Vec<(String, u16)> = info
        .as_deref()
        .map(|d| d.symbols.iter().filter(|s| s.addr.page == 0).map(|s| (s.name.clone(), s.addr.addr)).collect())
        .unwrap_or_default();
    let snapshot = matches!(li.kind, zx::LoadKind::Snapshot);
    let entry = match &a.entry {
        Some(e) => Some(
            parse_number(e)
                .filter(|v| (0..=0xFFFF).contains(v))
                .map(|v| v as u16)
                .or_else(|| symbols.iter().find(|(n, _)| n == e).map(|(_, v)| *v))
                .ok_or_else(|| format!("entry \"{e}\": not an address or a symbol of the debug info"))?,
        ),
        None if snapshot => Some(m.cpu().pc),
        None => None,
    };
    let root = a.source_root.clone().unwrap_or_else(|| {
        let dir = fdbg.as_deref().unwrap_or(path).parent().map(Path::to_path_buf).unwrap_or_default();
        if dir.file_name().is_some_and(|n| n == "build") {
            dir.parent().map(Path::to_path_buf).unwrap_or(dir)
        } else {
            dir
        }
    });
    Ok(Program { machine: m, info, root, symbols, entry, name, notes })
}

pub fn model_name(m: Model) -> &'static str {
    match m {
        Model::Spectrum16k => "16K",
        Model::Spectrum48k => "48K",
        Model::Spectrum128k => "128K",
        Model::SpectrumPlus2 => "+2",
        Model::SpectrumPlus2A => "+2A",
        Model::SpectrumPlus3 => "+3",
        Model::Pentagon128 => "Pentagon 128",
        Model::TimexTc2048 => "TC2048",
    }
}

/// A user statement: where stepping into stops (a line's first
/// instruction, not the runtime's or the Kit's code).
pub fn is_user_statement(d: &DebugInfo, pc: u16) -> bool {
    d.line_at(Addr::flat(pc)).is_some_and(|r| r.is_stmt() && r.line != 0 && r.start.addr == pc)
        && !d.function_at(Addr::flat(pc)).is_some_and(|f| f.skip)
}
