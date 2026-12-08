//! Random programs (zxc_c::fuzz): compiled in both profiles, run on the
//! emulated Spectrum, compared with the IR interpreter and the host C
//! compiler. A failure is reduced to a small program before it is
//! reported. A few hundred seeds in normal runs; `fuzz_10000` (ignored)
//! is the milestone run.

mod common;

use std::sync::Mutex;

use common::*;
use zxc::Profile;

fn check(seed: u64, src: &str, cc: Option<&str>) -> Result<(), String> {
    let mut want: Option<u16> = None;
    for p in [Profile::Debug, Profile::Release] {
        let b = build(&format!("fuzz{seed}.c"), src, p).map_err(|e| format!("{p:?} compile: {}", e.join("; ")))?;
        let i = run_interp(&b).map_err(|e| format!("{p:?} interpreter: {e}"))?;
        let m = run_machine(&b, 100_000_000).map_err(|e| format!("{p:?} machine: {e}"))?;
        if m != i {
            return Err(format!("{p:?}: machine {m}, interpreter {i}"));
        }
        if let Some(w) = want
            && w != m
        {
            return Err(format!("{p:?}: {m}, debug profile {w}"));
        }
        want = Some(m);
    }
    if let Some(cc) = cc {
        let dir = scratch("fuzz-host");
        let h = run_host(cc, &dir, &format!("s{seed}"), src)?;
        if Some(h) != want {
            return Err(format!("host {h}, zxc {want:?}"));
        }
    }
    Ok(())
}

fn run_seeds(seeds: std::ops::Range<u64>, threads: usize) {
    let cc = host_cc();
    let fails = Mutex::new(Vec::new());
    let next = Mutex::new(seeds.start);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let seed = {
                        let mut n = next.lock().unwrap();
                        if *n >= seeds.end {
                            break;
                        }
                        *n += 1;
                        *n - 1
                    };
                    let src = zxc_c::fuzz::generate(seed);
                    if let Err(e) = check(seed, &src, cc.as_deref()) {
                        // Reduce: keep the same kind of failure.
                        let kind = e.split(':').next().unwrap_or("").to_string();
                        let small = zxc_c::fuzz::reduce(&src, &mut |s: &str| {
                            check(seed, s, cc.as_deref()).is_err_and(|e2| e2.split(':').next().unwrap_or("") == kind)
                        });
                        fails.lock().unwrap().push(format!("seed {seed}: {e}\nreduced program:\n{small}"));
                    }
                }
            });
        }
    });
    let fails = fails.into_inner().unwrap();
    println!("{} seeds, {} failures, host compiler: {:?}", seeds.end - seeds.start, fails.len(), cc);
    assert!(fails.is_empty(), "{} failures; first:\n{}", fails.len(), fails[0]);
}

#[test]
fn fuzz_few_hundred() {
    run_seeds(0..300, 4);
}

/// Threads for the long run: `ZXC_FUZZ_THREADS` (default 4).
fn threads() -> usize {
    std::env::var("ZXC_FUZZ_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(4).clamp(1, 8)
}

#[test]
#[ignore]
fn fuzz_10000() {
    run_seeds(1000..11_000, threads());
}
