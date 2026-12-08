//! Performance recording (`Machine::set_perf`): it never changes what the
//! machine does (per-frame state and picture hashes with it on and off),
//! and it records what a program does: interrupts and their routines,
//! halted and busy time, border writes, screen flips, probes, the stacks.

mod common;

use common::*;
use zx::{AccessKind, Machine, Model, PerfConfig, PerfFrame, PerfKind, PERF_BIN_T};

static BENCH_TAP: &[u8] = include_bytes!("data/bench.tap");
static HELLO_TAP: &[u8] = include_bytes!("data/hello.tap");

fn fnv(d: &[u8]) -> u64 {
    d.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

fn hashes(m: &mut Machine, frames: u32, perf_from: Option<u32>) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    for f in 0..frames {
        if perf_from == Some(f) {
            m.set_perf(Some(PerfConfig {
                probes: vec![0x0038, 0x0556, 0x8000],
                // The ROM's KEY-SCAN, LD-BYTES and BEEPER timed; its
                // interrupt routine as a wait.
                routines: vec![0x028E, 0x0556, 0x03B5],
                wait: Some((0x0038, 0x0052)),
                // The source-level profile and its call tree.
                profile: true,
                entries: vec![0x0038, 0x028E, 0x8000],
                ..Default::default()
            }));
        }
        m.run_frame();
        let fb: Vec<u8> = m.framebuffer().iter().flat_map(|p| p.to_le_bytes()).collect();
        out.push((fnv(&m.save_state()), fnv(&fb)));
        if f % 7 == 0 {
            m.take_perf_frames();
        }
    }
    out
}

/// The same frames, recording off and on (from the start, and switched on
/// mid-run), on every model family: tapes loading through the ROM (traps)
/// and running.
#[test]
fn recording_does_not_change_emulation() {
    for model in [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus3, Model::Pentagon128, Model::Spectrum16k] {
        for (name, tap) in [("bench.tap", BENCH_TAP), ("hello.tap", HELLO_TAP)] {
            let run = |perf_from: Option<u32>| {
                let mut m = Machine::new(model);
                m.load_file(name, tap).unwrap();
                hashes(&mut m, 900, perf_from)
            };
            let off = run(None);
            for from in [0, 333] {
                let on = run(Some(from));
                let diff = off.iter().zip(&on).position(|(a, b)| a != b);
                assert_eq!(diff, None, "{model:?} {name}: recording from frame {from} changed frame {diff:?}");
            }
        }
    }
}

/// Load `code` at $8000 on a booted machine and run it from there.
fn run_code(model: Model, code: &[u8]) -> Machine {
    let mut m = Machine::new(model);
    run_frames(&mut m, if model == Model::Spectrum48k { 100 } else { 150 });
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    let c = m.cpu_mut();
    c.pc = 0x8000;
    c.sp = 0x7F00;
    m
}

fn record(m: &mut Machine, frames: u32, probes: Vec<u16>) -> Vec<PerfFrame> {
    m.set_perf(Some(PerfConfig { probes, stack: Some((0x7E00, 0x7F00)), ..Default::default() }));
    let mut out = Vec::new();
    for _ in 0..frames {
        m.run_frame();
        out.extend(m.take_perf_frames());
    }
    out
}

