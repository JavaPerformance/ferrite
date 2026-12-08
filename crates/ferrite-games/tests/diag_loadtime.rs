//! Temporary measurement (removed when done): host time from inserting the
//! tape to the program's first frame, with the ROM trap and with the real
//! signal (edge acceleration on), as the studio loads (frame skip, no
//! sound). Also whether both reach the program with the same RAM.
use std::time::Instant;

use ferrite_games::{rooms, showcase, swarm};
use zx::{Machine, Model, Options};

fn time(model: Model, name: &str, tape: &[u8], at: u16, fast: bool) -> (f64, u64, Vec<u8>, u32) {
    let mut best = f64::MAX;
    let mut out = (0, Vec::new(), 0);
    for _ in 0..3 {
        let t0 = Instant::now();
        let mut m = Machine::new(model);
        m.set_frame_skip(true);
        m.set_options(Options { tape_fast_load: fast, tape_sound: false, ..Default::default() });
        m.load_file(name, tape).unwrap();
        m.set_breakpoints(&[at]);
        let mut f = 0u64;
        while f < 100_000 {
            f += 1;
            if m.run_frame().breakpoint {
                break;
            }
        }
        let dt = t0.elapsed().as_secs_f64();
        assert_eq!(m.cpu().pc, at, "{model:?} {name} fast {fast}: never got there");
        best = best.min(dt);
        out = (f, (0x4000u32..0x10000).map(|a| m.peek(a as u16)).collect(), m.frame_tstate());
    }
    (best, out.0, out.1, out.2)
}

#[test]
#[ignore]
fn load_times() {
    let mut cases: Vec<(String, Vec<u8>, u16)> = Vec::new();
    let sh = showcase::project();
    let shb = sh.build(&sh.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output;
    let title = shb.symbols.iter().find(|(n, _)| n.as_str() == "title_scene.loop").map(|(_, a)| *a as u16).unwrap();
    let mut near: Vec<_> = shb.symbols.iter().filter(|(_, a)| (0xB000..=0xB050).contains(a)).collect();
    near.sort_by_key(|(_, a)| *a);
    eprintln!("SYMS near B050: {:?}", &near[near.len().saturating_sub(6)..]);
    for f in ["glimmerwood.tap", "glimmerwood.tzx"] {
        let data = std::fs::read(ferrite_games::games_dir().join("showcase").join(f)).unwrap();
        cases.push((f.to_string(), data, title));
    }
    for (p, f) in [(swarm::project(), "swarm.tap"), (rooms::project(), "rooms.tap")] {
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e:?}")).output;
        let main = b.symbols.iter().find(|(n, _)| n.as_str() == "_main").map(|(_, a)| *a as u16).unwrap();
        cases.push((f.to_string(), b.file(f).unwrap().to_vec(), main));
    }
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        for (name, data, at) in &cases {
            let (tt, tf, tram, tph) = time(model, name, data, *at, true);
            let (rt, rf, rram, rph) = time(model, name, data, *at, false);
            let diff = tram.iter().zip(&rram).filter(|(a, b)| a != b).count();
            for (k, (a, b)) in tram.iter().zip(&rram).enumerate() {
                if a != b {
                    eprintln!("  {name}: {:04X} trap {a:02X} exact {b:02X}", 0x4000 + k);
                }
            }
            eprintln!(
                "LOADTIME {model:?} {name}: trap {:.3} s ({tf} frames, T {tph}); exact {:.3} s ({rf} frames, T {rph}); RAM differs in {diff} bytes",
                tt, rt
            );
        }
    }
}
