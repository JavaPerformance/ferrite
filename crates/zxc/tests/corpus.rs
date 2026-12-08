//! The C corpus end to end: every program compiled in both profiles, run
//! on the emulated Spectrum and in the IR interpreter, compared with its
//! `// expect:` value; programs marked `// host: yes` also against the
//! host C compiler (when one is installed).

mod common;

use common::*;
use zxc::Profile;

fn check_profile(p: Profile) {
    let cases = corpus();
    assert!(cases.len() >= 50, "corpus has {} programs", cases.len());
    let mut fails = Vec::new();
    let mut total_t = 0u64;
    for c in &cases {
        let b = match build(&c.name, &c.text, p) {
            Ok(b) => b,
            Err(e) => {
                fails.push(format!("{}: compile: {}", c.name, e.join("; ")));
                continue;
            }
        };
        let machine = run_machine(&b, 200_000_000);
        let interp = run_interp(&b);
        if let Ok(r) = &machine {
            let r2 = zxc::run::run(&b, 200_000_000);
            total_t += r2.tstates;
            let _ = r;
        }
        match (c.expect, &machine, &interp) {
            (Some(e), Ok(m), Ok(i)) if *m == e && *i == e => {}
            (None, Ok(m), Ok(i)) if m == i => {}
            _ => fails.push(format!("{}: expect {:?}, machine {:?}, interpreter {:?}", c.name, c.expect, machine, interp)),
        }
    }
    println!("{:?}: {} programs, {} T-states in all", p, cases.len(), total_t);
    assert!(fails.is_empty(), "{} of {} failed ({p:?}):\n{}", fails.len(), cases.len(), fails.join("\n"));
}

#[test]
fn corpus_debug_profile() {
    check_profile(Profile::Debug);
}

#[test]
fn corpus_release_profile() {
    check_profile(Profile::Release);
}

#[test]
fn corpus_against_host_compiler() {
    let Some(cc) = host_cc() else {
        eprintln!("no host C compiler: skipped");
        return;
    };
    let dir = scratch("host-corpus");
    let mut fails = Vec::new();
    let mut n = 0;
    for c in corpus().iter().filter(|c| c.host) {
        n += 1;
        let stem = c.name.trim_end_matches(".c");
        match (run_host(&cc, &dir, stem, &c.text), c.expect) {
            (Ok(h), Some(e)) if h == e => {}
            (r, e) => fails.push(format!("{}: host {r:?}, expect {e:?}", c.name)),
        }
    }
    println!("{n} programs checked against {cc}");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