/// IM 1 with HALT: one interrupt a frame, taken at once (the CPU is
/// halted), the ROM's routine returning; the rest halted but for two
/// border writes after each interrupt.
#[test]
fn interrupts_halts_and_border_writes() {
    // ei; loop: halt; ld a,2; out ($fe),a; xor a; out ($fe),a; jr loop
    let code = [0xFB, 0x76, 0x3E, 0x02, 0xD3, 0xFE, 0xAF, 0xD3, 0xFE, 0x18, 0xF6];
    let mut m = run_code(Model::Spectrum48k, &code);
    let frames = record(&mut m, 20, vec![0x8002]);
    assert!(frames.len() >= 19, "{} frames recorded", frames.len());
    for f in &frames[2..] {
        assert!(f.complete);
        assert_eq!(f.total, 69_888);
        assert_eq!(f.ints, 1, "frame {}: {} interrupts", f.frame, f.ints);
        let ev = |k: PerfKind| f.events.iter().filter(|e| e.kind == k).collect::<Vec<_>>();
        let int = ev(PerfKind::Int);
        assert_eq!(int.len(), 1);
        assert!(int[0].t < 8, "interrupt at {}", int[0].t);
        assert_eq!(int[0].a, 0x8002, "the return address: after the HALT");
        let end = ev(PerfKind::IntEnd);
        assert_eq!(end.len(), 1);
        assert!(end[0].t > 500 && end[0].t < 2500, "ROM interrupt routine ends at {}", end[0].t);
        assert_eq!(ev(PerfKind::Border).len(), 2);
        let probe = ev(PerfKind::Probe);
        assert_eq!(probe.len(), 1);
        assert_eq!(probe[0].a, 0x8002);
        assert_eq!(probe[0].b, 0xD302, "the word after the probe");
        assert!(probe[0].t >= end[0].t);
        // Busy: the interrupt routine and a few instructions; the rest halted.
        assert!((f.total..f.total + 32).contains(&(f.busy + f.halted)), "{} + {}", f.busy, f.halted);
        assert!(f.isr > 500 && f.isr < f.busy, "isr {} busy {}", f.isr, f.busy);
        assert!(f.halted > 60_000, "halted {}", f.halted);
        // Bins add up, and the ISR's bins carry the ROM's PCs.
        let busy: u32 = f.bins.iter().map(|b| b.busy as u32).sum();
        let halted: u32 = f.bins.iter().map(|b| b.halted as u32).sum();
        assert_eq!((busy, halted), (f.busy, f.halted));
        assert!(f.bins.iter().all(|b| b.busy as u32 + b.halted as u32 <= PERF_BIN_T));
        assert!(f.bins[2].isr > 0 && f.bins[2].has_pc && f.bins[2].pc < 0x4000);
        // The ROM's routine pushes onto the program's stack.
        assert!(f.isr_depth >= 4 && f.isr_depth < 32, "isr depth {}", f.isr_depth);
        assert_eq!(f.main_sp_min, Some(0x7F00));
    }
}

/// DI for the whole frame: no interrupt is taken (a lost interrupt).
#[test]
fn lost_interrupts() {
    // di; loop: jr loop
    let mut m = run_code(Model::Spectrum48k, &[0xF3, 0x18, 0xFE]);
    let frames = record(&mut m, 5, vec![]);
    assert!(frames[1..].iter().all(|f| f.ints == 0 && f.isr == 0 && f.halted == 0));
}

/// 128K: $7FFD writes that change the screen bit are flips (counted with
/// recording off too); others are paging events.
#[test]
fn screen_flips() {
    // ei; loop: halt; ld bc,$7ffd; ld a,8; out (c),a; ld a,9; out (c),a; ld a,1; out (c),a; xor a; out (c),a; jr loop
    let code = [
        0xFB, 0x76, 0x01, 0xFD, 0x7F, 0x3E, 0x08, 0xED, 0x79, 0x3E, 0x09, 0xED, 0x79, 0x3E, 0x01, 0xED, 0x79, 0xAF, 0xED,
        0x79, 0x18, 0xEB,
    ];
    let mut m = run_code(Model::Spectrum128k, &code);
    run_frames(&mut m, 2);
    let before = m.flip_count();
    run_frames(&mut m, 10);
    assert_eq!(m.flip_count().wrapping_sub(before), 20, "2 flips a frame, counted with recording off");
    let frames = record(&mut m, 4, vec![]);
    for f in &frames[1..] {
        let flips: Vec<_> = f.events.iter().filter(|e| e.kind == PerfKind::Flip).map(|e| e.a).collect();
        assert_eq!(flips, [1, 0]);
        // (The 128 ROM's interrupt routine pages ROMs too.)
        let end = f.events.iter().find(|e| e.kind == PerfKind::IntEnd).unwrap().t;
        assert_eq!(f.events.iter().filter(|e| e.kind == PerfKind::Paging && e.t > end).count(), 2);
    }
}

