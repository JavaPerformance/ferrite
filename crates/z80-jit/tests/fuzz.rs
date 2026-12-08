//! Differential fuzzing: random but valid instruction sequences (every
//! opcode, all prefixes) with random registers, flags, memory and I/O
//! input, run through `LlvmEngine` and `Interpreter` from identical states
//! by the same sequence of `run` calls. After every call everything is
//! compared: exit and T-state count, all registers (WZ, Q, R, IFFs, IM,
//! halted, EI latch ...), all memory banks, the memory map and the complete
//! I/O log with T-states.
//!
//! The programs loop (so code gets hot and compiled at various thresholds),
//! store into their own code (registers often point into it), page memory
//! (OUT to port xxFD changes slot 0/2/3), and the harness pokes memory
//! between runs both with and without `invalidate()`, sets stop points,
//! raises NMIs and resumes after HALT.
//!
//!     FUZZ_CASES=20000 cargo test -p z80-jit --release --test fuzz -- --nocapture

mod common;
use common::*;
use z80::Z80;
use z80::fast::{Engine, Exit};
use z80_jit::{LlvmEngine, Options};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

/// Opcodes that end in a jump to an absolute address: point them into the
/// program most of the time.
fn is_abs_jump(op: u8) -> bool {
    matches!(op, 0xC2 | 0xC3 | 0xC4 | 0xCA | 0xCC | 0xCD | 0xD2 | 0xD4 | 0xDA | 0xDC | 0xE2 | 0xE4 | 0xEA | 0xEC | 0xF2 | 0xF4 | 0xFA | 0xFC)
}

fn is_rel_jump(op: u8) -> bool {
    matches!(op, 0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38)
}

/// Append one random instruction.
fn gen_inst(r: &mut Rng, out: &mut Vec<u8>, base: u16, span: u16) {
    let target = |r: &mut Rng| -> u16 {
        if r.chance(90) { base.wrapping_add(r.below(span as u64) as u16) } else { r.next() as u16 }
    };
    let kind = r.below(100);
    if kind < 10 {
        out.push(0xCB);
        out.push(r.byte());
        return;
    }
    if kind < 22 {
        out.push(0xED);
        let op = if r.chance(85) {
            // Mostly defined ED opcodes, block instructions often.
            match r.below(3) {
                0 => 0x40 + r.below(0x40) as u8,
                1 => [0xA0, 0xA1, 0xA2, 0xA3, 0xA8, 0xA9, 0xAA, 0xAB, 0xB0, 0xB1, 0xB2, 0xB3, 0xB8, 0xB9, 0xBA, 0xBB][r.below(16) as usize],
                _ => [0x42, 0x4A, 0x52, 0x5A, 0x62, 0x6A, 0x72, 0x7A, 0x43, 0x4B, 0x53, 0x5B, 0x63, 0x6B, 0x73, 0x7B, 0x57, 0x5F, 0x47, 0x4F, 0x67, 0x6F, 0x44, 0x45, 0x4D][r.below(25) as usize],
            }
        } else {
            r.byte()
        };
        out.push(op);
        if matches!(op, 0x43 | 0x4B | 0x53 | 0x5B | 0x63 | 0x6B | 0x73 | 0x7B) {
            // LD (nn),rr / LD rr,(nn): often into the program.
            let a = if r.chance(30) { target(r) } else { r.next() as u16 };
            out.push(a as u8);
            out.push((a >> 8) as u8);
        }
        return;
    }
    let mut prefixed = false;
    if kind < 40 {
        prefixed = true;
        out.push(if r.chance(50) { 0xDD } else { 0xFD });
        if r.chance(5) {
            out.push(if r.chance(50) { 0xDD } else { 0xFD });
        }
        if r.chance(20) {
            // DD CB d op
            out.push(0xCB);
            out.push(r.byte());
            out.push(r.byte());
            return;
        }
        if r.chance(3) {
            out.push(0xED);
            out.push(0x40 + r.below(0x80) as u8);
            return;
        }
    }
    let mut op = r.byte();
    // HALT and EI end runs: keep them rare. DD/FD/ED/CB were handled.
    while matches!(op, 0xCB | 0xDD | 0xED | 0xFD) || (matches!(op, 0x76 | 0xFB) && r.chance(85)) {
        op = r.byte();
    }
    if op == 0xD3 && r.chance(50) {
        // OUT (0xFD),A: paging.
        out.push(0xD3);
        out.push(0xFD);
        return;
    }
    out.push(op);
    let idx_mem = prefixed
        && (matches!(op, 0x34..=0x36)
            || ((0x40..=0xBF).contains(&op) && op != 0x76 && (op & 7 == 6 || (op & 0xF8) == 0x70)));
    if idx_mem {
        out.push(r.byte()); // d
    }
    if is_abs_jump(op) {
        let a = target(r);
        out.push(a as u8);
        out.push((a >> 8) as u8);
    } else if is_rel_jump(op) {
        out.push((r.below(40) as i8 - 28) as u8);
    } else {
        match op {
            0x06 | 0x0E | 0x16 | 0x1E | 0x26 | 0x2E | 0x36 | 0x3E | 0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE
            | 0xD3 | 0xDB => out.push(r.byte()),
            0x01 | 0x11 | 0x21 | 0x31 | 0x22 | 0x2A | 0x32 | 0x3A => {
                let a = if r.chance(30) { target(r) } else { r.next() as u16 };
                out.push(a as u8);
                out.push((a >> 8) as u8);
            }
            _ => {}
        }
    }
}

