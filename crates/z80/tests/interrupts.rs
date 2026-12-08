//! Interrupt, NMI, HALT, EI-delay and prefix sequencing (ported from the C
//! core's tests/int_tests.c and extended). Neither FUSE nor SingleStepTests
//! nor ZEXALL exercise these.

use z80::{Bus, Z80, flags};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cyc {
    Fetch(u16),
    Read(u16),
    Write(u16, u8),
    Internal(u16, u32),
    In(u16),
    Out(u16, u8),
    IntAck,
}

struct TBus {
    mem: Vec<u8>,
    t: u64,
    /// INT asserted while `int` is set and t >= `int_from`.
    int: bool,
    int_from: u64,
    /// Data bus byte during the acknowledge.
    data: u8,
    log: Vec<Cyc>,
    /// Clock values at which `int_line` was sampled.
    samples: Vec<u64>,
}

impl Bus for TBus {
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        self.log.push(Cyc::Fetch(addr));
        self.t += 4;
        self.mem[addr as usize]
    }
    fn read(&mut self, addr: u16) -> u8 {
        self.log.push(Cyc::Read(addr));
        self.t += 3;
        self.mem[addr as usize]
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.log.push(Cyc::Write(addr, value));
        self.t += 3;
        self.mem[addr as usize] = value;
    }
    fn internal(&mut self, addr: u16, n: u32) {
        self.log.push(Cyc::Internal(addr, n));
        self.t += n as u64;
    }
    fn input(&mut self, port: u16) -> u8 {
        self.log.push(Cyc::In(port));
        self.t += 4;
        0xFF
    }
    fn output(&mut self, port: u16, value: u8) {
        self.log.push(Cyc::Out(port, value));
        self.t += 4;
    }
    fn int_ack(&mut self) -> u8 {
        self.log.push(Cyc::IntAck);
        self.t += 7;
        self.data
    }
    fn int_line(&mut self) -> bool {
        self.samples.push(self.t);
        self.int && self.t >= self.int_from
    }
}

fn setup() -> (Z80, TBus) {
    let mut cpu = Z80::new();
    cpu.reset();
    cpu.sp = 0x8000;
    let bus = TBus {
        mem: vec![0; 0x10000],
        t: 0,
        int: false,
        int_from: 0,
        data: 0xFF,
        log: Vec::new(),
        samples: Vec::new(),
    };
    (cpu, bus)
}

/// One step; returns the T-states it took.
fn step(cpu: &mut Z80, bus: &mut TBus) -> u64 {
    let t = bus.t;
    cpu.step(bus);
    bus.t - t
}

fn stack_word(cpu: &Z80, bus: &TBus) -> u16 {
    u16::from_le_bytes([bus.mem[cpu.sp as usize], bus.mem[cpu.sp.wrapping_add(1) as usize]])
}

#[test]
fn im1_ei_delay_and_timing() {
    let (mut cpu, mut bus) = setup();
    bus.mem[0] = 0xFB; // EI
    cpu.im = 1;
    bus.int = true;
    assert_eq!(step(&mut cpu, &mut bus), 4); // EI
    assert_eq!(cpu.pc, 1);
    assert!(cpu.ei_pending && cpu.iff1 && cpu.iff2);
    assert_eq!(step(&mut cpu, &mut bus), 4); // NOP: INT held off by EI
    assert_eq!(cpu.pc, 2);
    bus.log.clear();
    assert_eq!(step(&mut cpu, &mut bus), 13);
    assert_eq!(bus.log, [Cyc::IntAck, Cyc::Write(0x7FFF, 0x00), Cyc::Write(0x7FFE, 0x02)]);
    assert_eq!((cpu.pc, cpu.sp, stack_word(&cpu, &bus)), (0x0038, 0x7FFE, 2));
    assert!(!cpu.iff1 && !cpu.iff2);
    assert_eq!(cpu.wz, 0x38);
    assert_eq!(cpu.r, 3); // EI, NOP, acknowledge
    assert_eq!(step(&mut cpu, &mut bus), 4); // IFF1 = 0: no INT
    assert_eq!(cpu.pc, 0x39);
}

