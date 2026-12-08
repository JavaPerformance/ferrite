//! The BASIC conformance corpus (DESIGN.md decision 8): our own programs,
//! written from the documentation, in `tests/basic` (B1: every feature of
//! M2) and `tests/basic/compat` (features of later milestones). Tracked
//! as "compiled by zxc / total" in `tests/basic/STATUS`; the target is
//! 100%.
//!
//! * Every program zxc compiles runs on a headless 48K (as from
//!   `RANDOMIZE USR`) and must show the screen in `tests/basic/expected`
//!   (taken from zxbc's run of the same program).
//! * Every program zxc does not compile fails with "unsupported" errors
//!   only (a feature code and milestone each: the zxbc fallback takes
//!   those), never with another error.
//! * With zxbc installed (`tools/zxbc-oracle.sh`), every compiled program
//!   matches zxbc's run (screen, attributes, border, variables) and a
//!   bounded set of generated programs does too.
//!
//! `ZXC_BLESS=1` rewrites STATUS and the expected screens (from zxbc).

use std::path::{Path, PathBuf};

use zxc::differ::{self, Verdict};
use zxc::{Options, SourceFile};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/basic")
}

/// (name relative to tests/basic, text), sorted.
fn programs() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for sub in ["", "compat"] {
        let d = dir().join(sub);
        let mut names: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".bas"))
            .collect();
        names.sort();
        for n in names {
            let text = std::fs::read_to_string(d.join(&n)).unwrap();
            out.push((if sub.is_empty() { n } else { format!("{sub}/{n}") }, text));
        }
    }
    out
}

fn bless() -> bool {
    std::env::var("ZXC_BLESS").is_ok_and(|v| v == "1")
}

/// What the expected file holds: the screen's text (trailing spaces
/// removed) and the border.
fn shown(text: &str, border: u8) -> String {
    let mut s: String = text.lines().map(|l| format!("{}\n", l.trim_end())).collect();
    s += &format!("border {border}\n");
    s
}

fn expected_path(name: &str) -> PathBuf {
    dir().join("expected").join(name.replace('/', "_").replace(".bas", ".txt"))
}

#[test]
fn corpus_status() {
    let all = programs();
    let mut compiled = 0;
    let mut gaps: Vec<(String, String)> = Vec::new(); // (code, program)
    let mut failures = Vec::new();
    for (name, text) in &all {
        match differ::ours(text, &Options::default()) {
            Ok((out, _)) => {
                compiled += 1;
                if !out.returned {
                    failures.push(format!("{name}: did not finish"));
                    continue;
                }
                let got = shown(&out.text, out.border);
                let path = expected_path(name);
                if bless() && let Some(Ok(t)) = differ::theirs(text, &[], &Default::default()) {
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(&path, shown(&t.text, t.border)).unwrap();
                }
                match std::fs::read_to_string(&path) {
                    Ok(want) if want == got => {}
                    Ok(want) => failures.push(format!("{name}: screen differs from {}:\n--- got\n{got}--- expected\n{want}", path.display())),
                    Err(_) => failures.push(format!("{name}: no expected screen {} (ZXC_BLESS=1 with zxbc writes it)", path.display())),
                }
            }
            Err(_) => {
                let src = [SourceFile::new("main.bas", text)];
                let ds = zxc::check_basic(&src, &|_, _| None, &Options::default());
                let errors: Vec<_> = ds.iter().filter(|d| d.is_error()).collect();
                if errors.is_empty() {
                    failures.push(format!("{name}: does not build, without a BASIC error"));
                }
                for d in &errors {
                    match d.code {
                        Some(c) => gaps.push((c.to_string(), name.clone())),
                        None => failures.push(format!("{name}: an error that is not an unsupported feature: {d}")),
                    }
                }
            }
        }
    }
    let total = all.len();
    gaps.sort();
    gaps.dedup();
    let mut by_code: Vec<(String, Vec<String>)> = Vec::new();
    for (c, p) in gaps {
        match by_code.iter_mut().find(|(k, _)| *k == c) {
            Some((_, v)) => v.push(p),
            None => by_code.push((c, vec![p])),
        }
    }
    let mut status = format!(
        "# BASIC conformance corpus (crates/zxc/tests/basic_corpus.rs): programs\n# compiled by zxc / total. Target: 100% (DESIGN.md decision 8).\ncompiled {compiled} / {total} ({}%)\n# Gaps: unsupported features (code: programs).\n",
        compiled * 100 / total
    );
    for (c, ps) in &by_code {
        let what = zxc_basic::unsupported::FEATURES.iter().find(|f| f.code == c).map_or("", |f| f.what);
        status += &format!("{c} {what}: {}\n", ps.join(", "));
    }
    eprintln!("{status}");
    let path = dir().join("STATUS");
    if bless() {
        std::fs::write(&path, &status).unwrap();
    }
    let recorded = std::fs::read_to_string(&path).unwrap_or_default();
    let before: usize = recorded
        .lines()
        .find_map(|l| l.strip_prefix("compiled ")?.split_whitespace().next()?.parse().ok())
        .unwrap_or(0);
    assert!(compiled >= before, "fewer corpus programs compile than recorded in STATUS ({compiled} < {before})");
    if recorded != status {
        eprintln!("tests/basic/STATUS is out of date: ZXC_BLESS=1 rewrites it");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn corpus_matches_zxbc() {
    if zxc::zxbc::find().is_none() {
        eprintln!("zxbc not installed (tools/zxbc-oracle.sh): differential corpus skipped");
        return;
    }
    let mut failures = Vec::new();
    let mut same = 0;
    for (name, text) in programs() {
        if differ::ours(&text, &Options::default()).is_err() {
            // Not ours yet: zxbc must take it (the corpus is valid BASIC).
            let z = zxc::zxbc::find().unwrap();
            if let Err(e) = zxc::zxbc::compile(&z, &[("main.bas".into(), text.clone())], &Default::default()) {
                failures.push(format!("{name}: zxbc does not compile it either: {e}"));
            }
            continue;
        }
        match differ::compare(&text, &Options::default()) {
            Ok(Verdict::Same(_)) => same += 1,
            Ok(v) => failures.push(format!("{name}: {v:?}")),
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    eprintln!("{same} corpus programs identical to zxbc");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Generated programs (crates/zxc-basic/src/fuzz.rs), a bounded set:
/// `zxc differ --fuzz FIRST COUNT` runs more.
#[test]
fn generated_programs_match_zxbc() {
    if zxc::zxbc::find().is_none() {
        eprintln!("zxbc not installed (tools/zxbc-oracle.sh): differential fuzz skipped");
        return;
    }
    let mut failures = Vec::new();
    for seed in 1000..1024 {
        let p = zxc_basic::fuzz::program(seed);
        // Debug and optimised builds.
        for profile in [zxc::Profile::Debug, zxc::Profile::Release] {
            match differ::compare(&p, &Options { profile, ..Options::default() }) {
                Ok(Verdict::Same(_) | Verdict::OracleFailed(_)) => {}
                Ok(Verdict::NoOracle) => unreachable!(),
                Err(e) => failures.push(format!("seed {seed} ({profile:?}):\n{p}\n{e}")),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
