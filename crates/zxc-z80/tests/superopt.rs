//! The peephole optimiser's rewrite rules that replace one instruction
//! sequence by a cheaper one (M7, "superoptimised peepholes"), proved by
//! running both sequences on the Z80 core for every value of the
//! registers they read (and a spread of incoming A and flags): the same
//! registers and flags afterwards, undocumented flag bits included.

mod common;

use common::Flat;
use z80::Z80;

// (A and the flags are overwritten by both sequences: a spread is enough.)
const AS: [u8; 2] = [0x00, 0xFF];
const FS: [u8; 2] = [0x00, 0xFF];

/// Registers after running `code` from `regs` (af, bc, de, hl).
fn run(code: &[u8], regs: [u16; 4]) -> [u16; 4] {
    thread_local!(static BUS: std::cell::RefCell<Flat> = std::cell::RefCell::new(Flat { mem: vec![0; 65536], t: 0 }));
    BUS.with(|b| run_on(&mut b.borrow_mut(), code, regs))
}

fn run_on(bus: &mut Flat, code: &[u8], regs: [u16; 4]) -> [u16; 4] {
    bus.mem[0x8000..0x8000 + code.len()].copy_from_slice(code);
    let mut cpu = Z80::new();
    [cpu.af, cpu.bc, cpu.de, cpu.hl] = regs;
    cpu.pc = 0x8000;
    cpu.sp = 0xF000;
    while cpu.pc < 0x8000 + code.len() as u16 {
        cpu.step(bus);
    }
    [cpu.af, cpu.bc, cpu.de, cpu.hl]
}

/// B, C, D, E, H, L in opcode order.
const R: [usize; 6] = [0, 1, 2, 3, 4, 5];

fn set(regs: &mut [u16; 4], r: usize, v: u8) {
    let (pair, high) = (1 + r / 2, r % 2 == 0);
    regs[pair] = if high { (regs[pair] & 0x00FF) | (v as u16) << 8 } else { (regs[pair] & 0xFF00) | v as u16 };
}