#[test]
fn ei_ei_nop() {
    let (mut cpu, mut bus) = setup();
    bus.mem[0] = 0xFB;
    bus.mem[1] = 0xFB;
    cpu.im = 1;
    bus.int = true;
    step(&mut cpu, &mut bus);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 2);
    step(&mut cpu, &mut bus); // NOP
    assert_eq!(cpu.pc, 3);
    assert_eq!(step(&mut cpu, &mut bus), 13);
    assert_eq!(cpu.pc, 0x38);
}

#[test]
fn prefixed_ei_also_delays() {
    let (mut cpu, mut bus) = setup();
    bus.mem[0] = 0xDD;
    bus.mem[1] = 0xFB; // DD EI
    cpu.im = 1;
    bus.int = true;
    assert_eq!(step(&mut cpu, &mut bus), 8);
    assert!(cpu.ei_pending);
    assert_eq!(step(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.pc, 3);
    assert_eq!(step(&mut cpu, &mut bus), 13);
}

#[test]
fn int_line_sampled_at_instruction_end_only_when_enabled() {
    let (mut cpu, mut bus) = setup();
    bus.mem[0..4].copy_from_slice(&[0x01, 0x00, 0x00, 0x00]); // LD BC,0; NOP
    step(&mut cpu, &mut bus);
    assert!(bus.samples.is_empty(), "IFF1 = 0: INT is not looked at");
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.im = 1;
    step(&mut cpu, &mut bus); // NOP, sampled at its start = end of LD BC,nn
    assert_eq!(bus.samples, [10]);
    // asserted from T=16 on: the boundary at T=14 does not see it, T=18 does
    bus.int = true;
    bus.int_from = 16;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 5);
    assert_eq!(step(&mut cpu, &mut bus), 13);
    assert_eq!(stack_word(&cpu, &bus), 5);
    assert_eq!(bus.samples, [10, 14, 18]);
}

#[test]
fn im2_vector() {
    let (mut cpu, mut bus) = setup();
    cpu.im = 2;
    cpu.i = 0x80;
    cpu.iff1 = true;
    cpu.iff2 = true;
    bus.mem[0x80FF] = 0x34;
    bus.mem[0x8100] = 0x12;
    bus.int = true;
    bus.data = 0xFF; // odd vector bytes are used as they are
    assert_eq!(step(&mut cpu, &mut bus), 19);
    assert_eq!(
        bus.log,
        [Cyc::IntAck, Cyc::Write(0x7FFF, 0), Cyc::Write(0x7FFE, 0), Cyc::Read(0x80FF), Cyc::Read(0x8100)]
    );
    assert_eq!((cpu.pc, cpu.wz, stack_word(&cpu, &bus)), (0x1234, 0x1234, 0));
}

#[test]
fn im0_data_bus_opcode() {
    // RST 08h on the bus
    let (mut cpu, mut bus) = setup();
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.pc = 0x1234;
    bus.int = true;
    bus.data = 0xCF;
    assert_eq!(step(&mut cpu, &mut bus), 13);
    assert_eq!((cpu.pc, stack_word(&cpu, &bus)), (0x0008, 0x1234));
    // 0xFF (the unmodified Spectrum) is RST 38h
    let (mut cpu, mut bus) = setup();
    cpu.iff1 = true;
    bus.int = true;
    assert_eq!(step(&mut cpu, &mut bus), 13);
    assert_eq!(cpu.pc, 0x0038);
    // Any other single-byte opcode is executed as it is: NOP ...
    let (mut cpu, mut bus) = setup();
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.pc = 0x4000;
    bus.int = true;
    bus.data = 0x00;
    assert_eq!(step(&mut cpu, &mut bus), 7);
    assert_eq!((cpu.pc, cpu.sp, cpu.iff1, cpu.iff2), (0x4000, 0x8000, false, false));
    // ... or INC A
    let (mut cpu, mut bus) = setup();
    cpu.iff1 = true;
    cpu.set_a(0x41);
    bus.int = true;
    bus.data = 0x3C;
    step(&mut cpu, &mut bus);
    assert_eq!((cpu.a(), cpu.pc), (0x42, 0));
}