/// Turbo frames are not recorded; recording off records nothing.
#[test]
fn turbo_and_off() {
    let mut m = run_code(Model::Spectrum48k, &[0xFB, 0x76, 0x18, 0xFD]);
    m.set_cpu_speed(4);
    assert!(record(&mut m, 5, vec![]).is_empty());
    m.set_cpu_speed(1);
    assert!(!record(&mut m, 5, vec![]).is_empty());
    m.set_perf(None);
    run_frames(&mut m, 3);
    assert!(m.take_perf_frames().is_empty());
}

/// Contention attributed: every wait state to an instruction, and those of
/// memory accesses to the block accessed (the rest is I/O and internal
/// cycles). A 48K loop at $8000 reading the screen: the reads of $4000
/// lose the most, all of it to the LD A,(HL).
#[test]
fn contention_attributed() {
    // ei; loop: ld hl,$4000; ld b,0; read: ld a,(hl); inc l; nop; djnz read; jr loop
    // (28 T a read: 24 would keep hitting the same phase of the ULA's
    // pattern, and settle where it waits 0.)
    let code = [0xFB, 0x21, 0x00, 0x40, 0x06, 0x00, 0x7E, 0x2C, 0x00, 0x10, 0xFB, 0x18, 0xF4];
    let mut m = run_code(Model::Spectrum48k, &code);
    let frames = record(&mut m, 6, vec![]);
    for f in &frames[1..] {
        assert!(f.contention > 1000, "{} T contention", f.contention);
        let code: u32 = f.contention_code.iter().map(|c| c.1).sum();
        assert_eq!(f.contention_wait, 0, "no HALT, no wait configured");
        assert_eq!(code, f.contention, "every wait state to an instruction");
        let mem: u32 = f.contention_mem.iter().map(|c| c.t).sum();
        assert!(mem <= f.contention);
        // The loop reads $4000-$40FF: the LD A,(HL) at $8006 takes it all
        // (the ROM's interrupt routine runs uncontended, its stack too).
        assert_eq!(f.contention_code[0].0, 0x8006, "{:?}", &f.contention_code[..3]);
        assert_eq!(f.contention_code[0].1, f.contention);
        assert!(f.contention_mem.iter().all(|c| c.kind == AccessKind::Read && c.bank == 5 && (0x4000..0x4100).contains(&c.addr)));
        assert_eq!(mem, f.contention, "no I/O or internal contention here");
    }
    // Code in contended memory: its fetches are attributed (to the code's
    // address), on the 128K a bank's too.
    let mut m = Machine::new(Model::Spectrum128k);
    run_frames(&mut m, 150);
    // at $7000: ei; loop: nop x4; jr loop
    for (i, b) in [0xFB, 0x00, 0x00, 0x00, 0x00, 0x18, 0xFA].iter().enumerate() {
        m.poke(0x7000 + i as u16, *b);
    }
    m.cpu_mut().pc = 0x7000;
    m.cpu_mut().sp = 0xBF00;
    let frames = record(&mut m, 4, vec![]);
    let f = &frames[2];
    assert!(f.contention > 1000);
    // Fetches of the NOPs and the JR, the JR's offset read; its five
    // internal cycles (contended on the 128K too) are the rest.
    let fetch: u32 = f.contention_mem.iter().filter(|c| c.kind == AccessKind::Fetch).map(|c| c.t).sum();
    let mem: u32 = f.contention_mem.iter().map(|c| c.t).sum();
    assert!(fetch * 3 > f.contention && mem < f.contention, "{fetch} {mem} of {}", f.contention);
    assert!(f.contention_mem.iter().all(|c| c.bank == 5 && c.addr == 0x7000 && c.kind != AccessKind::Write), "{:?}", f.contention_mem);
    assert!(f.contention_code.iter().all(|c| (0x7001..0x7006).contains(&c.0)), "{:?}", f.contention_code);
    // Halted in contended memory: that costs nothing, it is counted apart;
    // so is the configured wait (here the loop around the HALT).
    for wait in [None, Some((0x7001, 0x7004))] {
        let mut m = Machine::new(Model::Spectrum48k);
        run_frames(&mut m, 150);
        // at $7000: ei; loop: halt; jr loop; (never) nop
        for (i, b) in [0xFB, 0x76, 0x18, 0xFD, 0x00].iter().enumerate() {
            m.poke(0x7000 + i as u16, *b);
        }
        m.cpu_mut().pc = 0x7000;
        m.cpu_mut().sp = 0xBF00;
        m.set_perf(Some(PerfConfig { wait, ..Default::default() }));
        run_frames(&mut m, 4);
        let frames = m.take_perf_frames();
        let f = &frames[2];
        let code: u32 = f.contention_code.iter().map(|c| c.1).sum();
        assert!(f.contention_wait > 1000, "{wait:?}: {} of {}", f.contention_wait, f.contention);
        assert_eq!(code + f.contention_wait, f.contention);
        let mem: u32 = f.contention_mem.iter().map(|c| c.t).sum();
        assert!(mem <= code);
        if wait.is_some() {
            // The JR too, the ROM's interrupt routine not.
            assert!(f.contention_code.iter().all(|c| c.0 < 0x4000), "{:?}", f.contention_code);
        } else {
            assert!(f.contention_code.iter().all(|c| c.0 == 0x7002 || c.0 < 0x4000), "{:?}", f.contention_code);
        }
    }
}

