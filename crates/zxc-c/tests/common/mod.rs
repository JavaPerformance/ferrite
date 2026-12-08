//! Shared helpers: compile C, run main in the interpreter before and after
//! the IR passes.
#![allow(dead_code)]

use zxc_c::{Options, Source, compile};
use zxc_ir::{interp, passes, print, verify};

pub fn module(src: &str) -> zxc_ir::Module {
    match compile(&[Source { path: "t.c", text: src }], &|_, _| None, &Options::default()) {
        Ok(o) => o.module,
        Err(e) => panic!("compile errors:\n{}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n")),
    }
}

/// main's result (as u16) before and after the passes; they must agree.
pub fn run_module(m: &zxc_ir::Module) -> Result<u16, String> {
    let before = interp::run(m, "main", &[]).map(|r| r.0.unwrap_or(0) as u16).map_err(|e| format!("before passes: {e}"))?;
    let mut m2 = m.clone();
    passes::run(&mut m2, &passes::Options::default());
    verify::module(&m2).map_err(|e| format!("after passes: {e:?}\n{}", print::module(&m2)))?;
    let after = interp::run(&m2, "main", &[]).map(|r| r.0.unwrap_or(0) as u16).map_err(|e| format!("after passes: {e}"))?;
    if before != after {
        return Err(format!("passes changed the result: {before} -> {after}\n{}", print::module(m)));
    }
    Ok(before)
}

pub fn run(src: &str) -> u16 {
    let m = module(src);
    run_module(&m).unwrap_or_else(|e| panic!("{e}\n{}", print::module(&m)))
}

pub fn errors(src: &str) -> Vec<String> {
    match compile(&[Source { path: "t.c", text: src }], &|_, _| None, &Options::default()) {
        Ok(_) => Vec::new(),
        Err(e) => e.iter().map(|d| d.to_string()).collect(),
    }
}
pub mod host;