#[test]
fn nmi() {
    let (mut cpu, mut bus) = setup();
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.pc = 0x1234;
    bus.mem[0x66] = 0xED;
    bus.mem[0x67] = 0x45; // RETN
    cpu.nmi();
    assert_eq!(step(&mut cpu, &mut bus), 11);
    let ir = (cpu.i as u16) << 8 | cpu.r as u16;
    assert_eq!(
        bus.log,
        [Cyc::Fetch(0x1234), Cyc::Internal(ir, 1), Cyc::Write(0x7FFF, 0x12), Cyc::Write(0x7FFE, 0x34)]
    );
    assert_eq!((cpu.pc, cpu.wz, stack_word(&cpu, &bus)), (0x0066, 0x0066, 0x1234));
    assert!(!cpu.iff1 && cpu.iff2 && !cpu.nmi_pending);
    assert_eq!(cpu.r, 1);
    assert_eq!(step(&mut cpu, &mut bus), 14); // RETN
    assert_eq!(cpu.pc, 0x1234);
    assert!(cpu.iff1);
}

#[test]
fn nmi_right_after_ei_and_with_interrupts_disabled() {
    let (mut cpu, mut bus) = setup();
    bus.mem[0] = 0xFB;
    step(&mut cpu, &mut bus);
    cpu.nmi();
    assert_eq!(step(&mut cpu, &mut bus), 11);
    assert_eq!(cpu.pc, 0x66);
    assert!(!cpu.ei_pending);

    let (mut cpu, mut bus) = setup();
    cpu.nmi();
    assert_eq!(step(&mut cpu, &mut bus), 11);
    assert_eq!(cpu.pc, 0x66);
}

#[test]
fn nmi_has_priority_over_int() {
    let (mut cpu, mut bus) = setup();
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.im = 1;
    bus.int = true;
    cpu.nmi();
    assert_eq!(step(&mut cpu, &mut bus), 11);
    assert_eq!(cpu.pc, 0x66);
    assert!(!cpu.iff1 && cpu.iff2);
}

#[test]
fn halt_and_int() {
    let (mut cpu, mut bus) = setup();
    bus.mem[5] = 0x76;
    cpu.pc = 5;
    cpu.im = 1;
    cpu.iff1 = true;
    cpu.iff2 = true;
    assert_eq!(step(&mut cpu, &mut bus), 4);
    assert!(cpu.halted);
    assert_eq!(cpu.pc, 6, "PC moves past HALT");
    bus.log.clear();
    for _ in 0..10 {
        assert_eq!(step(&mut cpu, &mut bus), 4);
        assert_eq!(cpu.pc, 6);
    }
    assert!(bus.log.iter().all(|c| *c == Cyc::Fetch(6)), "NOP M1 cycles at HALT+1: {:?}", bus.log);
    assert_eq!(cpu.r, 11);
    bus.int = true;
    assert_eq!(step(&mut cpu, &mut bus), 13);
    assert!(!cpu.halted);
    assert_eq!((cpu.pc, stack_word(&cpu, &bus)), (0x38, 6));
}

#[test]
fn halt_ignores_int_when_disabled_and_nmi_wakes_it() {
    let (mut cpu, mut bus) = setup();
    bus.mem[0] = 0x76;
    bus.int = true;
    step(&mut cpu, &mut bus);
    for _ in 0..5 {
        assert_eq!(step(&mut cpu, &mut bus), 4);
        assert!(cpu.halted);
    }
    cpu.nmi();
    bus.log.clear();
    assert_eq!(step(&mut cpu, &mut bus), 11);
    assert!(!cpu.halted);
    assert_eq!(bus.log[0], Cyc::Fetch(1));
    assert_eq!((cpu.pc, stack_word(&cpu, &bus)), (0x66, 1));
}

