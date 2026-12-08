//! Shared test harness: compile IR, assemble with the runtime, run
//! functions on the Z80 core.

#![allow(dead_code)]

use z80::{Bus, Z80};
use zxc_ir::{Module, Ty};

pub struct Flat {
    pub mem: Vec<u8>,
    pub t: u64,
}

impl Bus for Flat {
    fn fetch(&mut self, a: u16, _ir: u16) -> u8 {
        self.t += 4;
        self.mem[a as usize]
    }
    fn read(&mut self, a: u16) -> u8 {
        self.t += 3;
        self.mem[a as usize]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.t += 3;
        self.mem[a as usize] = v;
    }
    fn internal(&mut self, _a: u16, n: u32) {
        self.t += n as u64;
    }
    fn input(&mut self, p: u16) -> u8 {
        self.t += 4;
        (p >> 8) as u8 ^ 0x5A
    }
    fn output(&mut self, _p: u16, _v: u8) {
        self.t += 4;
    }
    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

pub const RET: u16 = 0xFFF0;

pub struct Machine {
    pub asm: z80_asm::Assembly,
    pub out: zxc_z80::Output,
    pub bus: Flat,
    pub cpu: Z80,
    pub source: String,
}

/// Assembler source for a compiled module plus the runtime it needs.
pub fn source(out: &zxc_z80::Output) -> String {
    let mut src = String::from("        org $8000\n");
    for l in out.code.iter().chain(&out.data) {
        src.push_str(&l.text());
        src.push('\n');
    }
    let syms: Vec<&str> = out.runtime.iter().map(|s| s.as_str()).collect();
    let mods = zxc_rt::closure(&syms).unwrap_or_else(|e| panic!("runtime: {e:?}"));
    if mods.iter().any(|m| m.name == "start") && !out.code.iter().any(|l| l.text() == "_main:") {
        src.push_str("_main: ret\n");
    }
    for m in mods {
        src.push_str(m.source);
        src.push('\n');
    }
    src.push_str("__zxc_bss:\n");
    for l in &out.bss {
        src.push_str(&l.text());
        src.push('\n');
    }
    src.push_str("__zxc_bss_end:\n");
    src
}

impl Machine {
    pub fn new(m: &Module, o: &zxc_z80::Options) -> Machine {
        let out = zxc_z80::compile(m, o).unwrap_or_else(|e| panic!("compile: {e:?}"));
        let src = source(&out);
        let asm = z80_asm::assemble(&src).unwrap_or_else(|e| {
            let lines: Vec<&str> = src.lines().collect();
            let msgs: Vec<String> =
                e.iter().map(|e| format!("line {}: {} [{}]", e.line, e.message, lines.get(e.line - 1).unwrap_or(&""))).collect();
            panic!("assemble: {msgs:#?}")
        });
        let mut mem = vec![0u8; 65536];
        for (a, b) in &asm.chunks {
            mem[*a as usize..*a as usize + b.len()].copy_from_slice(b);
        }
        Machine { asm, out, bus: Flat { mem, t: 0 }, cpu: Z80::new(), source: src }
    }

    pub fn sym(&self, n: &str) -> u16 {
        self.asm.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"))
    }

