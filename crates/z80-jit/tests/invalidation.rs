//! The ways compiled code can become stale, each checked against the
//! interpreter (`Pair` compares everything after every run) and through the
//! engine's counters: invalidate() after a POKE, stores into the running
//! block, into another compiled block, data stores next to code, writes
//! into ROM, memory map changes (code keyed by memory id), LDIR over its
//! own opcode, writes made by the CPU outside the engine, stop points.

mod common;
use common::*;
use z80::Z80;
use z80::fast::Engine;
use z80_jit::{LlvmEngine, Options, Stats};

fn engine() -> LlvmEngine {
    LlvmEngine::with_options(Options { hot_threshold: 2, background: false, ..Options::default() })
}

fn pair(code: &[(u16, &[u8])], pc: u16, paging: bool) -> Pair<LlvmEngine> {
    let mut bus = TestBus::flat();
    bus.paging = paging;
    for (a, bytes) in code {
        bus.load(*a, bytes);
    }
    let mut cpu = Z80::new();
    cpu.pc = pc;
    cpu.sp = 0x7FF0;
    Pair::new(engine(), cpu, bus)
}

fn run_for(p: &mut Pair<LlvmEngine>, n: usize, step: u64, ctx: &str) {
    for k in 0..n {
        let u = p.t + step;
        p.run(u, &format!("{ctx} run {k}"));
    }
}

fn stats(p: &Pair<LlvmEngine>) -> Stats {
    p.jit.stats()
}

#[test]
fn invalidate_after_poke() {
    // loop: ADD A,B; INC B; JP loop
    let mut p = pair(&[(0x8000, &[0x80, 0x04, 0xC3, 0x00, 0x80])], 0x8000, false);
    run_for(&mut p, 20, 1000, "before");
    let s0 = stats(&p);
    assert!(s0.calls > 0, "{s0:?}");
    // ADD A,B -> SUB B, as a debugger would, then invalidate().
    p.bj.poke(0x8000, 0x90);
    p.bi.poke(0x8000, 0x90);
    p.jit.invalidate();
    run_for(&mut p, 20, 1000, "after");
    let s1 = stats(&p);
    assert!(s1.invalidated > s0.invalidated, "stale region not thrown away: {s1:?}");
    assert!(s1.calls > s0.calls + 5, "recompiled code not used: {s1:?}");
}

#[test]
fn invalidate_without_changes_keeps_code() {
    let mut p = pair(&[(0x8000, &[0x80, 0x04, 0xC3, 0x00, 0x80])], 0x8000, false);
    run_for(&mut p, 20, 1000, "before");
    let s0 = stats(&p);
    for k in 0..10 {
        p.jit.invalidate();
        run_for(&mut p, 2, 1000, &format!("inv {k}"));
    }
    let s1 = stats(&p);
    assert_eq!(s1.regions, s0.regions, "invalidate() with unchanged memory must not recompile");
    assert_eq!(s1.invalidated, 0);
}

#[test]
fn store_into_running_block() {
    // loop: LD A,(patch+1); INC A; LD (patch+1),A; patch: LD B,0; JP loop
    // The store changes the operand of the next instruction in the same
    // block: the block must stop after the store. After the first
    // invalidation the operand is compiled as a load (no more churn).
    let code = [0x3A, 0x0A, 0x80, 0x3C, 0x32, 0x0A, 0x80, 0x00, 0x00, 0x06, 0x00, 0xC3, 0x00, 0x80];
    let mut p = pair(&[(0x8000, &code)], 0x8000, false);
    run_for(&mut p, 60, 777, "smc");
    let s = stats(&p);
    assert!(s.invalidated >= 1, "{s:?}");
    assert!(s.invalidated <= 4, "operand should become a run-time load: {s:?}");
    assert!(s.calls > 50, "{s:?}");
}