/// Beam races: writes to the displayed screen on the paper line the beam
/// is drawing. A loop storing to one byte all frame long races the beam
/// while it draws that byte's line (an attribute: its 8 lines); a screen
/// that is not displayed never races.
#[test]
fn beam_races() {
    // ei; ld hl,nn; loop: inc a; ld (hl),a; jr loop (every store changes the byte)
    let looping = |hl: u16| [0xFB, 0x21, hl as u8, (hl >> 8) as u8, 0x3C, 0x77, 0x18, 0xFC];
    // ei; ld hl,nn; ld (hl),a; loop: ld (hl),a; jr loop (the same byte again and again)
    let same = |hl: u16| [0xFB, 0x21, hl as u8, (hl >> 8) as u8, 0x77, 0x77, 0x18, 0xFD];
    let lines = |f: &PerfFrame| -> Vec<usize> { (0..f.race_lines.len()).filter(|&i| f.race_lines[i] > 0).collect() };
    // Line 0's first byte; line 1's ($4100); attribute row 1 ($5820).
    for (hl, want) in [(0x4000u16, 0..=0usize), (0x4100, 1..=1), (0x5820, 8..=15)] {
        let mut m = run_code(Model::Spectrum48k, &looping(hl));
        let frames = record(&mut m, 4, vec![]);
        let f = &frames[2];
        // 128 T of paper a line (an attribute: 7 lines and 128 T) at 19 T a
        // store, more when contended.
        let expect = if want.start() == want.end() { 3..=8 } else { 45..=100 };
        assert!(expect.contains(&f.races), "${hl:04X}: {} races, lines {:?}", f.races, lines(f));
        assert!(lines(f).iter().all(|l| want.contains(l)) && !lines(f).is_empty(), "${hl:04X}: {:?}", lines(f));
        // Each race is an event at its T-state, on the line the beam draws.
        let ev: Vec<_> = f.events.iter().filter(|e| e.kind == PerfKind::Race).collect();
        assert_eq!(ev.len() as u32, f.races.min(zx::PERF_MAX_RACE_EVENTS), "${hl:04X}");
        // (The 48K: the first paper pixel at 14,336 T, 224 T a line.)
        for e in &ev {
            assert_eq!(e.a, hl - 0x4000, "${hl:04X}: {e:?}");
            assert_eq!(((e.t - 14_336) / 224) as u16, e.b, "${hl:04X}: {e:?}");
            assert!(want.contains(&(e.b as usize)), "${hl:04X}: {e:?}");
        }
        // Rewriting the value already there changes nothing on screen.
        let mut m = run_code(Model::Spectrum48k, &same(hl));
        let frames = record(&mut m, 4, vec![]);
        assert!(frames[1..].iter().all(|f| f.races == 0), "${hl:04X} unchanged: {:?}", frames.iter().map(|f| f.races).collect::<Vec<_>>());
    }
    // Below the paper (the bottom border's time) nothing races: line 191's
    // last byte ($57FF) is drawn before the loop's other stores.
    let mut m = run_code(Model::Spectrum48k, &looping(0x5B00));
    let frames = record(&mut m, 3, vec![]);
    assert!(frames.iter().all(|f| f.races == 0 && f.race_lines.is_empty()));
    // The 128K: bank 7 paged at $C000 is not displayed (bank 5 is) until
    // the shadow screen is selected (the 48K ROM paged in: its interrupt
    // routine leaves $7FFD alone).
    // ld bc,$7FFD; ld a,$17 (or $1F); out (c),a; ei; ld hl,$C000; loop: inc a; ld (hl),a; jr loop
    for (a, races) in [(0x17u8, false), (0x1F, true)] {
        let code = [0x01, 0xFD, 0x7F, 0x3E, a, 0xED, 0x79, 0xFB, 0x21, 0x00, 0xC0, 0x3C, 0x77, 0x18, 0xFC];
        let mut m = run_code(Model::Spectrum128k, &code);
        let frames = record(&mut m, 4, vec![]);
        let f = &frames[2];
        assert_eq!(f.races > 0, races, "$7FFD = {a:02X}: {} races", f.races);
        if races {
            assert_eq!(lines(f), vec![0]);
        }
    }
}