#[test]
fn ei_halt_then_int() {
    let (mut cpu, mut bus) = setup();
    bus.mem[0] = 0xFB;
    bus.mem[1] = 0x76;
    cpu.im = 1;
    bus.int = true;
    step(&mut cpu, &mut bus); // EI
    step(&mut cpu, &mut bus); // HALT (INT blocked right after EI)
    assert!(cpu.halted);
    assert_eq!(step(&mut cpu, &mut bus), 13);
    assert_eq!(stack_word(&cpu, &bus), 2);
}

#[test]
fn ld_a_i_parity_bug() {
    for op in [0x57u8, 0x5F] {
        let (mut cpu, mut bus) = setup();
        bus.mem[0..4].copy_from_slice(&[0xED, op, 0xED, op]);
        cpu.im = 1;
        cpu.iff1 = true;
        cpu.iff2 = true;
        assert_eq!(step(&mut cpu, &mut bus), 9);
        assert!(cpu.f() & flags::P != 0 && cpu.ld_a_ir);
        step(&mut cpu, &mut bus);
        bus.int = true;
        assert_eq!(step(&mut cpu, &mut bus), 13);
        assert_eq!(cpu.f() & flags::P, 0, "INT right after LD A,I/R clears P/V");
        assert!(!cpu.ld_a_ir);
    }
    // NMI does not clear IFF2, so P/V stays as read
    let (mut cpu, mut bus) = setup();
    bus.mem[0..2].copy_from_slice(&[0xED, 0x57]);
    cpu.iff1 = true;
    cpu.iff2 = true;
    step(&mut cpu, &mut bus);
    cpu.nmi();
    step(&mut cpu, &mut bus);
    assert!(cpu.f() & flags::P != 0);
    // without an interrupt the latch is dropped after one instruction
    let (mut cpu, mut bus) = setup();
    bus.mem[0..2].copy_from_slice(&[0xED, 0x57]);
    cpu.im = 1;
    cpu.iff1 = true;
    cpu.iff2 = true;
    step(&mut cpu, &mut bus);
    step(&mut cpu, &mut bus); // NOP
    bus.int = true;
    step(&mut cpu, &mut bus);
    assert!(cpu.f() & flags::P != 0);
}

#[test]
fn prefix_chain_is_one_step() {
    for nmi in [false, true] {
        let (mut cpu, mut bus) = setup();
        for i in 0..10 {
            bus.mem[i] = if i & 1 == 1 { 0xFD } else { 0xDD };
        }
        bus.mem[10..13].copy_from_slice(&[0x21, 0x34, 0x12]); // LD IY,nn (last prefix wins)
        cpu.im = 1;
        cpu.iff1 = true;
        cpu.iff2 = true;
        bus.int = !nmi;
        bus.int_from = 8; // raised in the middle of the chain
        assert_eq!(step(&mut cpu, &mut bus), 10 * 4 + 10);
        assert_eq!((cpu.pc, cpu.iy, cpu.ix), (13, 0x1234, 0));
        assert_eq!(cpu.r, 11);
        if nmi {
            cpu.nmi();
            assert_eq!(step(&mut cpu, &mut bus), 11);
            assert_eq!(cpu.pc, 0x66);
        } else {
            assert_eq!(step(&mut cpu, &mut bus), 13);
            assert_eq!(cpu.pc, 0x38);
        }
        assert_eq!(stack_word(&cpu, &bus), 13);
    }
}

#[test]
fn prefix_then_ed_ignores_prefix() {
    let (mut cpu, mut bus) = setup();
    bus.mem[0..3].copy_from_slice(&[0xDD, 0xED, 0x44]); // DD NEG
    cpu.set_a(1);
    assert_eq!(step(&mut cpu, &mut bus), 12);
    assert_eq!((cpu.a(), cpu.pc, cpu.r), (0xFF, 3, 3));
}

#[test]
fn endless_prefix_chain_returns() {
    let (mut cpu, mut bus) = setup();
    bus.mem.fill(0xDD);
    cpu.im = 1;
    cpu.iff1 = true;
    bus.int = true;
    bus.int_from = 1; // asserted once the chain has started
    let t = step(&mut cpu, &mut bus);
    assert_eq!(t, 4 * 0x1_0000);
    assert!(cpu.ei_pending, "INT stays blocked after the cut-off");
    assert_eq!(step(&mut cpu, &mut bus), 4 * 0x1_0000);
}

