//! Stepping (milestone M3): an optimised build never shows a wrong
//! variable value. Every C corpus program and every BASIC corpus program
//! runs as a debug build and as a release build on the emulated Spectrum;
//! at each statement start (the first hits of every line) the variables
//! the release build can read must have the values the debug build shows
//! at the same hit of the same line. A line reached a different number of
//! times by the two builds is not compared (its code was merged or
//! duplicated). Prints how many values were compared and how many the
//! release build had optimised out.

mod common;

use std::collections::HashMap;

use common::*;
use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};
use zxc_debug::{Addr, Lang, Type};

const MAX_STEPS: u64 = 400_000;
const HITS: u32 = 24;

/// A variable's name and bytes (None when optimised out).
type Shown = (String, Option<Vec<u8>>);

#[derive(Default)]
struct Trace {
    /// (statement, hit) -> (variable name, bytes or None when optimised
    /// out); a statement is (line, column).
    vals: HashMap<((u32, u32), u32), Vec<Shown>>,
    hits: HashMap<(u32, u32), u32>,
}

fn trace(b: &Build, file: &str, basic: bool) -> Trace {
    let d = &b.debug;
    // Statements sharing an address (those before have no code): the
    // last one is where the program is.
    let mut stmts: HashMap<u16, (u32, u32)> = HashMap::new();
    for r in d.lines.iter().filter(|r| r.is_stmt() && d.files[r.file as usize].path == file) {
        stmts.insert(r.start.addr, (r.line, r.col));
    }
    let mut t = Trace::default();
    let mut s = Session::new(b, None, basic);
    let mut last = None;
    while !s.done() && s.steps < MAX_STEPS {
        s.step();
        let pc = s.pc();
        let Some(&line) = stmts.get(&pc) else {
            last = None;
            continue;
        };
        // A HALT or a jump to itself: one hit.
        if last == Some(pc) {
            continue;
        }
        last = Some(pc);
        let k = t.hits.entry(line).or_insert(0);
        let hit = *k;
        *k += 1;
        if hit >= HITS {
            continue;
        }
        let regs = s.regs();
        let mem = |a: u16| s.machine.peek(a);
        let mut seen: Vec<String> = Vec::new();
        let mut row = Vec::new();
        for (v, _) in d.visible_variables(Addr::flat(pc)) {
            let var = &d.variables[v as usize];
            // The innermost variable of each name (what the debugger
            // shows for the name).
            if seen.contains(&var.name) || !scalar(d, var.ty) {
                continue;
            }
            seen.push(var.name.clone());
            row.push((var.name.clone(), d.read_variable(v, &regs, &mem)));
        }
        t.vals.insert((line, hit), row);
    }
    t
}

/// Compared: integer and enum variables. Pointers differ between the
/// builds (frames and code move); arrays and structs live in memory and
/// their uninitialised bytes differ.
fn scalar(d: &zxc_debug::DebugInfo, t: zxc_debug::TypeId) -> bool {
    match &d.types[t as usize] {
        Type::Int { .. } | Type::Enum { .. } => true,
        Type::Typedef { ty, .. } => scalar(d, *ty),
        _ => false,
    }
}

#[derive(Default)]
struct Tally {
    compared: u64,
    out: u64,
    wrong: Vec<String>,
}

fn compare(name: &str, file: &str, dbg: &Build, rel: &Build, basic: bool, tally: &mut Tally) {
    let a = trace(dbg, file, basic);
    let b = trace(rel, file, basic);
    for ((line, hit), row) in &b.vals {
        if a.hits.get(line) != b.hits.get(line) {
            continue;
        }
        let Some(want) = a.vals.get(&(*line, *hit)) else { continue };
        for (var, got) in row {
            let Some((_, Some(w))) = want.iter().find(|(n, _)| n == var) else { continue };
            match got {
                None => tally.out += 1,
                Some(g) => {
                    tally.compared += 1;
                    if g != w && tally.wrong.len() < 20 {
                        tally.wrong.push(format!("{name}: line {}:{} hit {hit}: {var} = {g:?} in release, {w:?} in debug", line.0, line.1));
                    }
                }
            }
        }
    }
}

#[test]
fn optimised_builds_never_show_a_wrong_value() {
    let mut tally = Tally::default();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let mut programs = 0;
    for p in files.iter().filter(|p| p.extension().is_some_and(|e| e == "c")) {
        let text = std::fs::read_to_string(p).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let (Ok(dbg), Ok(rel)) = (build(&name, &text, Profile::Debug), build(&name, &text, Profile::Release)) else { continue };
        programs += 1;
        compare(&name, &name, &dbg, &rel, false, &mut tally);
    }
    let bdir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/basic");
    let mut bfiles: Vec<_> = std::fs::read_dir(&bdir).unwrap().map(|e| e.unwrap().path()).collect();
    bfiles.sort();
    for p in bfiles.iter().filter(|p| p.extension().is_some_and(|e| e == "bas")) {
        let text = std::fs::read_to_string(p).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let src = [SourceFile::new(&name, &text)];
        let b = |profile| zxc::build_basic(&src, &[], &|_, _| None, &Options { profile, ..Default::default() });
        let (Ok(dbg), Ok(rel)) = (b(Profile::Debug), b(Profile::Release)) else { continue };
        if !dbg.module.files.iter().any(|f| f.lang == Lang::Basic) {
            continue;
        }
        programs += 1;
        compare(&name, &name, &dbg, &rel, true, &mut tally);
    }
    println!(
        "stepping: {programs} programs, {} values compared, {} optimised out in release ({:.1}% known)",
        tally.compared,
        tally.out,
        tally.compared as f64 * 100.0 / (tally.compared + tally.out).max(1) as f64
    );
    assert!(programs > 80, "only {programs} programs built");
    assert!(tally.wrong.is_empty(), "wrong values in release builds:\n{}", tally.wrong.join("\n"));
}
