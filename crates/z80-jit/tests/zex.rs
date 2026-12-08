//! ZEXDOC / ZEXALL (crates/z80/tests/data/zex) run entirely under an
//! engine with a FastBus: a flat 64K RAM and a minimal CP/M BDOS (functions
//! 2 and 9 at 0x0005, trapped as an engine stop point; warm boot at 0x0000
//! ends the run). Compares the speed of LlvmEngine with Interpreter.
//!
//!     cargo test -p z80-jit --release --test zex -- --ignored --nocapture
//!
//! ZEX_ENGINE=interpreter|llvm|both (default both), ZEX_FILE=zexdoc|zexall.

mod common;
use common::*;
use std::time::Instant;
use z80::Z80;
use z80::fast::{Engine, Exit, Interpreter};
use z80_jit::LlvmEngine;

fn run_zex(file: &str, engine: &mut dyn Engine) -> (String, u64, f64) {
    let path = format!("{}/../z80/tests/data/zex/{file}", env!("CARGO_MANIFEST_DIR"));
    let prog = std::fs::read(&path).unwrap();
    let mut bus = TestBus::flat();
    bus.load(0x100, &prog);
    bus.load(0x0005, &[0xC9]);
    bus.load(0x0006, &[0x00, 0xFE]);
    let mut cpu = Z80::new();
    cpu.pc = 0x0100;
    cpu.sp = 0xFE00;
    engine.set_stops(&[0x0000, 0x0005]);
    let mut out = String::new();
    let mut t = 0u64;
    let start = Instant::now();
    loop {
        let (nt, exit) = engine.run(&mut cpu, &mut bus, t, u64::MAX);
        t = nt;
        match exit {
            Exit::Stop if cpu.pc == 0x0000 => break,
            Exit::Stop => {
                match cpu.c() {
                    2 => out.push(cpu.e() as char),
                    9 => {
                        let mut a = cpu.de;
                        while bus.peek(a) != b'$' {
                            out.push(bus.peek(a) as char);
                            a = a.wrapping_add(1);
                        }
                    }
                    _ => {}
                }
                // RET (the BDOS returns immediately; no time passes).
                cpu.pc = bus.peek(cpu.sp) as u16 | (bus.peek(cpu.sp.wrapping_add(1)) as u16) << 8;
                cpu.sp = cpu.sp.wrapping_add(2);
            }
            // EI: nothing to deliver here.
            Exit::Ei => {}
            e => panic!("unexpected exit {e:?} at {:04X}", cpu.pc),
        }
    }
    let secs = start.elapsed().as_secs_f64();
    (out.replace('\r', ""), t, secs)
}

fn check(file: &str) {
    let which = std::env::var("ZEX_ENGINE").unwrap_or("both".into());
    let mut results = Vec::new();
    if which == "both" || which == "interpreter" {
        let mut e = Interpreter::default();
        results.push(("interpreter", run_zex(file, &mut e), None));
    }
    if which == "both" || which == "llvm" {
        let mut e = LlvmEngine::new();
        let r = run_zex(file, &mut e);
        results.push(("LLVM", r, Some(e.stats())));
    }
    for (name, (text, t, secs), stats) in &results {
        println!("{text}");
        let ok = text.lines().filter(|l| l.contains("OK")).count();
        let err = text.lines().filter(|l| l.contains("ERROR")).count();
        println!(
            "{file} on {name}: {ok} OK, {err} ERROR; {t} T-states in {secs:.2} s = {:.0} emulated MHz",
            *t as f64 / secs / 1e6
        );
        if let Some(s) = stats {
            println!("  {s:?}");
        }
        assert!(text.contains("Tests complete"), "{file} did not finish");
        assert_eq!(err, 0, "{file}: {err} tests failed on {name}");
        assert_eq!(ok, 67, "{file}: expected 67 OK lines on {name}");
    }
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn zexdoc() {
    check("zexdoc.com");
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn zexall() {
    check("zexall.com");
}