/// Timed routines: entry to return, interrupts left out; a routine that
/// falls through into another, and the interrupt routine itself.
#[test]
fn routine_costs() {
    // $8000: ei; loop: call $8100; jr loop
    // $8100: nop (sub_a, falls into sub_b); $8101: ld b,10; djnz $; ret
    let mut m = run_code(Model::Spectrum48k, &[0xFB, 0xCD, 0x00, 0x81, 0x18, 0xFB]);
    for (i, b) in [0x00, 0x06, 0x0A, 0x10, 0xFE, 0xC9].iter().enumerate() {
        m.poke(0x8100 + i as u16, *b);
    }
    // The stack out of contended memory: the RET's reads are timed too.
    m.cpu_mut().sp = 0xBF00;
    m.set_perf(Some(PerfConfig { routines: vec![0x8100, 0x8101, 0x0038], ..Default::default() }));
    let mut frames = Vec::new();
    for _ in 0..5 {
        m.run_frame();
        frames.extend(m.take_perf_frames());
    }
    for f in &frames[1..] {
        let get = |a: u16| f.routines.iter().find(|r| r.entry == a).copied().unwrap_or_default();
        // 7 + 9 x 13 + 8 + 10 = 142 T, and the NOP's 4; the same every
        // call though an interrupt breaks into some.
        let (a, b, isr) = (get(0x8100), get(0x8101), get(0x0038));
        assert_eq!((b.min, b.max, b.free_min, b.free_max, b.contention), (142, 142, 142, 142, 0), "{b:?}");
        assert_eq!((a.min, a.max), (146, 146), "{a:?}");
        assert_eq!(a.calls, b.calls);
        // A call of CALL (17) + JR (12) + 146 T: about 69,888 / 175 a frame.
        assert!((380..=420).contains(&a.calls), "{a:?}");
        // The ROM's interrupt routine, once a frame.
        assert_eq!(isr.calls, 1, "{isr:?}");
        assert!((500..2000).contains(&isr.min), "{isr:?}");
    }
    // With the stack in contended memory the RET's reads wait: the cost
    // varies, its contention-free part does not.
    // (From the loop again: the old stack holds the call being made.)
    m.cpu_mut().sp = 0x7F00;
    m.cpu_mut().pc = 0x8001;
    let mut frames = Vec::new();
    for _ in 0..5 {
        m.run_frame();
        frames.extend(m.take_perf_frames());
    }
    let b: Vec<_> = frames[1..].iter().filter_map(|f| f.routines.iter().find(|r| r.entry == 0x8101).copied()).collect();
    assert!(b.iter().any(|b| b.max > 142 && b.contention > 0), "{b:?}");
    assert!(b.iter().all(|b| (b.free_min, b.free_max) == (142, 142)), "{b:?}");
}