fn random_cpu(r: &mut Rng, base: u16, span: u16) -> Z80 {
    let mut c = Z80::new();
    let near = |r: &mut Rng| base.wrapping_add(r.below(span as u64 + 32) as u16).wrapping_sub(16);
    let w = |r: &mut Rng| if r.chance(35) { near(r) } else { r.next() as u16 };
    c.af = r.next() as u16;
    c.bc = w(r);
    c.de = w(r);
    c.hl = w(r);
    c.ix = w(r);
    c.iy = w(r);
    c.sp = w(r);
    c.af_alt = r.next() as u16;
    c.bc_alt = r.next() as u16;
    c.de_alt = w(r);
    c.hl_alt = w(r);
    c.wz = r.next() as u16;
    c.i = r.byte();
    c.r = r.byte();
    c.q = if r.chance(50) { r.byte() } else { 0 };
    c.iff1 = r.chance(50);
    c.iff2 = r.chance(50);
    c.im = r.below(3) as u8;
    c.ei_pending = r.chance(5);
    c.ld_a_ir = r.chance(5);
    if r.chance(10) {
        // Small loop counters.
        c.bc = (c.bc & 0xFF) | ((r.below(4) as u16) << 8);
    }
    if r.chance(15) {
        c.bc = (c.bc & 0xFF00) | 0xFD; // OUT (C),r pages
    }
    c.pc = base;
    c
}

