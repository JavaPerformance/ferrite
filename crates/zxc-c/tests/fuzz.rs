//! Differential fuzzing: zxc_c::fuzz programs through the interpreter
//! (before and after the IR passes) against gcc. Skips the gcc side when
//! gcc is missing.
mod common;


use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use zxc_c::fuzz::{generate, generate_m6, reduce};

fn tmp() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("zxc-c-fuzz")
}

fn zxc(src: &str) -> Result<u16, String> {
    let m = match zxc_c::compile_one("fuzz.c", src) {
        Ok(o) => o.module,
        Err(e) => return Err(format!("compile: {}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n"))),
    };
    common::run_module(&m)
}

/// Check one seed; Err with a (reduced) report on a mismatch.
fn check(seed: u64, gcc: bool, gen_fn: fn(u64) -> String, prefix: &str) -> Result<(), String> {
    let src = gen_fn(seed);
    let ours = zxc(&src).map_err(|e| format!("seed {seed}: {e}\n{src}"))?;
    if !gcc {
        return Ok(());
    }
    let tag = format!("{prefix}s{seed}");
    let want = common::host::host_result(&src, &tmp(), &tag).map_err(|e| format!("seed {seed}: host: {e}"))?;
    if ours == want {
        return Ok(());
    }
    let mut budget = 400;
    // Keep every return (a function falling off its end is UB on the host).
    let returns = |s: &str| s.lines().filter(|l| l.trim_start().starts_with("return")).count();
    let nret = returns(&src);
    let reduced = reduce(&src, &mut |s| {
        if budget == 0 || returns(s) != nret {
            return false;
        }
        budget -= 1;
        match (zxc(s), common::host::host_result(s, &tmp(), &format!("{prefix}r{seed}"))) {
            (Ok(a), Ok(b)) => a != b,
            _ => false,
        }
    });
    Err(format!("seed {seed}: zxc {ours} != gcc {want}\nreduced:\n{reduced}"))
}

fn run_seeds(seeds: std::ops::Range<u64>, threads: usize) {
    run_seeds_with(seeds, threads, generate, "");
}

fn run_seeds_with(seeds: std::ops::Range<u64>, threads: usize, gen_fn: fn(u64) -> String, prefix: &str) {
    let gcc = common::host::gcc_available();
    if !gcc {
        eprintln!("gcc not found: checking the interpreter before/after passes only");
    }
    let next = AtomicU64::new(seeds.start);
    let failures = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= seeds.end {
                    break;
                }
                if let Err(e) = check(seed, gcc, gen_fn, prefix) {
                    failures.lock().unwrap().push(e);
                }
            });
        }
    });
    let f = failures.into_inner().unwrap();
    assert!(f.is_empty(), "{} of {} seeds failed:\n{}", f.len(), seeds.end - seeds.start, f.join("\n\n"));
}

#[test]
fn fuzz_300_seeds() {
    run_seeds(0..300, 2);
}

#[test]
#[ignore = "long: 10,000 seeds (run with --ignored)"]
fn fuzz_10000_seeds() {
    run_seeds(1000..11000, 4);
}

/// M6: programs with bit-fields and designated initialisers.
#[test]
fn fuzz_m6_300_seeds() {
    run_seeds_with(0..300, 2, generate_m6, "m6");
}

#[test]
#[ignore = "long: 5,000 M6 seeds (run with --ignored)"]
fn fuzz_m6_5000_seeds() {
    run_seeds_with(1000..6000, 4, generate_m6, "m6");
}
