//! `.slt` files: a `.z80` snapshot of a multi-load game with its levels
//! after it. The game asks for a level with ED FB (A = level, HL = where).

use zx::{Machine, Model, SnapshotFormat};

/// A 48K snapshot whose program asks for level 5 at $9000 and level 6
/// (not in the file) at $A000, then loops at $800E.
fn snapshot() -> Vec<u8> {
    let mut m = Machine::new(Model::Spectrum48k);
    for _ in 0..100 {
        m.run_frame();
    }
    let code = [
        0x21, 0x00, 0x90, // LD HL,$9000
        0x3E, 0x05, // LD A,5
        0xED, 0xFB, // level request
        0x21, 0x00, 0xA0, // LD HL,$A000
        0x3E, 0x06, // LD A,6
        0xED, 0xFB, // level request
        0x18, 0xFE, // JR $
    ];
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    for a in 0x9000u16..0x9200 {
        m.poke(a, 0);
    }
    for a in 0xA000u16..0xA200 {
        m.poke(a, 0x11);
    }
    let c = m.cpu_mut();
    c.pc = 0x8000;
    c.sp = 0xFF00;
    c.iff1 = false;
    c.iff2 = false;
    m.save_snapshot(SnapshotFormat::Z80).unwrap()
}

/// Level 5: 200 x $AA, then 0..100.
fn level5() -> Vec<u8> {
    let mut v = vec![0xAA; 200];
    v.extend(0..100u8);
    v
}

fn slt(z80: &[u8]) -> Vec<u8> {
    // Level 5 compressed as a .z80 page is (ED ED count byte), and a
    // loading screen entry (type 3), which is not a level.
    let mut l5 = vec![0xED, 0xED, 200, 0xAA];
    l5.extend(0..100u8);
    let screen = vec![0x42; 16];
    let mut d = z80.to_vec();
    d.extend_from_slice(b"\0\0\0SLT");
    for (kind, level, len) in [(1u16, 5u16, l5.len() as u32), (3, 0, screen.len() as u32), (0, 0, 0)] {
        d.extend_from_slice(&kind.to_le_bytes());
        d.extend_from_slice(&level.to_le_bytes());
        d.extend_from_slice(&len.to_le_bytes());
    }
    d.extend_from_slice(&l5);
    d.extend_from_slice(&screen);
    d
}

fn run(name: &str, data: &[u8], speed: u32) -> Machine {
    let mut m = Machine::new(Model::Spectrum48k);
    let info = m.load_file(name, data).unwrap();
    if name.ends_with(".slt") {
        assert_eq!(info.message.as_deref(), Some("1 level attached (.slt)"));
    }
    m.set_cpu_speed(speed);
    for _ in 0..3 {
        m.run_frame();
    }
    assert_eq!(m.cpu().pc, 0x800E, "{name} at {speed}x: the program ran to its loop");
    m
}

#[test]
fn levels_arrive_where_the_game_asks() {
    let d = slt(&snapshot());
    // The same file under either name (an .slt is a .z80 with more after
    // it), at normal speed and in turbo.
    for (name, speed) in [("game.slt", 1), ("game.z80", 1), ("game.slt", 8)] {
        let m = run(name, &d, speed);
        let got: Vec<u8> = (0..300u16).map(|i| m.peek(0x9000 + i)).collect();
        assert_eq!(got, level5(), "{name} at {speed}x: level 5 at $9000");
        assert_eq!(m.peek(0x912C), 0, "{name}: nothing past the level");
        assert!((0xA000u16..0xA200).all(|a| m.peek(a) == 0x11), "{name}: level 6 is not in the file: nothing written");
    }
}

#[test]
fn without_levels_ed_fb_does_nothing() {
    // The plain snapshot: ED FB is an instruction that does nothing.
    let z80 = snapshot();
    let m = run("game.z80", &z80, 1);
    assert!((0x9000u16..0x9200).all(|a| m.peek(a) == 0));
    // Loading something else drops the levels of an .slt loaded before.
    let mut m = Machine::new(Model::Spectrum48k);
    m.load_file("game.slt", &slt(&z80)).unwrap();
    m.load_file("game.z80", &z80).unwrap();
    for _ in 0..3 {
        m.run_frame();
    }
    assert!((0x9000u16..0x9200).all(|a| m.peek(a) == 0), "levels dropped with the next file");
}
