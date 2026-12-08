//! The stepping test (zxc's tests/stepping.rs) through the engine, as the
//! Source panel and the AI tools use it: every C and BASIC corpus program
//! runs as a debug and a release build, stepping into by line from its
//! start to its return; at each stop the locals the release build shows
//! must have the values the debug build shows at the same hit of the same
//! line (lines reached a different number of times are not compared), and
//! a value the release build did not keep must say "optimised out".

use std::collections::HashMap;
use std::sync::Arc;

use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};
use zxc_debug::{Addr, DebugInfo, Lang, Type};
use zxdb::{Engine, StepKind, StopKind, regs};

const MAX_STOPS: u32 = 4000;
const HITS: u32 = 16;

type Row = Vec<(String, Result<String, String>)>;

#[derive(Default)]
struct Trace {
    vals: HashMap<((u32, u32), u32), Row>,
    hits: HashMap<(u32, u32), u32>,
    stops: u32,
    returned: bool,
}

/// Compared, as in zxc's test: integers and enums (pointers differ
/// between builds, records and arrays hold uninitialised bytes).
fn scalar(d: &DebugInfo, t: zxc_debug::TypeId) -> bool {
    match &d.types[t as usize] {
        Type::Int { .. } | Type::Enum { .. } => true,
        Type::Typedef { ty, .. } => scalar(d, *ty),
        _ => false,
    }
}

fn trace(b: &Build, file: &str, basic: bool) -> Trace {
    let mut e = Engine::new();
    e.set_debug_info(Some(Arc::new(b.debug.clone())));
    let mut s = Session::new(b, None, basic);
    // The program's return: a breakpoint of the host's.
    let slot = s.machine.cpu().sp;
    let ret = s.machine.peek(slot) as u16 | (s.machine.peek(slot + 1) as u16) << 8;
    s.machine.set_breakpoints(&[ret]);
    s.machine.set_breakpoint_condition(ret, Some(&format!("SP >= {}", slot + 2))).unwrap();
    let mut t = Trace::default();
    while t.stops < MAX_STOPS {
        if e.begin_step(&mut s.machine, StepKind::Into).is_err() {
            break;
        }
        let Some(st) = e.run(&mut s.machine, 500) else { break };
        if matches!(st.kind, StopKind::Other(_)) {
            t.returned = true;
            break;
        }
        t.stops += 1;
        let Some(at) = st.at.filter(|a| a.file == file) else { continue };
        // A statement: stepping by line enters a line at different
        // statements in the two builds (a loop's increment or its test).
        let key = (at.line, at.col);
        let k = t.hits.entry(key).or_insert(0);
        let hit = *k;
        *k += 1;
        if hit >= HITS {
            continue;
        }
        let r = regs(&s.machine);
        let mem = |a: u16| s.machine.peek(a);
        let d = &b.debug;
        let ok = |n: &str| d.variable_at(n, Addr::flat(r.pc)).is_some_and(|v| scalar(d, d.variables[v as usize].ty));
        let row: Row = e.locals(&r, &mem, 0).into_iter().filter(|l| ok(&l.name)).map(|l| (l.name, l.value)).collect();
        t.vals.insert((key, hit), row);
    }
    t
}

#[derive(Default)]
struct Tally {
    programs: u32,
    finished: u32,
    stops: u64,
    compared: u64,
    out: u64,
    wrong: Vec<String>,
}

fn compare(name: &str, dbg: &Build, rel: &Build, basic: bool, tally: &mut Tally) {
    let a = trace(dbg, name, basic);
    let b = trace(rel, name, basic);
    tally.programs += 1;
    tally.stops += (a.stops + b.stops) as u64;
    if a.returned && b.returned {
        tally.finished += 1;
    }
    for ((line, hit), row) in &b.vals {
        if a.hits.get(line) != b.hits.get(line) {
            continue;
        }
        let Some(want) = a.vals.get(&(*line, *hit)) else { continue };
        for (var, got) in row {
            let Some((_, Ok(w))) = want.iter().find(|(n, _)| n == var) else { continue };
            match got {
                Err(why) => {
                    tally.out += 1;
                    if !why.contains("optimised out") && tally.wrong.len() < 20 {
                        tally.wrong.push(format!("{name}: {}:{} hit {hit}: {var}: {why}", line.0, line.1));
                    }
                }
                Ok(g) => {
                    tally.compared += 1;
                    if g != w && tally.wrong.len() < 20 {
                        tally.wrong.push(format!("{name}: {}:{} hit {hit}: {var} = {g} in release, {w} in debug", line.0, line.1));
                    }
                }
            }
        }
    }
}

fn corpus(dir: &str, ext: &str) -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../zxc/tests").join(dir);
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == ext)).collect();
    files.sort();
    files.iter().map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(p).unwrap())).collect()
}

#[test]
fn engine_steps_never_show_a_wrong_value() {
    let mut tally = Tally::default();
    for (name, text) in corpus("corpus", "c") {
        let b = |p| zxc::build_c(&[SourceFile::new(&name, &text)], &[], &|_, _| None, &Options { profile: p, ..Default::default() });
        let (Ok(dbg), Ok(rel)) = (b(Profile::Debug), b(Profile::Release)) else { continue };
        compare(&name, &dbg, &rel, false, &mut tally);
    }
    for (name, text) in corpus("basic", "bas") {
        let src = [SourceFile::new(&name, &text)];
        let b = |profile| zxc::build_basic(&src, &[], &|_, _| None, &Options { profile, ..Default::default() });
        let (Ok(dbg), Ok(rel)) = (b(Profile::Debug), b(Profile::Release)) else { continue };
        if !dbg.module.files.iter().any(|f| f.lang == Lang::Basic) {
            continue;
        }
        compare(&name, &dbg, &rel, true, &mut tally);
    }
    println!(
        "engine stepping: {} programs ({} ran to their return in both builds), {} stops, {} values compared, {} optimised out in release",
        tally.programs, tally.finished, tally.stops, tally.compared, tally.out
    );
    assert!(tally.programs > 80, "only {} programs", tally.programs);
    assert!(tally.compared > 1000, "only {} values compared", tally.compared);
    assert!(tally.wrong.is_empty(), "wrong values in release builds:\n{}", tally.wrong.join("\n"));
}
