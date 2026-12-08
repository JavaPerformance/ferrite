//! ZEXDOC / ZEXALL (Frank Cringle's instruction exercisers, CP/M programs in
//! tests/data/zex) on a flat 64K RAM bus with a minimal BDOS: functions 2
//! (print E) and 9 (print the '$'-terminated string at DE) at 0x0005, warm
//! boot (jump to 0x0000) ends the run. The BDOS is handled in the step loop
//! (`cpu.pc == 5`), which is also how a machine can trap ROM routines.
//!
//! Both take tens of seconds, so they are ignored by default:
//!
//!     cargo test -p z80 --release --test zex -- --ignored --nocapture
//!
//! The run prints the emulated speed (T-states per second of host time) of
//! the core on this trivial bus.

use std::time::Instant;

use z80::{Bus, Z80};

struct FlatBus {
    mem: Vec<u8>,
    t: u64,
}

impl Bus for FlatBus {
    #[inline]
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        self.t += 4;
        self.mem[addr as usize]
    }
    #[inline]
    fn read(&mut self, addr: u16) -> u8 {
        self.t += 3;
        self.mem[addr as usize]
    }
    #[inline]
    fn write(&mut self, addr: u16, value: u8) {
        self.t += 3;
        self.mem[addr as usize] = value;
    }
    #[inline]
    fn internal(&mut self, _addr: u16, n: u32) {
        self.t += n as u64;
    }
    #[inline]
    fn input(&mut self, _port: u16) -> u8 {
        self.t += 4;
        0xFF
    }
    #[inline]
    fn output(&mut self, _port: u16, _value: u8) {
        self.t += 4;
    }
    #[inline]
    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }
    #[inline]
    fn int_line(&mut self) -> bool {
        false
    }
}

fn run_zex(file: &str) {
    let path = format!("{}/tests/data/zex/{file}", env!("CARGO_MANIFEST_DIR"));
    let prog = std::fs::read(&path).unwrap();
    let mut bus = FlatBus { mem: vec![0; 0x10000], t: 0 };
    bus.mem[0x100..0x100 + prog.len()].copy_from_slice(&prog);
    bus.mem[0x0005] = 0xC9; // BDOS entry (trapped below)
    bus.mem[0x0006] = 0x00; // (0x0006) = top of the TPA, used to set SP
    bus.mem[0x0007] = 0xFE;
    let mut cpu = Z80::new();
    cpu.pc = 0x0100;
    cpu.sp = 0xFE00;

    let mut out = String::new();
    let mut steps: u64 = 0;
    let start = Instant::now();
    loop {
        match cpu.pc {
            0x0000 => break,
            0x0005 => {
                match cpu.c() {
                    2 => out.push(cpu.e() as char),
                    9 => {
                        let mut a = cpu.de;
                        while bus.mem[a as usize] != b'$' {
                            out.push(bus.mem[a as usize] as char);
                            a = a.wrapping_add(1);
                        }
                    }
                    _ => {}
                }
                // RET
                cpu.pc = u16::from_le_bytes([bus.mem[cpu.sp as usize], bus.mem[cpu.sp.wrapping_add(1) as usize]]);
                cpu.sp = cpu.sp.wrapping_add(2);
            }
            _ => {
                cpu.step(&mut bus);
                steps += 1;
            }
        }
    }
    let secs = start.elapsed().as_secs_f64();
    let text = out.replace('\r', "");
    println!("{text}");
    let ok = text.lines().filter(|l| l.contains("OK")).count();
    let err = text.lines().filter(|l| l.contains("ERROR")).count();
    println!(
        "{file}: {ok} OK, {err} ERROR; {steps} steps, {} T-states in {secs:.2} s = {:.0} emulated MHz ({:.0}x a 3.5 MHz Spectrum)",
        bus.t,
        bus.t as f64 / secs / 1e6,
        bus.t as f64 / secs / 3.5e6
    );
    assert!(text.contains("Tests complete"), "{file} did not finish");
    assert_eq!(err, 0, "{file}: {err} tests failed");
    assert_eq!(ok, 67, "{file}: expected 67 OK lines");
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn zexdoc() {
    run_zex("zexdoc.com");
}

#[test]
#[ignore = "slow: run with --release -- --ignored"]
fn zexall() {
    run_zex("zexall.com");
}
