//! Through the real machine (crates/zx) in turbo mode, where the engine
//! runs the CPU: Patrik Rak's z80test suite (output captured through a
//! breakpoint at 0x0010, which becomes an engine stop point) and the BASIC
//! benchmark (bench.tap: 3000 iterations of SQR/SIN in 48K BASIC).
//!
//!     cargo test -p z80-jit --release --test machine -- --ignored --nocapture
//!
//! Z80TEST_SPEED (default 64) sets the CPU speed for z80test; BENCH_SPEEDS
//! (default "64,256,1024") the speeds for the benchmark.

use std::time::Instant;
use z80_jit::LlvmEngine;
use zx::{Machine, Model};

fn data(path: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../zx/tests/data/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// As in crates/zx/tests/common: run until the program has printed
/// `done` through RST 0x10 (48K ROM PRINT-OUT), collecting the output.
///
/// One difference: after each breakpoint the instruction there is executed
/// with `step_instruction()`. In turbo mode the machine (crates/zx,
/// `run_frame_fast`) leaves `skip_bp` set when it resumes from a
/// breakpoint, so the next hit of the same breakpoint is not reported and
/// every second character would be lost, with any engine (Interpreter
/// included). `step_instruction` clears it.
fn capture_rst10(m: &mut Machine, max: u32, done: impl Fn(&str) -> bool) -> (String, bool, u32) {
    m.set_breakpoints(&[0x0010]);
    let mut out = String::new();
    let mut frames = 0;
    loop {
        // SCR-CT: never stop at "scroll?".
        if m.frame_count() > 150 {
            m.poke(23692, 0xFF);
        }
        let st = m.run_frame();
        if st.breakpoint {
            let a = m.cpu().a();
            match a {
                13 => out.push('\n'),
                0x20..=0x7E => out.push(a as char),
                0x7F => out.push('©'),
                _ => {}
            }
            if done(&out) {
                m.set_breakpoints(&[]);
                return (out, true, frames);
            }
            m.step_instruction();
            continue;
        }
        frames += 1;
        if frames >= max {
            m.set_breakpoints(&[]);
            return (out, false, frames);
        }
    }
}

/// The 32x24 screen as text, matched against the ROM font.
fn screen_text(m: &Machine) -> Vec<String> {
    let rom = std::fs::read(format!("{}/../../roms/48.rom", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let font = &rom[0x3D00..0x4000];
    (0..24u16)
        .map(|row| {
            let mut s = String::new();
            for col in 0..32u16 {
                let mut cell = [0u8; 8];
                for (i, b) in cell.iter_mut().enumerate() {
                    let y = row * 8 + i as u16;
                    let addr = 0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
                    *b = m.peek(addr);
                }
                let found = (0..96).find(|&c| {
                    let g = &font[c * 8..c * 8 + 8];
                    g == cell || g.iter().zip(cell.iter()).all(|(a, b)| *a == !*b)
                });
                s.push(match found {
                    Some(c) => (b' ' + c as u8) as char,
                    None => '?',
                });
            }
            s.trim_end().to_string()
        })
        .collect()
}

fn z80test_run(file: &str, speed: u32, llvm: bool) -> (u32, f64, Option<z80_jit::Stats>) {
    let mut m = Machine::new(Model::Spectrum48k);
    let shared = std::sync::Arc::new(std::sync::Mutex::new(LlvmEngine::new()));
    if llvm {
        m.set_engine(Box::new(Shared(shared.clone())));
    }
    m.set_cpu_speed(speed);
    m.load_file(file, &data(&format!("z80test/{file}"))).unwrap();
    let t0 = Instant::now();
    let (out, finished, frames) =
        capture_rst10(&mut m, 50 * 60 * 30, |s| s.contains("tests passed") || s.contains("tests failed"));
    let dt = t0.elapsed().as_secs_f64();
    eprintln!("{file} ({}):\n{out}", m.engine_name());
    assert!(finished, "{file} did not finish on {}", m.engine_name());
    assert!(out.contains("all tests passed"), "{file} failed on {}", m.engine_name());
    (frames, dt, llvm.then(|| shared.lock().unwrap().stats()))
}

/// Repetitions for timing (the minimum is reported): BENCH_REPS, default 1.
fn reps() -> usize {
    std::env::var("BENCH_REPS").ok().and_then(|s| s.parse().ok()).unwrap_or(1)
}

/// Z80TEST_ENGINE=llvm (default) | interpreter | both.
fn z80test(file: &str) {
    let speed: u32 = std::env::var("Z80TEST_SPEED").ok().and_then(|s| s.parse().ok()).unwrap_or(64);
    let engine = std::env::var("Z80TEST_ENGINE").unwrap_or("llvm".into());
    let mut line = format!("{file} at speed {speed}:");
    let (mut bi, mut bl) = ((0, f64::MAX), (0, f64::MAX, None));
    for _ in 0..reps() {
        if engine == "interpreter" || engine == "both" {
            let (f, s, _) = z80test_run(file, speed, false);
            if s < bi.1 {
                bi = (f, s);
            }
        }
        if engine == "llvm" || engine == "both" {
            let (f, s, st) = z80test_run(file, speed, true);
            if s < bl.1 {
                bl = (f, s, st);
            }
        }
    }
    if engine == "interpreter" || engine == "both" {
        line += &format!(" interpreter {} frames {:.2} s;", bi.0, bi.1);
    }
    if engine == "llvm" || engine == "both" {
        line += &format!(" LLVM {} frames {:.2} s", bl.0, bl.1);
        if engine == "both" {
            line += &format!(" ({:.2}x)", bi.1 / bl.1);
        }
        line += &format!("\n  {:?}", bl.2.unwrap());
    }
    eprintln!("{line}");
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn z80test_full() {
    z80test("z80full.tap");
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn z80test_doc() {
    z80test("z80doc.tap");
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn z80test_flags() {
    z80test("z80flags.tap");
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn z80test_docflags() {
    z80test("z80docflags.tap");
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn z80test_ccf() {
    z80test("z80ccf.tap");
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn z80test_memptr() {
    z80test("z80memptr.tap");
}

/// Frames (and host time) until bench.tap prints DONE.
fn bench_run(speed: u32, llvm: bool) -> (u32, f64, Option<z80_jit::Stats>) {
    let shared = std::sync::Arc::new(std::sync::Mutex::new(LlvmEngine::new()));
    bench_run_with(speed, llvm, &shared)
}

fn bench_run_with(
    speed: u32,
    llvm: bool,
    shared: &std::sync::Arc<std::sync::Mutex<LlvmEngine>>,
) -> (u32, f64, Option<z80_jit::Stats>) {
    let mut m = Machine::new(Model::Spectrum48k);
    // The engine is only used in turbo mode; keep a handle on its stats by
    // running the LLVM one through a shared wrapper.
    if llvm {
        m.set_engine(Box::new(Shared(shared.clone())));
    }
    // Load at speed 64: at very high speeds the machine's auto-typed
    // LOAD "" gets key repeats (the ROM's repeat timing is per frame while
    // the typing is per frame too, but a held key is scanned by many more
    // keyboard loops). The program starts right after "Program: bench".
    m.set_cpu_speed(64);
    m.load_file("bench.tap", &data("bench.tap")).unwrap();
    let mut guard = 0;
    while !screen_text(&m).iter().any(|l| l.contains("Program: bench")) {
        m.run_frame();
        guard += 1;
        assert!(guard < 5000, "bench.tap did not load:\n{}", screen_text(&m).join("\n"));
    }
    m.set_cpu_speed(speed);
    let t0 = Instant::now();
    let mut frames = 0;
    while frames < 50 * 60 * 20 {
        m.run_frame();
        frames += 1;
        if frames % 5 == 0 && screen_text(&m).iter().any(|l| l.contains("DONE")) {
            break;
        }
    }
    let secs = t0.elapsed().as_secs_f64();
    assert!(screen_text(&m).iter().any(|l| l.contains("DONE")), "benchmark did not finish:\n{}", screen_text(&m).join("\n"));
    let stats = llvm.then(|| shared.lock().unwrap().stats());
    (frames, secs, stats)
}

struct Shared(std::sync::Arc<std::sync::Mutex<LlvmEngine>>);
impl z80::fast::Engine for Shared {
    fn run(&mut self, cpu: &mut z80::Z80, bus: &mut dyn z80::fast::FastBus, t: u64, until: u64) -> (u64, z80::fast::Exit) {
        self.0.lock().unwrap().run(cpu, bus, t, until)
    }
    fn invalidate(&mut self) {
        self.0.lock().unwrap().invalidate()
    }
    fn set_stops(&mut self, pcs: &[u16]) {
        self.0.lock().unwrap().set_stops(pcs)
    }
    fn name(&self) -> &'static str {
        "LLVM"
    }
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn basic_benchmark() {
    let speeds: Vec<u32> = std::env::var("BENCH_SPEEDS")
        .unwrap_or("64,256,1024".into())
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    for speed in speeds {
        let (mut fi, mut si) = (0, f64::MAX);
        let (mut fl, mut sl, mut st) = (0, f64::MAX, None);
        let (mut fw, mut sw, mut stw) = (0, f64::MAX, None);
        for _ in 0..reps() {
            let (f, s, _) = bench_run(speed, false);
            if s < si {
                (fi, si) = (f, s);
            }
            let shared = std::sync::Arc::new(std::sync::Mutex::new(LlvmEngine::new()));
            let (f, s, x) = bench_run_with(speed, true, &shared);
            if s < sl {
                (fl, sl, st) = (f, s, x);
            }
            // Again on a new machine with the same engine: the ROM's regions
            // are verified against the new machine's ROM and reused.
            shared.lock().unwrap().wait_for_compiler();
            let (f, s, x) = bench_run_with(speed, true, &shared);
            if s < sw {
                (fw, sw, stw) = (f, s, x);
            }
        }
        eprintln!(
            "bench.tap at speed {speed}: interpreter {fi} frames {si:.2} s; LLVM {fl} frames {sl:.2} s ({:.2}x); \
             LLVM warm {fw} frames {sw:.2} s ({:.2}x)",
            si / sl,
            si / sw
        );
        if let (Some(st), Some(stw)) = (st, stw) {
            eprintln!("  LLVM stats: {st:?}\n  after the warm run: {stw:?}");
        }
    }
}

/// Debug helper: BENCH_DEBUG=frames prints the screen after that many
/// frames of bench.tap at speed 64 (Interpreter).
#[test]
#[ignore]
fn bench_screen() {
    let Some(n) = std::env::var("BENCH_DEBUG").ok().and_then(|s| s.parse::<u32>().ok()) else { return };
    let speed = std::env::var("BENCH_DEBUG_SPEED").ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(64);
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_cpu_speed(speed);
    m.load_file("bench.tap", &data("bench.tap")).unwrap();
    for f in 0..n {
        m.run_frame();
        if f % (n / 4).max(1) == 0 {
            eprintln!("frame {f}: pc {:04X}\n{}", m.cpu().pc, screen_text(&m).join("\n"));
        }
    }
    eprintln!("end: pc {:04X}\n{}", m.cpu().pc, screen_text(&m).join("\n"));
}
