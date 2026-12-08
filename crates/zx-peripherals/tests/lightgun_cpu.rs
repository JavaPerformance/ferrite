//! A light gun read by Z80 code the way the beam guns' games do: wait for
//! the frame interrupt, then count loop iterations until the light comes
//! on. Needs no ROM beyond the 48K one in the repository.

mod common;

use common::*;
use zx_peripherals::lightgun::{BeamTiming, LightGun, LightGunKind};

/// HALT; count 43-T loop iterations polling port 0x1F bit 4; store the
/// count at 0x9000; repeat.
const PROGRAM: [u8; 25] = [
    0xF3, // 8000 DI
    0x31, 0x00, 0xFF, // LD SP,0xFF00
    0xED, 0x56, // IM 1
    0xFB, // EI
    0x76, // 8007 loop: HALT
    0x21, 0x00, 0x00, // LD HL,0
    0xDB, 0x1F, // 800B poll: IN A,(0x1F)
    0xE6, 0x10, // AND 0x10
    0x20, 0x03, // JR NZ,found
    0x23, // INC HL
    0x18, 0xF7, // JR poll
    0x22, 0x00, 0x90, // 8014 found: LD (0x9000),HL
    0x18, 0xEE, // JR loop
];

fn run(kind: LightGunKind, aim: (i32, i32)) -> Option<u32> {
    let mut s = Spectrum::new(None, None);
    s.bus.mem[0x0038] = 0xFB; // EI
    s.bus.mem[0x0039] = 0xC9; // RET
    s.bus.mem[0x8000..0x8000 + PROGRAM.len()].copy_from_slice(&PROGRAM);
    s.bus.mem[0x9000] = 0xFF;
    s.bus.mem[0x9001] = 0xFF;
    // Black paper everywhere, a white 8x8 block at character (10, 5) and
    // another at (20, 15): framebuffer x 128..136, y 88..96 and x 208..216,
    // y 168..176.
    s.bus.mem[0x4000..0x5800].fill(0);
    s.bus.mem[0x5800..0x5B00].fill(0x00);
    s.bus.mem[0x5800 + 5 * 32 + 10] = 0x38;
    s.bus.mem[0x5800 + 15 * 32 + 20] = 0x38;
    s.bus.border = 0;
    let mut gun = LightGun::new(kind, BeamTiming::ZX48);
    gun.set_aim(aim.0, aim.1, false);
    s.bus.gun = Some(gun);
    s.cpu.pc = 0x8000;
    s.run_frames(5);
    let n = s.peek16(0x9000);
    (n != 0xFFFF).then_some(n as u32)
}

#[test]
fn beam_gun_position_from_a_polling_loop() {
    let tm = BeamTiming::ZX48;
    for (aim, top_left) in [((131, 91), (129, 90)), ((211, 170), (209, 169))] {
        let n = run(LightGunKind::DefenderKempston, aim).expect("light seen");
        // The first IN samples 77 T into the frame (interrupt acceptance,
        // EI, RET, LD HL,0 and the IN itself, from a HALT), then one sample
        // every 43 T.
        let t = 77 + 43 * n;
        let first = tm.pixel_t(top_left.0, top_left.1);
        assert!(t >= first && t < first + 43 + 4, "aim {aim:?}: seen at {t}, spot starts at {first}");
        let (_, line) = tm.beam(t);
        eprintln!("aim {aim:?}: loop count {n}, T {t}, line {line}");
        assert_eq!(line, top_left.1 as i64);
    }
    // Aimed at black paper: never lit.
    assert_eq!(run(LightGunKind::DefenderKempston, (60, 60)), None);
}