#[test]
fn r_register() {
    let (mut cpu, mut bus) = setup();
    cpu.r = 0xFF;
    bus.mem[0..4].copy_from_slice(&[0xDD, 0xCB, 0x00, 0x06]); // RLC (IX+0): 2 M1 cycles
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.r, 0x81);
    let (mut cpu, mut bus) = setup();
    cpu.r = 0x7F;
    bus.mem[0..2].copy_from_slice(&[0xED, 0xB0]); // LDIR, 2 iterations: R counts both M1s each
    cpu.bc = 2;
    step(&mut cpu, &mut bus);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.r, 0x03);
    // LD R,A sets bit 7, LD A,R reads it back (after its own two M1 cycles)
    let (mut cpu, mut bus) = setup();
    bus.mem[0..4].copy_from_slice(&[0xED, 0x4F, 0xED, 0x5F]);
    cpu.set_a(0x80);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.r, 0x80);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a(), 0x82);
}

#[test]
fn block_instruction_interrupted() {
    // LDIR: an INT accepted between iterations returns to the LDIR itself.
    let (mut cpu, mut bus) = setup();
    bus.mem[0x2000..0x2002].copy_from_slice(&[0xED, 0xB0]);
    cpu.pc = 0x2000;
    cpu.hl = 0x9000;
    cpu.de = 0xA000;
    cpu.bc = 3;
    cpu.im = 1;
    cpu.iff1 = true;
    cpu.iff2 = true;
    assert_eq!(step(&mut cpu, &mut bus), 21);
    assert_eq!(cpu.pc, 0x2000);
    // repeat: X/Y from PC bits 13/11 (0x20: Y set), MEMPTR = PC + 1
    assert_eq!(cpu.f() & (flags::X | flags::Y), flags::Y);
    assert_eq!(cpu.wz, 0x2001);
    bus.int = true;
    assert_eq!(step(&mut cpu, &mut bus), 13);
    assert_eq!(stack_word(&cpu, &bus), 0x2000);
}

#[test]
fn scf_ccf_q() {
    // XOR A sets F (Q = F); SCF then takes X/Y from A only.
    let (mut cpu, mut bus) = setup();
    bus.mem[0..3].copy_from_slice(&[0xAF, 0x37, 0x37]);
    step(&mut cpu, &mut bus);
    cpu.set_a(0x00);
    cpu.set_f(cpu.f() | flags::X | flags::Y); // F changed behind the CPU's back
    step(&mut cpu, &mut bus);
    // ((Q ^ F) | A) & 0x28 with Q = 0x44 (from XOR A), F = 0x6C
    assert_eq!(cpu.f() & 0x28, 0x28);
    assert_eq!(cpu.q, cpu.f());
    // SCF after SCF: Q == F, so X/Y = A & 0x28 = 0
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.f() & 0x28, 0);
    // after an instruction that leaves F alone (NOP), X/Y = (F | A)
    let (mut cpu, mut bus) = setup();
    bus.mem[0..2].copy_from_slice(&[0x00, 0x3F]);
    cpu.af = 0x0028;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.q, 0);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.f() & 0x28, 0x28);
}

#[test]
fn reset() {
    let (mut cpu, _) = setup();
    cpu.pc = 0x1234;
    cpu.iff1 = true;
    cpu.iff2 = true;
    cpu.im = 2;
    cpu.halted = true;
    cpu.nmi_pending = true;
    cpu.bc = 0x5555;
    cpu.reset();
    assert_eq!((cpu.pc, cpu.im, cpu.af, cpu.sp, cpu.i, cpu.r, cpu.wz), (0, 0, 0xFFFF, 0xFFFF, 0, 0, 0));
    assert!(!cpu.iff1 && !cpu.iff2 && !cpu.halted && !cpu.nmi_pending);
    assert_eq!(cpu.bc, 0x5555);
}