/// The source-level profile (`PerfConfig::profile`): per frame, the
/// T-states per address and the call tree's self times each sum to the
/// T-states the machine ran in the frame, and over consecutive frames to
/// the machine's T-state count; executions are counted once per
/// instruction (a HALT once, its halted time its own); the call tree
/// nests CALLs, takes calls through `push hl / ret` at a configured entry,
/// and keeps the interrupt routine apart under the root.
#[test]
fn source_profile_sums_to_the_frame() {
    // $8000: ei
    // $8001: loop: call $8100        ; sub
    // $8004:       ld hl,$800D / push hl / ld hl,$8200 / push hl / ret   ; indirect call of $8200
    // $800D:       halt
    // $800E:       jr loop
    // $8100: sub:  ld b,20 / djnz $ / call $8110 / ret
    // $8110: leaf: nop / ret
    // $8200: ind:  ld b,5 / djnz $ / ret
    let mut code = vec![0xFB, 0xCD, 0x00, 0x81];
    code.extend([0x21, 0x0D, 0x80, 0xE5, 0x21, 0x00, 0x82, 0xE5, 0xC9]);
    code.extend([0x76, 0x18, 0xF1]);
    assert_eq!(code.len(), 16);
    let mut m = run_code(Model::Spectrum48k, &code);
    // (The return address pushed is the HALT at $800D.)
    for (a, bytes) in [(0x8100u16, &[0x06, 0x14, 0x10, 0xFE, 0xCD, 0x10, 0x81, 0xC9][..]), (0x8110, &[0x00, 0xC9]), (0x8200, &[0x06, 0x05, 0x10, 0xFE, 0xC9])] {
        for (i, b) in bytes.iter().enumerate() {
            m.poke(a + i as u16, *b);
        }
    }
    m.cpu_mut().sp = 0xBF00;
    m.set_perf(Some(PerfConfig { profile: true, entries: vec![0x8100, 0x8110, 0x8200], ..Default::default() }));
    let start_t = m.frame_count() * 69_888 + m.frame_tstate() as u64;
    let mut frames = Vec::new();
    for _ in 0..6 {
        m.run_frame();
        frames.extend(m.take_perf_frames());
    }
    let end_t = m.frame_count() * 69_888 + m.frame_tstate() as u64;
    assert_eq!(frames.len(), 6);
    let mut sum_all = 0u64;
    for f in &frames {
        let ran = f.t_end - f.t_start;
        let by_addr: u64 = f.profile.iter().map(|a| a.t as u64).sum();
        let by_call: u64 = f.calls.iter().map(|c| c.self_t as u64).sum();
        assert_eq!(by_addr, ran as u64, "frame {}: per-address T vs the frame's", f.frame);
        assert_eq!(by_call, ran as u64, "frame {}: call tree T vs the frame's", f.frame);
        assert_eq!(f.busy + f.halted, ran, "frame {}", f.frame);
        assert!(f.profile.windows(2).all(|w| w[0].pc < w[1].pc));
        sum_all += by_addr;
        // The program's loop ran once a frame: each instruction counted once.
        let count = |pc: u16| f.profile.iter().find(|a| a.pc == pc).map_or(0, |a| a.count);
        let t = |pc: u16| f.profile.iter().find(|a| a.pc == pc).map_or(0, |a| a.t);
        if f.complete {
            assert_eq!(count(0x8001), 1, "the CALL");
            assert_eq!(count(0x800D), 1, "the HALT, once");
            assert!(t(0x800D) > 60_000, "the halted time is the HALT's: {}", t(0x800D));
            assert_eq!(count(0x8102), 20, "the DJNZ");
            assert_eq!(count(0x8110), 1);
            // The interrupt's acceptance is the ROM routine's, no execution.
            assert!(t(0x0038) >= 13 && count(0x0038) == 1, "{} {}", t(0x0038), count(0x0038));
            // The tree: root > sub ($8100) > leaf ($8110); root > $8200
            // (the indirect call); root > interrupt $0038.
            let node = |entry: u16, kind: zx::CallKind| f.calls.iter().position(|c| c.entry == entry && c.kind == kind);
            let sub = node(0x8100, zx::CallKind::Call).expect("sub");
            let leaf = node(0x8110, zx::CallKind::Call).expect("leaf");
            let ind = node(0x8200, zx::CallKind::Call).expect("indirect call");
            let isr = node(0x0038, zx::CallKind::Interrupt).expect("interrupt");
            assert_eq!(f.calls[sub].parent, 0);
            assert_eq!(f.calls[leaf].parent as usize, sub);
            assert_eq!(f.calls[ind].parent, 0);
            assert_eq!(f.calls[isr].parent, 0);
            assert_eq!((f.calls[sub].calls, f.calls[leaf].calls, f.calls[ind].calls, f.calls[isr].calls), (1, 1, 1, 1));
            // Self times: sub = ld b (7) + 19 x 13 + 8 + call (17) + ret (10);
            // leaf = nop + ret; the indirect routine 7 + 4 x 13 + 8 + 10.
            assert_eq!(f.calls[sub].self_t, 7 + 19 * 13 + 8 + 17 + 10);
            assert_eq!(f.calls[leaf].self_t, 4 + 10);
            assert_eq!(f.calls[ind].self_t, 7 + 4 * 13 + 8 + 10);
            // The ROM's routine calls KEY-SCAN...: inclusive time is the subtree's.
            let under = |n: usize, top: usize| {
                let mut k = n;
                loop {
                    if k == top {
                        return true;
                    }
                    if k == 0 {
                        return false;
                    }
                    k = f.calls[k].parent as usize;
                }
            };
            let isr_t: u32 = (0..f.calls.len()).filter(|&n| under(n, isr)).map(|n| f.calls[n].self_t).sum();
            assert!(isr_t > 500 && f.calls.iter().filter(|c| c.parent as usize == isr).count() >= 1, "{isr_t}");
        }
    }
    // Consecutive frames: the machine's T-states exactly.
    assert_eq!(sum_all, end_t - start_t);
}