#[test]
fn store_into_opcode_of_running_block() {
    // loop: LD A,(op); XOR 0x08; LD (op),A; op: INC B (0x04) <-> INC C (0x0C)
    //       JP loop
    let code = [0x3A, 0x07, 0x80, 0xEE, 0x08, 0x32, 0x07, 0x80, 0x04, 0xC3, 0x00, 0x80];
    // (op is at 0x8008: fix the addresses)
    let mut code = code;
    code[1] = 0x08;
    code[6] = 0x08;
    let mut p = pair(&[(0x8000, &code)], 0x8000, false);
    run_for(&mut p, 80, 555, "opcode smc");
    let s = stats(&p);
    assert!(s.invalidated >= 1, "{s:?}");
    // The opcode keeps changing: after a few invalidations it is left to
    // the interpreter while the rest stays compiled.
    assert!(s.invalidated <= 6, "{s:?}");
    assert!(s.interpreted > 0 && s.calls > 50, "{s:?}");
}

#[test]
fn store_into_other_compiled_block() {
    // main: CALL sub; LD A,(0x9000); INC A; LD (sub+1),A; JP main
    // sub (0x9000 area): LD C,n; RET   -- main patches sub's operand.
    let main = [0xCD, 0x00, 0x90, 0x3A, 0x01, 0x90, 0x3C, 0x32, 0x01, 0x90, 0xC3, 0x00, 0x80];
    let sub = [0x0E, 0x00, 0xC9];
    let mut p = pair(&[(0x8000, &main), (0x9000, &sub)], 0x8000, false);
    run_for(&mut p, 80, 999, "cross");
    let s = stats(&p);
    assert!(s.invalidated >= 1 && s.invalidated <= 6, "{s:?}");
    assert!(s.calls > 50, "{s:?}");
}

#[test]
fn data_next_to_code_does_not_invalidate() {
    // loop: LD HL,var; INC (HL); JP loop; var: (same 256-byte page)
    let code = [0x21, 0x07, 0x80, 0x34, 0xC3, 0x00, 0x80, 0x00];
    let mut p = pair(&[(0x8000, &code)], 0x8000, false);
    run_for(&mut p, 50, 1000, "data");
    let s = stats(&p);
    assert_eq!(s.invalidated, 0, "{s:?}");
    assert!(s.regions <= 4, "{s:?}");
}

#[test]
fn writes_into_rom_are_ignored() {
    // Code in ROM (slot 0) that writes over itself: the writes go to the
    // sink, the code stays compiled.
    // loop: LD HL,0; LD (HL),0xAF ... INC (HL) at the code; JP loop
    let code = [0x21, 0x00, 0x00, 0x34, 0x23, 0x34, 0xC3, 0x00, 0x00];
    let mut bus = TestBus::flat();
    bus.slot[0] = ROM;
    bus.load(0x0000, &code);
    let cpu = Z80::new();
    let mut p = Pair::new(engine(), cpu, bus);
    run_for(&mut p, 50, 1000, "rom");
    let s = stats(&p);
    assert_eq!(s.invalidated, 0, "{s:?}");
    assert!(s.calls > 40, "{s:?}");
}

