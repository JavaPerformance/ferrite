//! Host: struct size and run_frame speed (use the system toolchain: cargo +stable run
//! --release --target x86_64-unknown-linux-gnu --example hostbench -- [128k] [FILE]).
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let model = if args.iter().any(|a| a == "128k") { zx::Model::Spectrum128k } else { zx::Model::Spectrum48k };
    let mut m = Box::new(zx::Machine::new(model));
    println!("size_of Machine = {}", std::mem::size_of::<zx::Machine>());
    if let Some(f) = args.iter().skip(1).find(|a| a.contains('.')) {
        let data = std::fs::read(f).unwrap();
        println!("{:?}", m.load_file(f, &data));
    }
    for _ in 0..300 {
        m.run_frame();
    }
    let n = 3000;
    let t = Instant::now();
    for _ in 0..n {
        m.run_frame();
    }
    let dt = t.elapsed().as_secs_f64();
    println!("{:?}: {:.1} us/frame", model, dt * 1e6 / n as f64);
    let mut audio = Vec::new();
    m.take_audio(&mut audio);
    println!("audio samples pending {}", audio.len());
}
