//! The TR-DOS ROM paging rule, on its own and on the Z80 core.

mod common;

use common::machine::Machine;
use zx_beta::{Beta128, PortDecoding};

fn beta() -> Beta128 {
    Beta128::new(vec![0xC9; 0x4000], 3_500_000)
}

#[test]
fn m1_rule() {
    let mut b = beta();
    assert!(!b.active());
    // 3Dxx with the 128 editor ROM selected: nothing.
    assert!(!b.m1(0x3D00, false));
    // 3Cxx / 3Exx with the 48 ROM: nothing.
    assert!(!b.m1(0x3CFF, true));
    assert!(!b.m1(0x3E00, true));
    assert!(!b.m1(0x0000, true));
    // Any address 3D00-3DFF with the 48 ROM: paged in for this fetch.
    assert!(b.m1(0x3DFF, true));
    assert!(b.active());
    // Stays in for every fetch below 0x4000, whatever ROM 7FFD selects.
    for pc in [0x0000u16, 0x0038, 0x2A53, 0x3CFF, 0x3E00, 0x3FFF] {
        assert!(b.m1(pc, false));
        assert!(b.m1(pc, true));
    }
    // Out at the first fetch from RAM.
    assert!(!b.m1(0x4000, true));
    assert!(!b.active());
    assert!(!b.m1(0x0000, true));
    assert!(b.m1(0x3D00, true));
    assert!(!b.m1(0xFFFF, true));
    // Magic button and snapshots.
    b.magic();
    assert!(b.active());
    b.set_active(false);
    assert!(!b.active());
}

#[test]
fn reset_and_autoboot() {
    let mut b = beta();
    b.m1(0x3D00, true);
    b.reset();
    assert!(!b.active());
    b.set_autoboot(true);
    b.reset();
    assert!(b.active(), "auto-boot: TR-DOS paged in by reset");
}

#[test]
fn ports_only_while_paged_in() {
    let mut b = beta();
    for p in [0x1Fu16, 0x3F, 0x5F, 0x7F, 0xFF] {
        assert_eq!(b.port_read(p, 100), None);
        assert!(!b.port_write(p, 0, 100));
    }
    b.m1(0x3D00, true);
    for p in [0x1Fu16, 0x3F, 0x5F, 0x7F, 0xFF, 0x801F, 0xFFFF] {
        assert!(b.port_read(p, 200).is_some(), "{p:#06x}");
    }
    // Not ours: the ULA, 7FFD, the AY ports.
    for p in [0x00FEu16, 0x7FFD, 0xFFFD, 0xBFFD, 0x001E, 0x001D] {
        assert_eq!(b.port_read(p, 300), None, "{p:#06x}");
        assert!(!b.port_write(p, 0, 300));
    }
    // Register writes are ignored while the system register holds the
    // WD1793 in master reset (as after power-on).
    b.port_write(0x3F, 0x42, 400);
    assert_eq!(b.port_read(0x3F, 410), Some(0));
    // Out of reset (the RESTORE it runs takes a few µs at track 0).
    b.port_write(0xFF, 0x3C, 500);
    b.port_write(0x3F, 0x42, 1000);
    // The Beta 128 decodes only A0, A1, A5-A7: 0x3B is the track register.
    assert_eq!(b.port_read(0x3B, 1010), Some(0x42));
    assert_eq!(b.port_read(0x23, 1020), Some(0x42), "A5 = 1, A6 = 0");
    // Full decoding: only the five ports.
    b.set_port_decoding(PortDecoding::Full);
    assert_eq!(b.port_read(0x3B, 1030), None);
    assert_eq!(b.port_read(0x3F, 1040), Some(0x42));
    // Port FF: INTRQ bit 7 (from the RESTORE), DRQ bit 6, the rest open bus.
    assert_eq!(b.port_read(0xFF, 1050), Some(0xBF));
}

/// A fake TR-DOS ROM: 3D2F `RET` (the trick programs use to reach TR-DOS
/// I/O routines), 2A53 `OUT (C),A : RET`, 2A60 `IN A,(C) : RET`.
fn fake_trdos() -> Vec<u8> {
    let mut r = vec![0x00; 0x4000];
    r[0x3D2F] = 0xC9;
    r[0x2A53..0x2A56].copy_from_slice(&[0xED, 0x79, 0xC9]);
    r[0x2A60..0x2A63].copy_from_slice(&[0xED, 0x78, 0xC9]);
    r
}

/// A fake 48 ROM whose 3Dxx area is not code: HALT everywhere.
fn fake_basic() -> Vec<u8> {
    vec![0x76; 0x4000]
}

fn load(m: &mut Machine, at: u16, code: &[u8]) {
    for (i, &b) in code.iter().enumerate() {
        m.bus.poke(at + i as u16, b);
    }
    m.cpu.pc = at;
    m.cpu.sp = 0xFF00;
}