#[test]
fn memory_map_change_switches_code() {
    // Slot 3 holds bank 5 or bank 7 (port 0xFD). The same address has
    // different code in each bank; both stay compiled.
    // main (slot 1): LD A,0x0D; OUT (0xFD),A; CALL 0xC000; LD A,0x0F;
    //                OUT (0xFD),A; CALL 0xC000; JP main
    // bank 5 at 0xC000: INC B; RET      bank 7 at 0xC000: INC C; RET
    let main = [
        0x3E, 0x0D, 0xD3, 0xFD, 0xCD, 0x00, 0xC0, 0x3E, 0x0F, 0xD3, 0xFD, 0xCD, 0x00, 0xC0, 0xC3, 0x00, 0x40,
    ];
    let mut bus = TestBus::flat();
    bus.paging = true;
    bus.load(0x4000, &main);
    bus.slot[3] = 5;
    bus.load(0xC000, &[0x04, 0xC9]);
    bus.slot[3] = 7;
    bus.load(0xC000, &[0x0C, 0xC9]);
    bus.slot[3] = 3;
    let mut cpu = Z80::new();
    cpu.pc = 0x4000;
    cpu.sp = 0x7FF0;
    let mut p = Pair::new(engine(), cpu, bus);
    run_for(&mut p, 30, 1000, "paging warm-up");
    let s0 = stats(&p);
    run_for(&mut p, 50, 1000, "paging");
    let s1 = stats(&p);
    assert_eq!(s1.invalidated, 0, "{s1:?}");
    assert_eq!(s1.regions, s0.regions, "paging back and forth must not recompile: {s1:?}");
    assert!(s1.calls > s0.calls + 100, "{s1:?}");
    assert!(p.cj.b() != 0 && p.cj.c() != 0);
}

#[test]
fn ldir_over_its_own_opcode() {
    // LD HL,src; LD DE,0x8009; LD BC,4; LDIR (at 0x8009, copies NOP NOP NOP
    // NOP over itself and the next bytes); then JP to restore and repeat.
    let code = [
        0x21, 0x20, 0x80, // LD HL,0x8020
        0x11, 0x09, 0x80, // LD DE,0x8009
        0x01, 0x04, 0x00, // LD BC,4
        0xED, 0xB0, // 0x8009: LDIR
        0x21, 0x30, 0x80, // LD HL,0x8030 (restore the LDIR)
        0x11, 0x09, 0x80, 0x01, 0x02, 0x00, 0xED, 0xB0, // copies ED B0 back... with LDIR at 0x8014
        0xC3, 0x00, 0x80,
    ];
    let mut p = pair(&[(0x8000, &code), (0x8020, &[0x00, 0x00, 0x00, 0x00]), (0x8030, &[0xED, 0xB0])], 0x8000, false);
    run_for(&mut p, 80, 333, "ldir");
}

#[test]
fn cpu_writes_outside_the_engine_are_caught() {
    // A loop is compiled; then (like the machine accepting an interrupt with
    // SP pointing into the code) two bytes of it are overwritten by a push
    // outside the engine, without invalidate().
    let mut p = pair(&[(0x8000, &[0x80, 0x04, 0x00, 0x00, 0xC3, 0x00, 0x80])], 0x8000, false);
    run_for(&mut p, 20, 1000, "before");
    for (c, b) in [(&mut p.cj, &mut p.bj), (&mut p.ci, &mut p.bi)] {
        // "push" 0x0C0C (INC C; INC C) over the two NOPs at 0x8002.
        c.sp = 0x8004;
        c.sp -= 1;
        z80::fast::FastBus::write(b, c.sp, 0x0C);
        c.sp -= 1;
        z80::fast::FastBus::write(b, c.sp, 0x0C);
        c.r = c.r.wrapping_add(1) & 0x7F;
        c.sp = 0x7FF0;
    }
    p.t += 13;
    run_for(&mut p, 20, 1000, "after");
    let s = stats(&p);
    assert!(s.invalidated >= 1, "{s:?}");
    assert!(p.cj.c() != 0);
}

#[test]
fn stops_set_on_compiled_code() {
    let mut p = pair(&[(0x8000, &[0x80, 0x04, 0x0C, 0x14, 0xC3, 0x00, 0x80])], 0x8000, false);
    run_for(&mut p, 20, 1000, "before");
    for stop in [0x8002u16, 0x8000, 0x8004] {
        p.set_stops(&[stop]);
        for k in 0..10 {
            let u = p.t + 500;
            p.run(u, &format!("stop {stop:04X} {k}"));
        }
    }
    p.set_stops(&[]);
    run_for(&mut p, 5, 1000, "after");
}
