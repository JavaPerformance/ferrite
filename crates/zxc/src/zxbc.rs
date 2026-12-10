//! The external Boriel compiler `zxbc`: the development oracle for the
//! BASIC differential tests and the temporary whole-program fallback
//! (DESIGN.md section 1, "The zxbc fallback", and decision 8).
//!
//! Upstream zxbc 1.19.0 is AGPL-3.0-or-later (see `licenses/boriel/README.md`).
//! Ferrite runs it as a separate program. It is
//! never bundled, linked or a runtime dependency of Ferrite, and nothing
//! here reads its sources. For development it is installed into
//! `target/zxbc-venv` by `tools/zxbc-oracle.sh`; a project that opts into
//! the fallback names its own installation (`[basic] zxbc = "..."`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

/// Options passed to zxbc (the ones that change a program's meaning).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZxbcOptions {
    /// `-S`: address of the code.
    pub org: u16,
    /// `-H`: heap bytes.
    pub heap: Option<u16>,
    pub array_base: u8,
    pub string_base: u8,
    pub ignore_case: bool,
    pub explicit: bool,
    pub strict: bool,
    /// `-O`: optimisation level (zxbc's default is 2).
    pub opt: Option<u8>,
    /// `-D NAME=VALUE`.
    pub defines: Vec<(String, String)>,
}

impl Default for ZxbcOptions {
    fn default() -> ZxbcOptions {
        ZxbcOptions {
            org: 0x8000,
            heap: None,
            array_base: 0,
            string_base: 0,
            ignore_case: false,
            explicit: false,
            strict: false,
            opt: None,
            defines: Vec::new(),
        }
    }
}

/// zxbc's output for a program.
#[derive(Clone, Debug)]
pub struct ZxbcOutput {
    /// The binary, loaded at `org`.
    pub bin: Vec<u8>,
    pub org: u16,
    /// Labels from the `-M` memory map: (name without namespace, address);
    /// BASIC globals are `_name`.
    pub map: Vec<(String, u16)>,
    /// Warnings and other messages zxbc printed.
    pub messages: Vec<String>,
    /// The version that built it.
    pub version: String,
}

impl ZxbcOutput {
    pub fn symbol(&self, name: &str) -> Option<u16> {
        self.map.iter().find(|(n, _)| n == name).map(|(_, a)| *a)
    }

    /// The memory image.
    pub fn image(&self) -> Vec<(u16, Vec<u8>)> {
        vec![(self.org, self.bin.clone())]
    }
}

/// The development oracle: `$ZXBC`, else `target/zxbc-venv/bin/zxbc` in
/// this workspace (`None` when neither exists: tests skip with a message).
pub fn find() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ZXBC")
        && !p.is_empty()
    {
        let p = PathBuf::from(p);
        return p.exists().then_some(p);
    }
    let ws = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/zxbc-venv/bin/zxbc");
    ws.exists().then_some(ws)
}

/// The zxbc of a project's fallback: `[basic] zxbc` if given, else
/// [`find`], else `zxbc` on the PATH.
pub fn find_for_project(path: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = path.filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        return p.exists().then_some(p);
    }
    find().or_else(|| {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path).map(|d| d.join("zxbc")).find(|p| p.is_file())
    })
}

/// `zxbc --version` (e.g. "1.19.0").
pub fn version(zxbc: &Path) -> Result<String, String> {
    let o = Command::new(zxbc).arg("--version").output().map_err(|e| format!("{}: {e}", zxbc.display()))?;
    let s = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
    Ok(s.trim().trim_start_matches("zxbc").trim().to_string())
}

static RUN: AtomicU32 = AtomicU32::new(0);

/// A scratch directory removed when dropped.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Parse a `-M` memory map: lines `ADDR: .namespace.label`.
pub fn parse_map(text: &str) -> Vec<(String, u16)> {
    let mut out = Vec::new();
    for l in text.lines() {
        let Some((a, n)) = l.split_once(':') else { continue };
        let Ok(a) = u16::from_str_radix(a.trim(), 16) else { continue };
        let n = n.trim();
        let name = n.rsplit_once('.').map_or(n, |(_, x)| x);
        if !name.is_empty() {
            out.push((name.to_string(), a));
        }
    }
    out
}

/// Compile a program with zxbc: `files` are (relative path, text), the
/// first is the main program; they are written to a scratch directory
/// with their paths so `#include` finds them.
pub fn compile(zxbc: &Path, files: &[(String, String)], o: &ZxbcOptions) -> Result<ZxbcOutput, String> {
    let main = files.first().ok_or("no source")?;
    let n = RUN.fetch_add(1, Ordering::Relaxed);
    let dir = TempDir(std::env::temp_dir().join(format!("zxc-zxbc-{}-{n}", std::process::id())));
    std::fs::create_dir_all(&dir.0).map_err(|e| e.to_string())?;
    for (p, t) in files {
        if p.contains("..") || p.starts_with('/') {
            return Err(format!("{p}: only paths inside the project"));
        }
        let path = dir.0.join(p);
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, t).map_err(|e| e.to_string())?;
    }
    let mut cmd = Command::new(zxbc);
    cmd.current_dir(&dir.0)
        .args(["-f", "bin", "-S", &o.org.to_string(), "-M", "out.map", "-o", "out.bin"])
        .args(["--array-base", &o.array_base.to_string(), "--string-base", &o.string_base.to_string()]);
    if let Some(h) = o.heap {
        cmd.args(["-H", &h.to_string()]);
    }
    if let Some(l) = o.opt {
        cmd.args(["-O", &l.to_string()]);
    }
    if o.ignore_case {
        cmd.arg("-i");
    }
    if o.explicit {
        cmd.arg("--explicit");
    }
    if o.strict {
        cmd.arg("--strict");
    }
    for (k, v) in &o.defines {
        cmd.args(["-D", &format!("{k}={v}")]);
    }
    cmd.arg(&main.0);
    let out = cmd.output().map_err(|e| format!("{}: {e}", zxbc.display()))?;
    let mut messages: Vec<String> = String::from_utf8_lossy(&out.stderr).lines().map(str::to_string).collect();
    messages.extend(String::from_utf8_lossy(&out.stdout).lines().map(str::to_string));
    messages.retain(|l| !l.trim().is_empty());
    if !out.status.success() {
        return Err(if messages.is_empty() { "zxbc failed".into() } else { messages.join("\n") });
    }
    let bin = std::fs::read(dir.0.join("out.bin")).map_err(|e| format!("zxbc wrote no binary: {e}"))?;
    let map = parse_map(&std::fs::read_to_string(dir.0.join("out.map")).unwrap_or_default());
    let version = version(zxbc).unwrap_or_default();
    Ok(ZxbcOutput { bin, org: o.org, map, messages, version })
}
