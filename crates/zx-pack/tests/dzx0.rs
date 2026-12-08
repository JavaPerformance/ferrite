//! The Z80 decompressors on the emulated Spectrum: byte-identical output
//! for many inputs, forward and backwards, separate buffers and in place,
//! and the measured T-states equal the library's cost model.

mod common;

use common::*;
use zx::{Machine, Model};
use zx_pack::routines;
use zx_pack::zx0::{self, Options};

/// Stack top, harness/routine address, compressed data area (separate
/// buffers), output area: all uncontended on the 48K.
const STACK: u16 = 0x8100;
const CODE: u16 = 0x8100;
const SRC: u16 = 0x8200;
const DST: u16 = 0xC000;

struct Bench {
    m: Machine,
}

impl Bench {
    fn new() -> Bench {
        let mut m = Machine::new(Model::Spectrum48k);
        m.set_frame_skip(true);
        for _ in 0..100 {
            m.run_frame();
        }
        Bench { m }
    }

    fn poke_all(&mut self, addr: u16, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            self.m.poke(addr.wrapping_add(i as u16), b);
        }
    }

    /// Call the routine with HL = `hl`, DE = `de`; returns the T-states
    /// from its first instruction to its return, and the registers after.
    fn call(&mut self, backwards: bool, hl: u16, de: u16) -> (u64, u16, u16) {
        let (routine, label) = if backwards { (routines::DZX0_BACK, "dzx0_back") } else { (routines::DZX0, "dzx0") };
        let src = format!(
            " org {CODE}\nstart: di\n ld sp,{STACK}\n ld hl,{hl}\n ld de,{de}\n call {label}\ndone: jr done\n{routine}"
        );
        let asm = z80_asm::assemble(&src).unwrap();
        for (a, bytes) in &asm.chunks {
            self.poke_all(*a, bytes);
        }
        let entry = asm.symbol(label).unwrap();
        let done = asm.symbol("done").unwrap();
        let frame = self.m.model().frame_tstates() as u64;
        let cpu = self.m.cpu_mut();
        cpu.pc = asm.symbol("start").unwrap();
        cpu.iff1 = false;
        cpu.iff2 = false;
        cpu.halted = false;
        let stop_at = |m: &mut Machine, pc: u16| {
            m.set_breakpoints(&[pc]);
            for _ in 0..2000 {
                if m.run_frame().breakpoint {
                    m.set_breakpoints(&[]);
                    return (m.frame_count(), m.frame_tstate() as u64);
                }
            }
            panic!("routine did not reach {pc:04X}");
        };
        let (f0, t0) = stop_at(&mut self.m, entry);
        let (f1, t1) = stop_at(&mut self.m, done);
        let c = self.m.cpu();
        ((f1 - f0) * frame + t1 - t0, c.hl, c.de)
    }

    fn read(&self, addr: u16, n: usize) -> Vec<u8> {
        (0..n).map(|i| self.m.peek(addr.wrapping_add(i as u16))).collect()
    }
}

fn inputs() -> Vec<(String, Vec<u8>)> {
    let mut v = vec![
        ("1 byte".to_string(), vec![0x5A]),
        ("text".to_string(), TEXT.as_bytes().to_vec()),
        ("48K ROM (16 KB)".to_string(), ROM_48.to_vec()),
        ("ROM 0000-1FFF".to_string(), ROM_48[..0x2000].to_vec()),
        ("boot screen".to_string(), boot_screen()),
        ("synthetic screen".to_string(), synthetic_screen()),
        ("random 2 KB".to_string(), random(2048, 5)),
        ("runs".to_string(), (0..3000).map(|i: usize| (i / 300) as u8).collect()),
        ("ROM font".to_string(), ROM_48[0x3D00..0x4000].to_vec()),
    ];
    for (name, d) in real_tape_blocks() {
        if d.len() <= 16384 {
            v.push((name, d));
        } else {
            v.push((format!("{name}, first 16 KB"), d[..16384].to_vec()));
        }
    }
    v
}

#[test]
fn z80_decompressors_match_on_the_emulated_spectrum() {
    let mut b = Bench::new();
    let (fs, bs) = routines::routine_sizes();
    eprintln!("dzx0: {fs} bytes, dzx0_back: {bs} bytes");
    eprintln!("{:<44} {:>6} {:>6} {:>10} {:>7} {:>10} {:>7}", "input", "bytes", "zx0", "T fwd", "T/byte", "T back", "T/byte");
    let mut tot_t = 0u64;
    let mut tot_n = 0usize;
    for (name, data) in inputs() {
        let n = data.len();
        let mut line = format!("{name:<44} {n:>6}");
        for backwards in [false, true] {
            let opts = if backwards { Options::backwards() } else { Options::default() };
            let c = zx0::compress_with(&data, &opts);
            let model = routines::dzx0_tstates(&c.data, backwards).unwrap();
            assert_eq!(model.output, n);

            // Separate buffers.
            b.poke_all(DST, &vec![0xEE; n]);
            b.poke_all(SRC, &c.data);
            let (t, hl, de) = if backwards {
                b.call(true, SRC + c.data.len() as u16 - 1, DST.wrapping_add(n as u16 - 1))
            } else {
                b.call(false, SRC, DST)
            };
            assert!(b.read(DST, n) == data, "{name} backwards={backwards}: output differs");
            assert_eq!(t, model.tstates, "{name} backwards={backwards}: T-states vs model");
            if backwards {
                assert_eq!((hl, de), (SRC.wrapping_sub(1), DST.wrapping_sub(1)), "{name}: exit registers");
            } else {
                assert_eq!((hl, de), (SRC + c.data.len() as u16, DST.wrapping_add(n as u16)), "{name}: exit registers");
            }
            if !backwards {
                line += &format!(" {:>6} {:>10} {:>7.1}", c.data.len(), t, t as f64 / n as f64);
                if n > 1000 {
                    tot_t += t;
                    tot_n += n;
                }
            } else {
                line += &format!(" {:>10} {:>7.1}", t, t as f64 / n as f64);
            }

            // In place, with the reported margin.
            if n + c.data.len() + c.delta <= 0x7C00 {
                let out = 0x8400u16;
                b.poke_all(out, &vec![0xEE; n]);
                let (src, hl, de) = if backwards {
                    let s = out - c.delta as u16;
                    (s, s + c.data.len() as u16 - 1, out + n as u16 - 1)
                } else {
                    let s = (out as i64 + n as i64 + c.delta as i64 - c.data.len() as i64) as u16;
                    (s, s, out)
                };
                b.poke_all(src, &c.data);
                b.call(backwards, hl, de);
                assert!(b.read(out, n) == data, "{name} backwards={backwards}: in-place output differs");
            }
        }
        eprintln!("{line}");
    }
    eprintln!("forward, inputs over 1 KB: {:.1} T-states per output byte", tot_t as f64 / tot_n as f64);
}