fn run_case(seed: u64, jit: &mut LlvmEngine) {
    let mut r = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
    let mut bus = TestBus::flat();
    for b in bus.mem.iter_mut() {
        *b = r.byte();
    }
    if r.chance(30) {
        bus.slot[0] = ROM;
    }
    bus.paging = r.chance(50);
    bus.seed = r.next();
    // Code in slot 1 mostly (stays mapped when paging), sometimes slot 3
    // or 0 (ROM when mapped as ROM: stores into it are no-ops).
    let base: u16 = match r.below(10) {
        0 => 0xC000 + r.below(0x3F00) as u16,
        1 => r.below(0x3F00) as u16,
        _ => 0x4000 + r.below(0x3F00) as u16,
    };
    let n = 3 + r.below(40);
    let mut code = Vec::new();
    let span = (n * 3) as u16;
    for _ in 0..n {
        gen_inst(&mut r, &mut code, base, span);
    }
    // Loop back.
    code.extend([0xC3, base as u8, (base >> 8) as u8]);
    bus.load(base, &code);
    let cpu = random_cpu(&mut r, base, code.len() as u16);
    jit.invalidate();
    let mut p = Pair::new(Borrowed(jit), cpu, bus);
    let stops: Vec<u16> = if r.chance(15) {
        (0..1 + r.below(3)).map(|_| base.wrapping_add(r.below(code.len() as u64) as u16)).collect()
    } else {
        Vec::new()
    };
    p.set_stops(&stops);
    let runs = 4 + r.below(24);
    let mut until = p.t;
    for k in 0..runs {
        until += 1 + match r.below(4) {
            0 => r.below(64),
            1 => r.below(1000),
            2 => r.below(20000),
            _ => r.below(200000),
        };
        if r.chance(5) {
            p.cj.nmi_pending = true;
            p.ci.nmi_pending = true;
        }
        if r.chance(40) {
            // Background mode: let compiled regions arrive mid-case.
            p.jit.0.wait_for_compiler();
        }
        let ctx = format!("seed {seed} run {k}/{runs} base {base:04X} code {code:02X?} stops {stops:04X?}");
        let exit = p.run(until, &ctx);
        if exit == Exit::Halt {
            // Like the machine: something gets the CPU out of HALT.
            p.cj.halted = false;
            p.ci.halted = false;
        }
        // Change memory behind the engine's back with invalidate() (a
        // snapshot, a POKE), as the Engine contract requires.
        if r.chance(20) {
            let a = if r.chance(70) { base.wrapping_add(r.below(code.len() as u64) as u16) } else { r.next() as u16 };
            let v = r.byte();
            p.bj.poke(a, v);
            p.bi.poke(a, v);
            p.jit.0.invalidate();
        }
        if r.chance(10) {
            // The CPU itself writes memory outside the engine without
            // telling it: what the machine does when it accepts an interrupt
            // (pushes) or steps the instruction after EI. Here: a push of
            // PC like an interrupt, into the code sometimes.
            if r.chance(50) {
                let sp = if r.chance(50) { base.wrapping_add(r.below(code.len() as u64 + 2) as u16) } else { p.cj.sp };
                p.cj.sp = sp;
                p.ci.sp = sp;
            }
            interrupt_outside(&mut p);
        }
        if r.chance(3) {
            // Step one instruction outside the engines (like the machine
            // after Exit::Ei), with a plain bus.
            step_outside(&mut p);
        }
        if r.chance(3) {
            let s: Vec<u16> = (0..r.below(3)).map(|_| base.wrapping_add(r.below(code.len() as u64) as u16)).collect();
            p.set_stops(&s);
        }
    }
}

/// Accept an interrupt on both CPUs outside the engines (IM 1 push and
/// jump, 13 T), as the machine does with Z80::step.
fn interrupt_outside(p: &mut Pair<Borrowed<'_>>) {
    for (c, b) in [(&mut p.cj, &mut p.bj), (&mut p.ci, &mut p.bi)] {
        let pc = c.pc;
        c.sp = c.sp.wrapping_sub(1);
        z80::fast::FastBus::write(b, c.sp, (pc >> 8) as u8);
        c.sp = c.sp.wrapping_sub(1);
        z80::fast::FastBus::write(b, c.sp, pc as u8);
        c.halted = false;
        c.iff1 = false;
        c.iff2 = false;
        c.ei_pending = false;
        c.q = 0;
        c.r = (c.r & 0x80) | (c.r.wrapping_add(1) & 0x7F);
        c.pc = 0x0038;
        c.wz = 0x0038;
    }
    p.t += 13;
}

/// Execute one instruction on both CPUs with Z80::step on a plain bus over
/// each TestBus (the JIT is not told).
fn step_outside(p: &mut Pair<Borrowed<'_>>) {
    struct B<'a>(&'a mut TestBus, u64);
    impl z80::Bus for B<'_> {
        fn fetch(&mut self, a: u16, _: u16) -> u8 {
            self.1 += 4;
            z80::fast::FastBus::read(self.0, a)
        }
        fn read(&mut self, a: u16) -> u8 {
            self.1 += 3;
            z80::fast::FastBus::read(self.0, a)
        }
        fn write(&mut self, a: u16, v: u8) {
            self.1 += 3;
            z80::fast::FastBus::write(self.0, a, v)
        }
        fn internal(&mut self, _: u16, n: u32) {
            self.1 += n as u64;
        }
        fn input(&mut self, port: u16) -> u8 {
            self.1 += 4;
            z80::fast::FastBus::input(self.0, port, self.1 - 1)
        }
        fn output(&mut self, port: u16, v: u8) {
            self.1 += 4;
            z80::fast::FastBus::output(self.0, port, v, self.1 - 1);
        }
        fn int_ack(&mut self) -> u8 {
            self.1 += 7;
            0xFF
        }
        fn int_line(&mut self) -> bool {
            false
        }
    }
    let t = p.t;
    let mut bj = B(&mut p.bj, t);
    p.cj.step(&mut bj);
    let tj = bj.1;
    let mut bi = B(&mut p.bi, t);
    p.ci.step(&mut bi);
    assert_eq!(tj, bi.1);
    p.t = tj;
}