/// peep.rs `no_borrow`: `sub 0 / ld a,r / sbc a,K` = `ld a,r / sub K`,
/// and `sub 0 / ld a,r / sbc a,s` = `ld a,r / sub s`.
#[test]
fn superopt_rules_are_exact() {
    let mut checked = 0u64;
    for &r in &R {
        // Immediate K.
        for rv in 0..=255u8 {
            for k in 0..=255u8 {
                let before = [0xD6, 0x00, 0x78 + r as u8, 0xDE, k];
                let after = [0x78 + r as u8, 0xD6, k];
                for &a in &AS {
                    for &f in &FS {
                        let mut regs = [(a as u16) << 8 | f as u16, 0x1234, 0x5678, 0x9ABC];
                        set(&mut regs, r, rv);
                        assert_eq!(run(&before, regs), run(&after, regs), "ld a,r{r}={rv:#04x}, K={k:#04x}, A={a:#04x}, F={f:#04x}");
                        checked += 1;
                    }
                }
            }
        }
        // Register s.
        for &s in &R {
            for rv in 0..=255u8 {
                for sv in 0..=255u8 {
                    if r == s && rv != sv {
                        continue;
                    }
                    let before = [0xD6, 0x00, 0x78 + r as u8, 0x98 + s as u8];
                    let after = [0x78 + r as u8, 0x90 + s as u8];
                    let mut regs = [0xA5D7, 0x1234, 0x5678, 0x9ABC];
                    set(&mut regs, r, rv);
                    set(&mut regs, s, sv);
                    assert_eq!(run(&before, regs), run(&after, regs), "r{r}={rv:#04x} s{s}={sv:#04x}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 1_500_000);
}

/// peep.rs `known_consts` (M7.1): `ld r,K / X / ld r,K` = `ld r,K / X`
/// when X does not write r (loads change no flags), for every 8-bit
/// register and pair, constants across the range and instructions X
/// that read or write the other registers, memory and the flags.
#[test]
fn known_consts_rule_is_exact() {
    // ld B,C,D,E,H,L,A,n and ld BC,DE,HL,nn.
    let loads8: [(u8, u16); 7] = [(0x06, 1 << 0), (0x0E, 1 << 1), (0x16, 1 << 2), (0x1E, 1 << 3), (0x26, 1 << 4), (0x2E, 1 << 5), (0x3E, 1 << 6)];
    let loads16: [(u8, u16); 3] = [(0x01, 3), (0x11, 3 << 2), (0x21, 3 << 4)];
    // X and the registers it writes (B=1, C=2, D=4, E=8, H=16, L=32, A=64).
    let xs: [(&[u8], u16); 8] = [
        (&[0x22, 0x00, 0x90], 0),        // ld (9000h),hl
        (&[0x32, 0x00, 0x90], 0),        // ld (9000h),a
        (&[0x80], 64),                   // add a,b
        (&[0x41], 1),                    // ld b,c
        (&[0x3C], 64),                   // inc a
        (&[0x13], 12),                   // inc de
        (&[0x2A, 0x00, 0x90], 48),       // ld hl,(9000h)
        (&[0xC5, 0xD1], 12),             // push bc / pop de
    ];
    let mut checked = 0u64;
    for k in [0u16, 1, 0x7F, 0x80, 0xFF, 0x100, 0x5800, 0xFFFF] {
        for &(x, w) in &xs {
            let mut cases: Vec<(Vec<u8>, u16)> = loads8.iter().map(|&(op, m)| (vec![op, k as u8], m)).collect();
            cases.extend(loads16.iter().map(|&(op, m)| (vec![op, k as u8, (k >> 8) as u8], m)));
            for (ld, m) in cases {
                if w & m != 0 {
                    continue;
                }
                let mut before = ld.clone();
                before.extend_from_slice(x);
                let after = before.clone();
                before.extend_from_slice(&ld);
                for regs in [[0x0000u16, 0x0000, 0x0000, 0x0000], [0xFFFF, 0x1234, 0x5678, 0x9ABC], [0x80D7, 0xFFFF, 0x0001, 0x5800]] {
                    assert_eq!(run(&before, regs), run(&after, regs), "{before:02x?}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 1000);
}

/// Both sequences from the same registers (and the byte at HL): the
/// registers and that byte afterwards, the flags under `fmask`.
fn same(before: &[u8], after: &[u8], regs: [u16; 4], fmask: u8, what: &str) {
    let mut bus = Flat { mem: vec![0; 65536], t: 0 };
    let at = regs[3];
    let m0 = (regs[0] >> 4) as u8 ^ regs[3] as u8;
    let ok = |bus: &mut Flat, code: &[u8]| {
        if !(0x8000..0x8010).contains(&at) {
            bus.mem[at as usize] = m0;
        }
        let r = run_on(bus, code, regs);
        let m = if (0x8000..0x8010).contains(&at) { 0 } else { bus.mem[at as usize] };
        (r, m)
    };
    let (rb, mb) = ok(&mut bus, before);
    let (ra, ma) = ok(&mut bus, after);
    let strip = |r: [u16; 4]| [r[0] & (0xFF00 | fmask as u16), r[1], r[2], r[3]];
    assert_eq!((strip(rb), mb), (strip(ra), ma), "{what}: {before:02x?} vs {after:02x?} from {regs:04x?}");
}

/// peep.rs M9 rules (`flags`, `hl-reuse`), each exact on the registers,
/// the memory it touches and the flags it claims to keep (the others are
/// not read afterwards: `flags_read`). Flag bits: S 0x80, Z 0x40, P/V
/// 0x04, C 0x01 (H and N are only read by DAA, never emitted).
#[test]
fn m9_rules_are_exact() {
    let mut checked = 0u64;
    let spread = [0x0000u16, 0x1234, 0x5678, 0x9ABC, 0xFFFF, 0x80FF, 0x7F00];
    let regs_with = |a: u8, f: u8, b: u16| [(a as u16) << 8 | f as u16, b, b ^ 0x5A5A, 0x9000 | (b & 0x0FFF)];
    // ld a,(hl) / inc a|dec a / ld (hl),a = inc|dec (hl) / ld a,(hl): exact
    for (op, mem_op) in [(0x3Cu8, 0x34u8), (0x3D, 0x35)] {
        for a in 0..=255u8 {
            for f in [0x00u8, 0xFF, 0x01, 0xD7] {
                // the byte at HL comes from A and F (same()'s m0): cover it all
                let regs = regs_with(a, f, 0x1234);
                same(&[0x7E, op, 0x77], &[mem_op, 0x7E], regs, 0xFF, "inc/dec (hl)");
                checked += 1;
            }
        }
        for v in 0..=255u16 {
            let regs = [(v << 4) ^ 0x0034, 0x1111, 0x2222, 0x9034];
            same(&[0x7E, op, 0x77], &[mem_op, 0x7E], regs, 0xFF, "inc/dec (hl), every byte");
            checked += 1;
        }
    }
    for r in R {
        for av in 0..=255u8 {
            for rv in [0x00u8, 0x01, 0x0F, 0x7F, 0x80, 0xAA, 0xFF] {
                let mut regs = regs_with(av, 0xFF, 0x1234);
                set(&mut regs, r, rv);
                let mut regs0 = regs;
                regs0[0] &= 0xFF00;
                // or|xor r / or a = or|xor r: exact
                for p in [0xB0u8, 0xA8] {
                    same(&[p + r as u8, 0xB7], &[p + r as u8], regs, 0xFF, "or/xor; or a");
                    same(&[p + r as u8, 0xB7], &[p + r as u8], regs0, 0xFF, "or/xor; or a");
                }
                // and r / or a = and r but for H
                same(&[0xA0 + r as u8, 0xB7], &[0xA0 + r as u8], regs, 0xC5, "and; or a");
                // add|adc|sub|sbc r, inc a, dec a / or a: S and Z kept
                for p in [0x80u8, 0x88, 0x90, 0x98] {
                    same(&[p + r as u8, 0xB7], &[p + r as u8], regs, 0xC0, "alu; or a");
                    same(&[p + r as u8, 0xB7], &[p + r as u8], regs0, 0xC0, "alu; or a");
                }
                checked += 14;
            }
        }
    }
    for av in 0..=255u8 {
        for f in [0x00u8, 0xFF] {
            let regs = regs_with(av, f, 0x4321);
            same(&[0x3C, 0xB7], &[0x3C], regs, 0xC0, "inc a; or a");
            same(&[0x3D, 0xB7], &[0x3D], regs, 0xC0, "dec a; or a");
            same(&[0xED, 0x44, 0xB7], &[0xED, 0x44], regs, 0xC0, "neg; or a");
            // cp 0 = or a: S Z C
            same(&[0xFE, 0x00], &[0xB7], regs, 0xC1, "cp 0");
            // ld a,0 = xor a: the registers (no flag read)
            same(&[0x3E, 0x00], &[0xAF], regs, 0x00, "ld a,0");
            // add a,255 | sub 1 = dec a; add a,1 | sub 255 = inc a: S Z P/V
            same(&[0xC6, 0xFF], &[0x3D], regs, 0xC4, "add a,255");
            same(&[0xD6, 0x01], &[0x3D], regs, 0xC4, "sub 1");
            same(&[0xC6, 0x01], &[0x3C], regs, 0xC4, "add a,1");
            same(&[0xD6, 0xFF], &[0x3C], regs, 0xC4, "sub 255");
            checked += 9;
        }
    }
    // hl-reuse: HL = rr + K1, then `ld hl,K2 / add hl,rr` = K2 - K1 incs
    // or decs (|d| <= 3; C not read: S Z P/V kept); `ld h,b / ld l,c /
    // inc hl * n` likewise (no flags change); `ld hl,0|1 / add hl,rr` =
    // `ld h,rh / ld l,rl [/ inc hl]`.
    for (pair, add, ldh, ldl) in [(1usize, 0x09u8, 0x60u8, 0x69u8), (2, 0x19, 0x62, 0x6B)] {
        for &base in &spread {
            for k1 in -4i32..=20 {
                for k2 in -4i32..=20 {
                    let d = k2 - k1;
                    if d.abs() > 3 {
                        continue;
                    }
                    let mut regs = [0xA5D7u16, 0x1357, 0x2468, 0];
                    regs[pair] = base;
                    regs[3] = base.wrapping_add(k1 as u16);
                    let k = k2 as u16;
                    let incs: Vec<u8> = (0..d.abs()).map(|_| if d > 0 { 0x23 } else { 0x2B }).collect();
                    // (HL is not a memory operand here: keep it off the code)
                    let mut r = regs;
                    if (0x8000..0x8010).contains(&r[3]) {
                        continue;
                    }
                    same(&[0x21, k as u8, (k >> 8) as u8, add], &incs, r, 0xC4, "ld hl,K / add hl,rr");
                    if (0..=8).contains(&k2) {
                        let mut b = vec![ldh, ldl];
                        b.extend(std::iter::repeat_n(0x23, k2 as usize));
                        same(&b, &incs, r, 0xFF, "ld h,rh / ld l,rl / inc hl");
                    }
                    r[0] ^= 0x00FF;
                    same(&[0x21, k as u8, (k >> 8) as u8, add], &incs, r, 0xC4, "ld hl,K / add hl,rr");
                    checked += 3;
                }
            }
            for k in 0..=1u16 {
                let mut regs = [0xA5D7u16, 0x1357, 0x2468, 0x9ABC];
                regs[pair] = base;
                let mut after = vec![ldh, ldl];
                if k == 1 {
                    after.push(0x23);
                }
                same(&[0x21, k as u8, 0, add], &after, regs, 0xC4, "ld hl,0|1 / add hl,rr");
                checked += 1;
            }
        }
    }
    assert!(checked > 50_000, "{checked}");
}

/// peep.rs M10a `djnz`: `dec b / jr nz,L` = `djnz L`, for every B and a
/// spread of the other registers and flags: the same registers, the same
/// path (taken to L or falling through) and the same T-states when taken
/// is not claimed (DJNZ is faster), the flags but S, Z, P/V (which the
/// rule only applies where they are not read; H, N and the undocumented
/// bits are never read).
#[test]
fn m10a_djnz_is_exact() {
    let mut checked = 0u64;
    // Both jump to 0x8013: jr at 0x8001 (d = 16), djnz at 0x8000 (d = 17).
    let before = [0x05u8, 0x20, 16];
    let after = [0x10u8, 17];
    let mut bus = Flat { mem: vec![0; 65536], t: 0 };
    let mut go = |code: &[u8], regs: [u16; 4]| {
        bus.mem[0x8000..0x8000 + code.len()].copy_from_slice(code);
        let mut cpu = Z80::new();
        [cpu.af, cpu.bc, cpu.de, cpu.hl] = regs;
        cpu.pc = 0x8000;
        cpu.sp = 0xF000;
        while (0x8000..0x8000 + code.len() as u16).contains(&cpu.pc) {
            cpu.step(&mut bus);
        }
        // (where it went: to L, or past the code, whose lengths differ)
        let went = match cpu.pc {
            0x8013 => 1,
            p if p == 0x8000 + code.len() as u16 => 0,
            _ => 2,
        };
        ([cpu.af & 0xFF01, cpu.bc, cpu.de, cpu.hl], went)
    };
    for b in 0..=255u16 {
        for f in [0x00u8, 0xFF, 0x01, 0x40, 0xD7] {
            for (a, c) in [(0x00u8, 0x00u8), (0xFF, 0x5A), (0x12, 0xFF)] {
                let regs = [(a as u16) << 8 | f as u16, b << 8 | c as u16, 0x1234, 0x9ABC];
                let x = go(&before, regs);
                let y = go(&after, regs);
                assert_eq!(x, y, "dec b / jr nz vs djnz from {regs:04x?}");
                assert_eq!(x.1, (b != 1) as i32, "the loop is taken unless B was 1");
                checked += 1;
            }
        }
    }
    assert!(checked >= 256 * 15, "{checked}");
}
