//! SAVE goes to the saved tape through the ROM trap (`tape_fast_save`),
//! whether loading uses the trap or the real signal: nothing records the
//! MIC output, so a real-time save would be lost.

use zx::{Machine, Model};

/// A 48K whose program saves the 3 bytes at $8000 as a data block (flag
/// $FF) through SA-BYTES, then loops at $800E.
fn machine(fast_load: bool, fast_save: bool) -> Machine {
    let mut m = Machine::new(Model::Spectrum48k);
    let mut o = m.options().clone();
    o.tape_fast_load = fast_load;
    o.tape_fast_save = fast_save;
    o.tape_sound = false;
    m.set_options(o);
    for _ in 0..100 {
        m.run_frame();
    }
    let code = [
        0xDD, 0x21, 0x00, 0x80, // LD IX,$8000
        0x11, 0x03, 0x00, // LD DE,3
        0x3E, 0xFF, // LD A,$FF
        0xCD, 0xC2, 0x04, // CALL SA-BYTES
        0x00, 0x00, // NOP NOP
        0x18, 0xFE, // JR $
    ];
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8100 + i as u16, *b);
    }
    for (i, b) in [1u8, 2, 3].iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    let c = m.cpu_mut();
    c.pc = 0x8100;
    c.sp = 0xFF00;
    m
}

#[test]
fn saves_reach_the_saved_tape_with_either_loading_path() {
    // The TAP block: length 5, flag, the bytes, parity (FF^1^2^3 = FF).
    let want = vec![5, 0, 0xFF, 1, 2, 3, 0xFF];
    for fast_load in [true, false] {
        let mut m = machine(fast_load, true);
        for _ in 0..3 {
            m.run_frame();
        }
        assert_eq!(m.cpu().pc, 0x810E, "fast_load {fast_load}: SA-BYTES returned at once");
        assert_eq!(m.take_saved_tape(), Some(want.clone()), "fast_load {fast_load}");
    }
}

#[test]
fn without_the_save_trap_the_rom_saves_in_real_time() {
    let mut m = machine(true, false);
    for _ in 0..50 {
        m.run_frame();
    }
    // A second of leader tone later the ROM is still saving.
    assert!((0x04C2..0x053F).contains(&m.cpu().pc), "in SA-BYTES, pc {:04X}", m.cpu().pc);
    assert_eq!(m.take_saved_tape(), None);
}
