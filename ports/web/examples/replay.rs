//! Native reference run for the wasm tests (tests/wasm.test.mjs).
//!
//! Replays a script of machine operations on `zx::Machine` (natively, not
//! through the wasm wrapper) and writes what the wasm run is compared with:
//! for every `dump` line, the raw framebuffer (little-endian u32 pixels)
//! and the sound produced so far.
//!
//! ```text
//! cargo +stable run --release --example replay -- SCRIPT OUTDIR
//! ```
//!
//! Script lines (one operation each, `#` comments):
//!
//! ```text
//! model 48k              power on a new machine
//! rate 48000             sound sample rate
//! frames 200             run frames (sound is collected)
//! key 25 1               Spectrum key (matrix index) down (1) / up (0)
//! load hello.tap PATH    open a file
//! option tape_fast_load 0
//! speed 8                CPU speed multiplier
//! save_state             keep the state in memory
//! load_state             go back to it
//! dump NAME              write OUTDIR/NAME.fb and OUTDIR/NAME.audio (f32)
//! ```

use std::io::Write;

use zx::{Key, Machine, Model};

#[rustfmt::skip]
const KEYS: [Key; 40] = [
    Key::Caps, Key::Z, Key::X, Key::C, Key::V,
    Key::A, Key::S, Key::D, Key::F, Key::G,
    Key::Q, Key::W, Key::E, Key::R, Key::T,
    Key::N1, Key::N2, Key::N3, Key::N4, Key::N5,
    Key::N0, Key::N9, Key::N8, Key::N7, Key::N6,
    Key::P, Key::O, Key::I, Key::U, Key::Y,
    Key::Enter, Key::L, Key::K, Key::J, Key::H,
    Key::Space, Key::Sym, Key::M, Key::N, Key::B,
];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: replay SCRIPT OUTDIR");
        std::process::exit(2);
    }
    let script = std::fs::read_to_string(&args[1]).expect("read script");
    let out = std::path::PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).expect("create output directory");

    let mut m = Machine::new(Model::Spectrum48k);
    let mut audio: Vec<f32> = Vec::new();
    let mut state: Option<Vec<u8>> = None;
    for (n, line) in script.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let w: Vec<&str> = line.split_whitespace().collect();
        let bad = || -> ! { panic!("line {}: {line}", n + 1) };
        match w[0] {
            "model" => {
                m = Machine::new(Model::from_id(w[1]).unwrap_or_else(|| bad()));
                audio.clear();
            }
            "rate" => m.set_sample_rate(w[1].parse().unwrap_or_else(|_| bad())),
            "frames" => {
                let k: u32 = w[1].parse().unwrap_or_else(|_| bad());
                for _ in 0..k {
                    m.run_frame();
                    m.take_audio(&mut audio);
                }
            }
            "key" => {
                let i: usize = w[1].parse().unwrap_or_else(|_| bad());
                m.key(KEYS[i], w[2] == "1");
            }
            "load" => {
                let data = std::fs::read(w[2]).expect("read file");
                m.load_file(w[1], &data).expect("load_file");
            }
            "option" => {
                let mut o = m.options().clone();
                let on = w[2] != "0";
                match w[1] {
                    "tape_fast_load" => o.tape_fast_load = on,
                    "tape_accelerate" => o.tape_accelerate = on,
                    "tape_sound" => o.tape_sound = on,
                    _ => bad(),
                }
                m.set_options(o);
            }
            "speed" => m.set_cpu_speed(w[1].parse().unwrap_or_else(|_| bad())),
            "save_state" => state = Some(m.save_state()),
            "load_state" => m.load_state(state.as_ref().expect("no state saved")).expect("load_state"),
            "dump" => {
                let fb: Vec<u8> = m.framebuffer().iter().flat_map(|p| p.to_le_bytes()).collect();
                std::fs::write(out.join(format!("{}.fb", w[1])), fb).expect("write framebuffer");
                let mut f = std::fs::File::create(out.join(format!("{}.audio", w[1]))).expect("create audio");
                for s in &audio {
                    f.write_all(&s.to_le_bytes()).expect("write audio");
                }
            }
            _ => bad(),
        }
    }
}