#[test]
fn out_through_3d2f_on_the_z80() {
    let mut m = Machine::new(fake_basic(), fake_basic(), fake_trdos(), true);
    // LD BC,00FF; LD A,3C; LD HL,8020; PUSH HL; LD HL,2A53; PUSH HL;
    // JP 3D2F; ... 8020: LD BC,00FF; LD HL,8040; PUSH HL; LD HL,2A60;
    // PUSH HL; JP 3D2F; 8040: LD (9000),A; HALT
    let code = [
        0x01, 0xFF, 0x00, 0x3E, 0x3C, 0x21, 0x20, 0x80, 0xE5, 0x21, 0x53, 0x2A, 0xE5, 0xC3, 0x2F,
        0x3D,
    ];
    load(&mut m, 0x8000, &code);
    let code2 = [
        0x01, 0xFF, 0x00, 0x21, 0x40, 0x80, 0xE5, 0x21, 0x60, 0x2A, 0xE5, 0xC3, 0x2F, 0x3D,
    ];
    for (i, &b) in code2.iter().enumerate() {
        m.bus.poke(0x8020 + i as u16, b);
    }
    for (i, &b) in [0x32u8, 0x00, 0x90, 0x76].iter().enumerate() {
        m.bus.poke(0x8040 + i as u16, b);
    }
    assert!(m.run_until_pc(0x8040, 100_000));
    // Back at 8040 but not yet fetched from there: still paged in.
    assert!(m.bus.beta.active());
    assert!(m.run_until_pc(0x8043, 100));
    // The OUT executed in TR-DOS reached the system register (leaving
    // master reset, so the WD1793 ran its RESTORE)...
    assert_eq!(m.bus.beta_writes, vec![(0x00FF, 0x3C)]);
    assert_eq!(m.bus.beta.registers().system, 0x3C);
    // ...the IN read the status lines: INTRQ from that RESTORE...
    assert_eq!(m.bus.peek(0x9000), 0xBF);
    // ...and TR-DOS is paged out again by the fetch from RAM.
    assert!(!m.bus.beta.active());
    // RET at 3D2F, ED 79 (two M1 cycles), RET; RET, ED 78, RET.
    assert_eq!(m.bus.dos_fetches, 8);
}

#[test]
fn opcode_at_3dxx_comes_from_trdos_but_data_reads_do_not_page() {
    let mut m = Machine::new(fake_basic(), fake_basic(), fake_trdos(), true);
    // LD A,(3D2F) reads the 48 ROM (no M1): HALT opcode 76.
    load(&mut m, 0x8000, &[0x3A, 0x2F, 0x3D, 0x32, 0x00, 0x90, 0x76]);
    assert!(m.run_until_pc(0x8006, 10_000));
    assert_eq!(m.bus.peek(0x9000), 0x76);
    assert!(!m.bus.beta.active());
    assert_eq!(m.bus.dos_fetches, 0);
    // CALL 3D2F: the RET there comes from TR-DOS, so we come back.
    load(&mut m, 0x8000, &[0xCD, 0x2F, 0x3D, 0x76]);
    assert!(m.run_until_pc(0x8003, 10_000), "returned from 3D2F");
    assert!(m.bus.beta.active(), "until the next fetch from RAM");
    m.cpu.step(&mut m.bus);
    assert!(!m.bus.beta.active());
}

#[test]
fn no_paging_with_the_128_rom_selected() {
    // 128K: 7FFD bit 4 = 0 selects the editor ROM, whose 3D2F is HALT here.
    let mut m = Machine::new(fake_basic(), fake_basic(), fake_trdos(), false);
    m.bus.p7ffd = 0x00;
    load(&mut m, 0x8000, &[0xCD, 0x2F, 0x3D, 0x76]);
    assert!(!m.run_until_pc(0x8003, 10_000));
    assert_eq!(m.cpu.pc, 0x3D30, "halted in the 128 ROM");
    assert!(m.cpu.halted);
    assert!(!m.bus.beta.active());
    // With ROM 1 (48 BASIC) it works.
    m.bus.p7ffd = 0x10;
    m.cpu.halted = false;
    load(&mut m, 0x8000, &[0xCD, 0x2F, 0x3D, 0x76]);
    assert!(m.run_until_pc(0x8003, 10_000));
}

#[test]
fn trdos_stays_paged_while_7ffd_changes() {
    // In TR-DOS, select the 128 ROM through 7FFD and keep running in
    // TR-DOS: the opcodes still come from TR-DOS until a fetch from RAM.
    let mut rom = fake_trdos();
    // 3D00: LD BC,7FFD; LD A,0; OUT (C),A; NOP; JP 8010
    rom[0x3D00..0x3D0B].copy_from_slice(&[
        0x01, 0xFD, 0x7F, 0x3E, 0x00, 0xED, 0x79, 0x00, 0xC3, 0x10, 0x80,
    ]);
    let mut m = Machine::new(fake_basic(), fake_basic(), rom, false);
    m.bus.p7ffd = 0x10;
    load(&mut m, 0x8000, &[0xC3, 0x00, 0x3D]);
    m.bus.poke(0x8010, 0x76);
    assert!(m.run_until_pc(0x8010, 10_000));
    assert_eq!(m.bus.p7ffd, 0x00);
    assert_eq!(
        m.bus.dos_fetches, 6,
        "LD, LD, ED, 79, NOP, JP all from TR-DOS"
    );
    m.cpu.step(&mut m.bus);
    assert!(!m.bus.beta.active());
}