    /// Call a function with the default ABI; returns (result, T-states).
    pub fn call(&mut self, m: &Module, name: &str, args: &[u64]) -> (Option<u64>, u64) {
        let f = m.function(name).unwrap();
        let pc = self.sym(&f.symbol);
        let ws: Vec<zxc_contract::Width> = f
            .params
            .iter()
            .map(|t| match t.bytes() {
                1 => zxc_contract::Width::W8,
                2 => zxc_contract::Width::W16,
                _ => zxc_contract::Width::W32,
            })
            .collect();
        let locs = zxc_contract::default_arg_locs(&ws);
        let mut sp: u16 = 0xFF00;
        let push = |mem: &mut Vec<u8>, sp: &mut u16, w: u16| {
            *sp -= 2;
            mem[*sp as usize] = w as u8;
            mem[*sp as usize + 1] = (w >> 8) as u8;
        };
        // Stack arguments right to left.
        let mut stack_bytes = 0;
        for (i, l) in locs.iter().enumerate().rev() {
            if *l == zxc_contract::Loc::Stack {
                let v = args[i];
                if f.params[i].bytes() == 4 {
                    push(&mut self.bus.mem, &mut sp, (v >> 16) as u16);
                    stack_bytes += 2;
                }
                push(&mut self.bus.mem, &mut sp, v as u16);
                stack_bytes += 2;
            }
        }
        push(&mut self.bus.mem, &mut sp, RET);
        let c = &mut self.cpu;
        c.sp = sp;
        c.pc = pc;
        c.ix = 0x1234;
        c.iy = 0x5C3A;
        c.af = 0xFFFF;
        c.bc = 0x9999;
        c.de = 0x8888;
        c.hl = 0x7777;
        for (i, l) in locs.iter().enumerate() {
            let v = args[i];
            match l {
                zxc_contract::Loc::Reg8(r) => match r.as_str() {
                    "A" => c.af = (c.af & 0xFF) | (v as u16 & 0xFF) << 8,
                    "E" => c.de = (c.de & 0xFF00) | (v as u16 & 0xFF),
                    "C" => c.bc = (c.bc & 0xFF00) | (v as u16 & 0xFF),
                    _ => unreachable!(),
                },
                zxc_contract::Loc::Reg16(r) => match r.as_str() {
                    "HL" => c.hl = v as u16,
                    "DE" => c.de = v as u16,
                    "BC" => c.bc = v as u16,
                    _ => unreachable!(),
                },
                zxc_contract::Loc::Dehl => {
                    c.hl = v as u16;
                    c.de = (v >> 16) as u16;
                }
                zxc_contract::Loc::Bcde => {
                    c.de = v as u16;
                    c.bc = (v >> 16) as u16;
                }
                _ => {}
            }
        }
        let t0 = self.bus.t;
        let mut n = 0u64;
        while self.cpu.pc != RET {
            self.cpu.step(&mut self.bus);
            n += 1;
            assert!(n < 5_000_000, "{name} does not return");
        }
        let c = &self.cpu;
        assert_eq!(c.sp, 0xFF00 - stack_bytes, "{name}: stack balanced");
        assert_eq!((c.ix, c.iy), (0x1234, 0x5C3A), "{name}: IX/IY kept");
        let r = f.ret.map(|t| match t {
            Ty::I1 | Ty::I8 => (c.af >> 8) as u64,
            Ty::I16 | Ty::Ptr => c.hl as u64,
            _ => (c.de as u64) << 16 | c.hl as u64,
        });
        if f.attrs.ret_bool {
            let z = c.af & 0x40 != 0;
            assert_eq!(z, r == Some(0), "{name}: bool result and Z flag agree");
        }
        (r, self.bus.t - t0)
    }

    pub fn global(&self, m: &Module, name: &str) -> Vec<u8> {
        let g = m.global(name).unwrap();
        let a = self.sym(&g.symbol) as usize;
        self.bus.mem[a..a + g.size as usize].to_vec()
    }
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Interesting operands of a width plus random ones.
pub fn samples(t: Ty, rng: &mut Rng, n: usize) -> Vec<u64> {
    let m = t.mask();
    let mut v = vec![0, 1, 2, 3, 7, 8, 15, 16, 17, 31, 32, 33, m, m.wrapping_sub(1), m >> 1, (m >> 1) + 1, (m >> 1).wrapping_sub(1), 0x80, 0x7F, 0xFF, 0x100];
    for _ in 0..n {
        let x = rng.next();
        v.push(match x % 3 {
            0 => x >> 8,
            1 => (x >> 8) % 300,
            _ => (x >> 8).wrapping_neg() % 300,
        } & m);
    }
    v.iter().map(|x| x & m).collect()
}
