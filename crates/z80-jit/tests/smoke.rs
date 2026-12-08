//! First checks: a small loop and stop points, compiled synchronously and in
//! the background, against the interpreter.
mod common;
use common::*;
use z80::Z80;
use z80_jit::{LlvmEngine, Options};

#[test]
fn simple_loop() {
    // LD B,10; LD A,0; loop: ADD A,B; DJNZ loop; LD (0x9000),A; JP 0x8000
    let prog = [0x06, 10, 0x3E, 0, 0x80, 0x10, 0xFD, 0x32, 0x00, 0x90, 0xC3, 0x00, 0x80];
    let mut bus = TestBus::flat();
    bus.load(0x8000, &prog);
    let mut cpu = Z80::new();
    cpu.pc = 0x8000;
    for thr in [1, 2, 24] {
        let jit = LlvmEngine::with_options(Options { hot_threshold: thr, background: false, ..Options::default() });
        let mut p = Pair::new(jit, cpu.clone(), bus.clone());
        let mut until = 0;
        for k in 0..50 {
            until += 37 + k * 101;
            p.run(until, &format!("thr {thr} run {k}"));
        }
        let st = p.jit.stats();
        eprintln!("thr {thr}: {st:?}");
        assert!(st.calls > 0, "nothing ran compiled");
    }
}

#[test]
fn stops_set_later() {
    let prog = [0xBF, 0x2E, 0x1E, 0x42, 0xC3, 0xE9, 0x4D];
    let mut bus = TestBus::flat();
    bus.load(0x4DE9, &prog);
    let mut cpu = Z80::new();
    cpu.pc = 0x4DE9;
    for stop in 0x4DE9..0x4DF0u16 {
        let jit = LlvmEngine::with_options(Options { hot_threshold: 1, background: false, ..Options::default() });
        let mut p = Pair::new(jit, cpu.clone(), bus.clone());
        p.run(500, "before");
        p.set_stops(&[stop]);
        p.run(5000, &format!("after stop {stop:04X}"));
        p.run(9000, &format!("after stop {stop:04X} 2"));
    }
}

#[test]
fn background_compile() {
    let prog = [0x06, 10, 0x3E, 0, 0x80, 0x10, 0xFD, 0x32, 0x00, 0x90, 0xC3, 0x00, 0x80];
    let mut bus = TestBus::flat();
    bus.load(0x8000, &prog);
    let mut cpu = Z80::new();
    cpu.pc = 0x8000;
    let jit = LlvmEngine::with_options(Options { hot_threshold: 2, background: true, ..Options::default() });
    let mut p = Pair::new(jit, cpu, bus);
    let mut until = 0;
    for k in 0..200 {
        until += 5000;
        p.run(until, &format!("run {k}"));
        if k == 20 {
            p.jit.wait_for_compiler();
        }
    }
    let st = p.jit.stats();
    eprintln!("{st:?}");
    assert!(st.regions > 0 && st.calls > 0);
}
