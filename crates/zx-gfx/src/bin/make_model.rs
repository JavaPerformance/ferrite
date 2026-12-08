//! make_model: wireframe models (the text format, `.toml`, or Wavefront
//! `.obj`) to the Game Kit's object format (games/kit/wire.asm), as
//! assembler source and/or binary. See zx_gfx::model and the Kit
//! README's "Object format" section.
//!
//! ```text
//! make_model [--asm OUT.asm] [--bin DIR] [--fit N] [--shift N] [--hull] MODEL...
//! ```
//!
//! `--asm` writes every model as `m_<name>:` with its data (default: to
//! standard output); `--bin DIR` writes DIR/<name>.bin each. OBJ files
//! are fitted to +-N model units (`--fit`, default 100); `--shift` sets
//! the world scale (2^shift per unit) where the model does not; `--hull`
//! takes the vertices' convex hull for the faces. The report (limits,
//! convexity, a cost estimate) goes to standard error; an error in any
//! model fails the run.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use zx_gfx::model::{make_model, parse_model, parse_obj};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (mut asm, mut bin, mut fit, mut shift, mut hull, mut inputs) = (None::<PathBuf>, None::<PathBuf>, 100.0, None::<u8>, false, Vec::new());
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        let r: Result<(), String> = (|| {
            match a.as_str() {
                "--asm" => asm = Some(value("--asm")?.into()),
                "--bin" => bin = Some(value("--bin")?.into()),
                "--fit" => fit = value("--fit")?.parse().map_err(|_| "--fit: a number".to_string())?,
                "--shift" => shift = Some(value("--shift")?.parse().map_err(|_| "--shift: 0-7".to_string())?),
                "--hull" => hull = true,
                "-h" | "--help" => return Err("usage: make_model [--asm OUT.asm] [--bin DIR] [--fit N] [--shift N] [--hull] MODEL...".into()),
                _ => inputs.push(PathBuf::from(&a)),
            }
            Ok(())
        })();
        if let Err(e) = r {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }
    if inputs.is_empty() {
        eprintln!("make_model: no models (try --help)");
        return ExitCode::FAILURE;
    }
    let mut out = String::new();
    let mut failed = false;
    for path in &inputs {
        match build(path, fit, shift, hull) {
            Ok((name, obj, text)) => {
                out += &text;
                if let Some(dir) = &bin {
                    let f = dir.join(format!("{name}.bin"));
                    if let Err(e) = std::fs::write(&f, obj) {
                        eprintln!("{}: {e}", f.display());
                        failed = true;
                    }
                }
            }
            Err(e) => {
                eprintln!("{e}");
                failed = true;
            }
        }
    }
    if failed {
        return ExitCode::FAILURE;
    }
    match &asm {
        Some(f) => {
            if let Err(e) = std::fs::write(f, out) {
                eprintln!("{}: {e}", f.display());
                return ExitCode::FAILURE;
            }
        }
        None if bin.is_none() => print!("{out}"),
        None => {}
    }
    ExitCode::SUCCESS
}

/// One model: its name, the object's bytes and its assembler source.
fn build(path: &Path, fit: f64, shift: Option<u8>, hull: bool) -> Result<(String, Vec<u8>, String), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model").replace(|c: char| !c.is_ascii_alphanumeric(), "_");
    let is_obj = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("obj"));
    let mut src = if is_obj { parse_obj(&text, &stem, fit) } else { parse_model(&text) }.map_err(|e| format!("{}: {e}", path.display()))?;
    if src.name.is_empty() {
        src.name = stem.clone();
    }
    if src.shift.is_none() {
        src.shift = shift;
    }
    src.hull |= hull;
    let (obj, rep) = make_model(&src).map_err(|e| format!("{}: {e}", path.display()))?;
    eprintln!(
        "{}: {} vertices, {} faces, {} edges, radius {} x 2^{} = {} world units, {}; about {} T near (lines not counted)",
        src.name,
        obj.verts.len(),
        obj.faces.len(),
        obj.edges.len(),
        obj.radius,
        obj.shift,
        obj.world_radius(),
        if rep.convex { "convex" } else { "NOT convex: hidden lines are not exact" },
        rep.cost_estimate
    );
    for w in &rep.warnings {
        eprintln!("  warning: {w}");
    }
    let label = format!("m_{}", src.name.replace(|c: char| !c.is_ascii_alphanumeric(), "_"));
    Ok((src.name.clone(), obj.to_bytes(), obj.to_asm(&label, &format!("{} ({})", src.name, path.file_name().and_then(|f| f.to_str()).unwrap_or("")))))
}
