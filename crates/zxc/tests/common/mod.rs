//! Shared helpers for the end-to-end tests.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use zxc::{Build, Options, Profile, SourceFile};

pub fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus")
}

pub struct Case {
    pub name: String,
    pub text: String,
    pub expect: Option<u16>,
    pub host: bool,
}

pub fn corpus() -> Vec<Case> {
    let mut v: Vec<Case> = std::fs::read_dir(corpus_dir())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "c"))
        .map(|e| {
            let text = std::fs::read_to_string(e.path()).unwrap();
            let mut expect = None;
            let mut host = false;
            for l in text.lines().take(10) {
                if let Some(x) = l.trim().strip_prefix("// expect:") {
                    let x = x.trim();
                    expect = if let Some(h) = x.strip_prefix("0x") { u16::from_str_radix(h, 16).ok() } else { x.parse::<i64>().ok().map(|n| n as u16) };
                }
                if l.trim().starts_with("// host:") && l.contains("yes") {
                    host = true;
                }
            }
            Case { name: e.file_name().to_string_lossy().into_owned(), text, expect, host }
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

pub fn opts(p: Profile) -> Options {
    Options { profile: p, ..Default::default() }
}

pub fn build(name: &str, text: &str, p: Profile) -> Result<Build, Vec<String>> {
    zxc::build_c(&[SourceFile::new(name, text)], &[], &|_, _| None, &opts(p))
}

/// Run main on the emulated Spectrum: Ok(result) or Err(why).
pub fn run_machine(b: &Build, max_t: u64) -> Result<u16, String> {
    let r = zxc::run::run(b, max_t);
    if !r.returned {
        return Err(format!("did not return (PC {:04X} after {} T)", r.machine.cpu().pc, r.tstates));
    }
    Ok(r.bc)
}

/// Run main in the IR interpreter.
pub fn run_interp(b: &Build) -> Result<u16, String> {
    let (r, _) = zxc_ir::interp::run(&b.module, "main", &[])?;
    Ok(r.unwrap_or(0) as u16)
}

/// A host C compiler (gcc or cc), if installed.
pub fn host_cc() -> Option<String> {
    for cc in ["gcc", "cc", "clang"] {
        if Command::new(cc).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return Some(cc.to_string());
        }
    }
    None
}

/// Compile and run a program on the host (int is 32-bit there: only
/// programs written to be portable agree). `main`'s value & 0xFFFF.
pub fn run_host(cc: &str, dir: &Path, name: &str, text: &str) -> Result<u16, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let src = dir.join(format!("{name}.c"));
    let wrap = dir.join(format!("{name}_main.c"));
    let exe = dir.join(name);
    std::fs::write(&src, text).map_err(|e| e.to_string())?;
    std::fs::write(&wrap, "#undef main\n#include <stdio.h>\nint zxc_main(void);\nint main(void){printf(\"%u\\n\",(unsigned)(zxc_main()&0xFFFF));return 0;}\n")
        .map_err(|e| e.to_string())?;
    let o = Command::new(cc)
        .args(["-std=gnu99", "-w", "-O1", "-fwrapv", "-funsigned-char", "-Dmain=zxc_main", "-o"])
        .arg(&exe)
        .arg(&src)
        .arg(&wrap)
        .output()
        .map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(format!("host compile: {}", String::from_utf8_lossy(&o.stderr)));
    }
    let r = Command::new(&exe).output().map_err(|e| e.to_string())?;
    let s = String::from_utf8_lossy(&r.stdout);
    s.trim().parse::<u16>().map_err(|_| format!("host output {s:?}"))
}

pub fn scratch(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::create_dir_all(&d);
    d
}

/// ROM BASIC helpers (M6 graphics tests).
pub mod rom;
