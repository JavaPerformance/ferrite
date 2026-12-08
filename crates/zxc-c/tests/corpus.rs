//! The C corpus in crates/zxc/tests/corpus: every program's `// expect:`
//! value through the interpreter before and after the IR passes, and for
//! `// host: yes` programs also with gcc (int = 32 bits there), when gcc
//! is installed.
mod common;


use std::path::PathBuf;

fn corpus() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../zxc/tests/corpus");
    let mut v: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "c"))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap()))
        .collect();
    v.sort();
    v
}

fn header(src: &str) -> (u16, bool) {
    let mut lines = src.lines();
    let expect = lines.next().and_then(|l| l.strip_prefix("// expect: ")).and_then(|v| v.trim().parse().ok()).expect("first line: // expect: N");
    let host = lines.next().and_then(|l| l.strip_prefix("// host: ")).map(|v| v.trim() == "yes").expect("second line: // host: yes|no");
    (expect, host)
}

#[test]
fn corpus_expectations() {
    let progs = corpus();
    assert!(progs.len() >= 60, "only {} corpus programs", progs.len());
    let mut fails = Vec::new();
    for (name, src) in &progs {
        let (want, _) = header(src);
        let m = match zxc_c::compile_one(name, src) {
            Ok(o) => o.module,
            Err(e) => {
                fails.push(format!("{name}: {}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n")));
                continue;
            }
        };
        // Locations: only constants may lack a line; every function has
        // statement markers.
        for f in &m.functions {
            let insts = f.blocks.iter().flat_map(|b| &b.insts);
            if let Some(i) = insts.clone().find(|i| i.loc.line == 0 && !matches!(i.op, zxc_ir::Op::Const(_))) {
                fails.push(format!("{name}: @{}: {:?} has no location", f.name, i.op));
            }
            if !insts.clone().any(|i| matches!(i.op, zxc_ir::Op::Stmt)) && !f.name.starts_with("safe_") {
                fails.push(format!("{name}: @{} has no stmt markers", f.name));
            }
        }
        match common::run_module(&m) {
            Ok(got) if got == want => {}
            Ok(got) => fails.push(format!("{name}: got {got}, expected {want}")),
            Err(e) => fails.push(format!("{name}: {e}")),
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn corpus_matches_gcc() {
    if !common::host::gcc_available() {
        eprintln!("gcc not found: skipping the host comparison");
        return;
    }
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("zxc-c-corpus");
    let mut fails = Vec::new();
    let mut n = 0;
    for (name, src) in &corpus() {
        let (want, host_ok) = header(src);
        if !host_ok {
            continue;
        }
        n += 1;
        match common::host::host_result(src, &dir, name.trim_end_matches(".c")) {
            Ok(got) if got == want => {}
            Ok(got) => fails.push(format!("{name}: gcc gives {got}, expected {want}")),
            Err(e) => fails.push(format!("{name}: {e}")),
        }
    }
    assert!(n >= 50, "only {n} host programs");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
