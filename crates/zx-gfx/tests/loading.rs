//! U5.1: the loading-screen preview against the emulator. The tape that
//! `zx_gfx::loading::screen_tap` makes is loaded by the emulator's own ROM
//! and tape timing (headless, real speed, no fast loading): the screen
//! fills in the order the simulation says, takes the time it says, and
//! ends byte for byte equal to the SCREEN$.

use zx::{Machine, Model};
use zx_gfx::loading::{screen_tap, Loading, FRAME_T};

/// An original test picture: bitmap and attribute bytes no screen text
/// is likely to match (never 0, never 0x38).
fn picture() -> Vec<u8> {
    (0..6912usize)
        .map(|i| if i < 6144 { (((i * 37) ^ (i >> 5)) as u8) | 0x81 } else { 0x40 | (((i % 7) as u8 + 1) << 3) | (i % 5) as u8 })
        .collect()
}

#[test]
fn the_emulator_loads_the_screen_as_the_preview_shows() {
    let scr = picture();
    let mut m = Machine::new(Model::Spectrum48k);
    let mut o = m.options().clone();
    o.tape_fast_load = false;
    m.set_options(o);
    m.load_file("title.tap", &screen_tap("title", &scr)).expect("tap loads");
    let sim = Loading::new("title", &scr);
    let (mut first, mut last, mut prev) = (None, None, 0usize);
    let mut checked_mid = 0;
    for frame in 0..50 * 150u32 {
        m.run_frame();
        let mem: Vec<u8> = (0..6912u16).map(|i| m.peek(0x4000 + i)).collect();
        let n = mem.iter().zip(&scr).position(|(a, b)| a != b).unwrap_or(6912);
        assert!(n >= prev, "frame {frame}: loaded bytes went back from {prev} to {n}");
        if n > 0 && first.is_none() {
            first = Some((frame, n));
        }
        if n > 0 && n < 6900 {
            // In memory order: nothing past the byte being loaded is the
            // picture's yet (but for chance matches with the screen text).
            let ahead = mem[n + 1..].iter().zip(&scr[n + 1..]).filter(|(a, b)| a == b).count();
            assert!(ahead < 16, "frame {frame}: {ahead} bytes past {n} already loaded");
            checked_mid += 1;
        }
        prev = n;
        if n == 6912 {
            last = Some(frame);
            break;
        }
    }
    let (f0, n0) = first.expect("the screen started loading");
    let f1 = last.expect("the screen finished loading");
    assert!(checked_mid > 100, "only {checked_mid} frames mid-load");
    // The same time as the simulation, from the frame that saw the first
    // bytes to the frame that saw the last (within a frame either side).
    let sim_t = sim.byte_time(6911).unwrap() - sim.byte_time(n0 - 1).unwrap();
    let emu_t = (f1 - f0) as u64 * FRAME_T;
    let diff = emu_t.abs_diff(sim_t);
    assert!(diff <= 2 * FRAME_T, "emulator {emu_t} T, simulation {sim_t} T");
    eprintln!("loaded in {} frames (simulation {:.1} frames)", f1 - f0, sim_t as f64 / FRAME_T as f64);
}
