//! Benchmarks: emulated ROM time at normal speed vs native wall time.
//! Run with `cargo test -p zx-basic --release --test bench -- --ignored --nocapture`.
mod common;
use common::*;
use std::time::{Duration, Instant};

const PROGRAMS: &[(&str, &str)] = &[
    ("nested loops", "10 FOR i=1 TO 200: FOR j=1 TO 200: NEXT j: NEXT i: PRINT i;j"),
    (
        "arithmetic",
        "10 LET s=0: FOR i=1 TO 3000: LET s=s+i*i/3-INT (i/7): NEXT i: PRINT s",
    ),
    ("SIN/SQR maths", "10 LET s=0: FOR i=1 TO 1000: LET s=s+SIN i*COS i+SQR i: NEXT i: PRINT s"),
    (
        "prime sieve",
        "10 LET n=3000: DIM f(n): LET c=0\n\
         20 FOR i=2 TO n: IF f(i) THEN GO TO 50\n\
         30 LET c=c+1: FOR j=i*i TO n STEP i: LET f(j)=1: NEXT j\n\
         50 NEXT i: PRINT c",
    ),
    (
        "Mandelbrot (PLOT)",
        "10 FOR y=0 TO 43: FOR x=0 TO 63\n\
         20 LET cr=x/24-2: LET ci=y/22-1: LET zr=0: LET zi=0: LET n=0\n\
         30 LET t=zr*zr-zi*zi+cr: LET zi=2*zr*zi+ci: LET zr=t: LET n=n+1\n\
         40 IF n<16 AND zr*zr+zi*zi<4 THEN GO TO 30\n\
         50 IF n=16 THEN PLOT x+96,y+66\n\
         60 NEXT x: NEXT y",
    ),
    (
        "strings",
        "10 LET a$=\"\": FOR i=1 TO 255: LET a$=a$+CHR$ (65+i-26*INT (i/26)): NEXT i\n\
         20 LET n=0: FOR i=1 TO 255: LET b$=a$(i TO ): IF b$(1)=\"A\" THEN LET n=n+1\n\
         30 NEXT i: PRINT n;LEN a$",
    ),
    ("PRINT + scroll", "10 FOR i=1 TO 300: PRINT i,i*i: NEXT i"),
];

/// Frames the ROM takes from RUN to the report, at normal speed.
fn rom_frames(bytes: &[u8]) -> (u64, Vec<u8>) {
    let mut m = start(bytes);
    m.set_breakpoints(&[MAIN_4, SCROLL_PROMPT]);
    let mut frames = 0u64;
    loop {
        let st = m.run_frame();
        if st.breakpoint {
            let pc = m.cpu().pc;
            if pc == SCROLL_PROMPT {
                let b = m.cpu().b();
                m.poke(23692, 0x18u8.wrapping_sub(b));
                m.cpu_mut().pc = SCROLL_DO;
                m.step_instruction();
                continue;
            }
            break;
        }
        frames += 1;
    }
    m.set_breakpoints(&[]);
    for _ in 0..3 {
        m.run_frame();
    }
    (frames, m.save_screen())
}

fn native_time(bytes: &[u8], exact: bool) -> (Duration, Duration, Vec<u8>) {
    let mut m = start(bytes);
    let t0 = Instant::now();
    let mut p = zx_basic::compile_from_machine_with(&m, zx_basic::Options { exact_arithmetic: exact }).unwrap();
    let compile = t0.elapsed();
    m.set_cpu_held(true);
    let mut run = Duration::ZERO;
    loop {
        let t = Instant::now();
        let st = p.run(&mut m, Duration::from_secs(10));
        run += t.elapsed();
        if let zx_basic::RunState::Finished(_) = st {
            break;
        }
        m.run_frame();
    }
    m.run_frame();
    (compile, run, m.save_screen())
}

#[test]
#[ignore]
fn benchmarks() {
    let hz = zx::Model::Spectrum48k.frame_hz();
    println!(
        "{:<20} {:>10} {:>12} {:>10} {:>10} {:>12} {:>10}",
        "program", "ROM (s)", "native", "speedup", "compile", "exact", "speedup"
    );
    for (name, src) in PROGRAMS {
        let bytes = zx_basic::tokenize_listing(src).unwrap();
        let (frames, rom_screen) = rom_frames(&bytes);
        let rom_s = frames as f64 / hz;
        let (compile, run, screen) = native_time(&bytes, false);
        let (_, run_x, screen_x) = native_time(&bytes, true);
        let same = if screen == rom_screen { "" } else { " (fast: output differs)" };
        let same_x = if screen_x == rom_screen { "" } else { " (exact: output differs)" };
        println!(
            "{:<20} {:>10.1} {:>10.3}ms {:>10.0}x {:>8.1}ms {:>10.3}ms {:>9.0}x{}{}",
            name,
            rom_s,
            run.as_secs_f64() * 1e3,
            rom_s / run.as_secs_f64(),
            compile.as_secs_f64() * 1e3,
            run_x.as_secs_f64() * 1e3,
            rom_s / run_x.as_secs_f64(),
            same,
            same_x
        );
    }
}