/// `run_to_points`: stops at the first point whose condition holds, never
/// inside an interrupt routine accepted while stepping (with
/// `skip_interrupts`), and at the routine's own points otherwise.
#[test]
fn run_to_points_skips_interrupt_routines() {
    // $8000: ei; loop: inc a; ld (de),a ... simple: loop: inc c; jr loop
    let mut m = run_code(Model::Spectrum48k, &[0xFB, 0x0C, 0x18, 0xFD]);
    m.cpu_mut().bc = 0;
    m.run_frame();
    // A point in the ROM's interrupt routine ($0038) and one in the loop
    // with a condition: C reaches 200.
    let cond = zx::Condition::parse("C == 200").unwrap();
    m.run_to_points(&[(0x0038, None), (0x8001, Some(cond.clone()))], true);
    for _ in 0..50 {
        if m.run_frame().breakpoint {
            break;
        }
    }
    assert_eq!(m.stop_reason(), Some(zx::StopReason::Step { pc: 0x8001 }));
    assert_eq!(m.cpu().c(), 200);
    assert!(!m.stepping());
    // Without skipping: the interrupt routine's point stops.
    m.run_to_points(&[(0x0038, None), (0x8001, Some(zx::Condition::parse("C == 300").unwrap()))], false);
    for _ in 0..50 {
        if m.run_frame().breakpoint {
            break;
        }
    }
    assert_eq!(m.stop_reason(), Some(zx::StopReason::Step { pc: 0x0038 }));
    m.cancel_step();
    assert!(!m.stepping());
}
