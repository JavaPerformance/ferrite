//! Native speed of the same cases tests/wasm.test.mjs measures in wasm, for
//! comparison: `cargo +stable run --release --example bench`.

use std::time::Instant;

use zx::{Machine, Model};

static HELLO: &[u8] = include_bytes!("../../../crates/zx/tests/data/hello.tap");
static BENCH: &[u8] = include_bytes!("../../../crates/zx/tests/data/bench.tap");

fn measure(label: &str, m: &mut Machine, frames: u32) {
    let mut audio = Vec::new();
    for _ in 0..50 {
        m.run_frame();
    }
    let t0 = Instant::now();
    for _ in 0..frames {
        m.run_frame();
        audio.clear();
        m.take_audio(&mut audio);
    }
    let s = t0.elapsed().as_secs_f64();
    let fps = frames as f64 / s;
    println!("{label}: {fps:.0} fps ({:.0}x real time, {:.3} ms/frame)", fps / 50.0, 1000.0 / fps);
}

fn main() {
    let mut m = Machine::new(Model::Spectrum48k);
    for _ in 0..200 {
        m.run_frame();
    }
    measure("48K BASIC idle", &mut m, 3000);

    let mut m = Machine::new(Model::Spectrum48k);
    m.load_file("bench.tap", BENCH).unwrap();
    for _ in 0..150 {
        m.run_frame();
    }
    measure("48K BASIC busy (bench.tap)", &mut m, 3000);
    m.set_frame_skip(true);
    measure("48K busy, picture skipped (fast-forward)", &mut m, 3000);
    m.set_frame_skip(false);
    m.set_cpu_speed(64);
    measure("48K busy, turbo x64", &mut m, 100);

    let mut m = Machine::new(Model::Spectrum128k);
    m.load_file("hello.tap", HELLO).unwrap();
    for _ in 0..400 {
        m.run_frame();
    }
    measure("128K (hello.tap running)", &mut m, 3000);
}
