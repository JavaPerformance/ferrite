//! Host tool: per-frame hash of the whole machine state (save_state) and of the
//! picture, for checking that a core change is exact (run against two versions of
//! the core and diff the output).
//!   cargo +stable run --release --target x86_64-unknown-linux-gnu --example statehash -- [128k] FRAMES [FILE]
use std::hash::{Hash, Hasher};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let model = if args.iter().any(|a| a == "128k") { zx::Model::Spectrum128k } else { zx::Model::Spectrum48k };
    let frames: usize = args.iter().find_map(|a| a.parse().ok()).unwrap_or(1000);
    let mut m = zx::Machine::new(model);
    if let Some(f) = args.iter().find(|a| a.contains('.')) {
        let data = std::fs::read(f).unwrap();
        m.load_file(f, &data).unwrap();
    }
    for i in 0..frames {
        // Some key activity so that programs do something.
        if i % 300 == 200 {
            m.key(zx::Key::Space, true);
        }
        if i % 300 == 210 {
            m.key(zx::Key::Space, false);
        }
        m.run_frame();
        let state = m.save_state();
        if std::env::var("DUMP").ok().and_then(|v| v.parse::<usize>().ok()) == Some(i) {
            std::fs::write("state.bin", &state).unwrap();
        }
        let mut h1 = std::collections::hash_map::DefaultHasher::new();
        state.hash(&mut h1);
        let mut h2 = std::collections::hash_map::DefaultHasher::new();
        m.framebuffer().hash(&mut h2);
        let c = m.cpu();
        println!("{i} state {:016x} picture {:016x} t {} pc {:04x} r {:02x} sp {:04x} af {:04x} halted {}", h1.finish(), h2.finish(), m.frame_tstate(), c.pc, c.r, c.sp, c.af, c.halted);
    }
}