/// The engine borrowed for one case (engines are reused across cases).
struct Borrowed<'a>(&'a mut LlvmEngine);
impl Engine for Borrowed<'_> {
    fn run(&mut self, cpu: &mut Z80, bus: &mut dyn z80::fast::FastBus, t: u64, until: u64) -> (u64, Exit) {
        self.0.run(cpu, bus, t, until)
    }
    fn invalidate(&mut self) {
        self.0.invalidate()
    }
    fn set_stops(&mut self, pcs: &[u16]) {
        self.0.set_stops(pcs)
    }
    fn name(&self) -> &'static str {
        "borrowed"
    }
}

/// FUZZ_ONLY=seed: that case alone, with fresh engines at every threshold.
#[test]
fn fuzz_one() {
    let Some(seed) = std::env::var("FUZZ_ONLY").ok().and_then(|s| s.parse::<u64>().ok()) else { return };
    for thr in [1, 2, 3, 5, 24] {
        eprintln!("seed {seed} threshold {thr}");
        let mut jit = LlvmEngine::with_options(fuzz_options(thr));
        run_case(seed, &mut jit);
    }
}

/// FUZZ_SEQ=thr:seed,seed,...: those cases in order on one engine.
#[test]
fn fuzz_seq() {
    let Ok(spec) = std::env::var("FUZZ_SEQ") else { return };
    let (thr, seeds) = spec.split_once(':').unwrap();
    let mut jit = LlvmEngine::with_options(fuzz_options(thr.parse().unwrap()));
    for s in seeds.split(',') {
        eprintln!("case {s}");
        run_case(s.parse().unwrap(), &mut jit);
    }
}

#[test]
fn differential_fuzz() {
    let cases: u64 = std::env::var("FUZZ_CASES").ok().and_then(|s| s.parse().ok()).unwrap_or(3000);
    let seed0: u64 = std::env::var("FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(32) as u64;
    let t0 = std::time::Instant::now();
    let stats: Vec<z80_jit::Stats> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|th| {
                s.spawn(move || {
                    let mut stats = z80_jit::Stats::default();
                    let mut k = th;
                    let mut jit = LlvmEngine::default();
                    while k < cases {
                        let seed = seed0 + k;
                        if k % 50 == th % 50 || k < threads {
                            // A fresh engine now and then, with a random
                            // threshold.
                            let thr = [1, 1, 2, 3, 5, 24][(seed % 6) as usize];
                            let st = jit.stats();
                            add(&mut stats, &st);
                            jit = LlvmEngine::with_options(fuzz_options(thr));
                        }
                        if std::env::var("FUZZ_TRACE").is_ok() {
                            eprintln!("case {seed}");
                        }
                        let tc = std::time::Instant::now();
                        run_case(seed, &mut jit);
                        if std::env::var("FUZZ_TRACE").is_ok() {
                            eprintln!("done {seed} {:?}", tc.elapsed());
                        }
                        k += threads;
                    }
                    add(&mut stats, &jit.stats());
                    stats
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut tot = z80_jit::Stats::default();
    for s in &stats {
        add(&mut tot, s);
    }
    eprintln!("{cases} cases in {:?} on {threads} threads: {tot:?}", t0.elapsed());
    assert!(tot.regions > 0);
}

/// Random code makes poor regions: keep them small so compiling stays fast.
/// Synchronous compiles (reproducible), except FUZZ_BACKGROUND=1.
fn fuzz_options(thr: u16) -> Options {
    let background = std::env::var("FUZZ_BACKGROUND").is_ok_and(|v| v == "1");
    Options { hot_threshold: thr, max_region_insts: 200, background, compile_threads: 1, ..Options::default() }
}

fn add(a: &mut z80_jit::Stats, b: &z80_jit::Stats) {
    a.regions += b.regions;
    a.blocks += b.blocks;
    a.compile_time += b.compile_time;
    a.max_compile = a.max_compile.max(b.max_compile);
    a.ir_time += b.ir_time;
    a.opt_time += b.opt_time;
    a.codegen_time += b.codegen_time;
    a.insts += b.insts;
    a.unique_insts += b.unique_insts;
    a.interpreted += b.interpreted;
    a.calls += b.calls;
    a.invalidated += b.invalidated;
    a.verifications += b.verifications;
}
