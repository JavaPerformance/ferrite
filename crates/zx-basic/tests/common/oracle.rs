//! Run ROM calculator routines on the Z80 core: the oracle for romfp.
use zx::z80::{Bus, Z80};

pub static ROM: &[u8] = include_bytes!("../../../../roms/48.rom");

pub struct Flat {
    pub mem: Vec<u8>,
}

impl Bus for Flat {
    fn fetch(&mut self, a: u16, _ir: u16) -> u8 { self.mem[a as usize] }
    fn read(&mut self, a: u16) -> u8 { self.mem[a as usize] }
    fn write(&mut self, a: u16, v: u8) { if a >= 0x4000 { self.mem[a as usize] = v } }
    fn internal(&mut self, _a: u16, _n: u32) {}
    fn input(&mut self, _p: u16) -> u8 { 0xFF }
    fn output(&mut self, _p: u16, _v: u8) {}
    fn int_ack(&mut self) -> u8 { 0xFF }
    fn int_line(&mut self) -> bool { false }
}

pub struct Oracle {
    pub cpu: Z80,
    pub bus: Flat,
}

pub const STK: u16 = 0x9000;
const CODE: u16 = 0x8000;

impl Oracle {
    pub fn new() -> Oracle {
        let mut mem = vec![0u8; 65536];
        mem[..16384].copy_from_slice(ROM);
        let mut o = Oracle { cpu: Z80::new(), bus: Flat { mem } };
        o.reset();
        o
    }

    pub fn w16(&mut self, a: u16, v: u16) {
        self.bus.mem[a as usize] = v as u8;
        self.bus.mem[a as usize + 1] = (v >> 8) as u8;
    }
    pub fn r16(&self, a: u16) -> u16 {
        self.bus.mem[a as usize] as u16 | (self.bus.mem[a as usize + 1] as u16) << 8
    }

    pub fn reset(&mut self) {
        self.w16(0x5C63, STK); // STKBOT
        self.w16(0x5C65, STK); // STKEND
        self.w16(0x5C68, 0x5C92); // MEM = MEMBOT
        self.bus.mem[0x5C3A] = 0xFF; // ERR_NR
        self.bus.mem[0x5C3B] = 0x00; // FLAGS
    }

    /// Run from `pc` until PC == `stop`. RST 10 prints into `out`.
    /// Returns Err(code) on RST 8.
    pub fn run(&mut self, pc: u16, stop: u16, out: &mut Vec<u8>) -> Result<(), u8> {
        self.cpu.pc = pc;
        self.cpu.sp = 0xFF00;
        self.cpu.iy = 0x5C3A;
        // push the stop address as a return address
        self.cpu.sp -= 2;
        let sp = self.cpu.sp;
        self.w16(sp, stop);
        let mut steps = 0u64;
        loop {
            let pc = self.cpu.pc;
            if pc == stop {
                return Ok(());
            }
            if pc == 0x0010 || pc == 0x15F2 {
                out.push(self.cpu.a());
                let sp = self.cpu.sp;
                self.cpu.pc = self.r16(sp);
                self.cpu.sp = sp.wrapping_add(2);
                continue;
            }
            if pc == 0x0008 {
                // error: code follows the RST 8
                let sp = self.cpu.sp;
                let ret = self.r16(sp);
                return Err(self.bus.mem[ret as usize]);
            }
            self.cpu.step(&mut self.bus);
            steps += 1;
            if steps > 50_000_000 {
                panic!("oracle runaway at {:04X}", self.cpu.pc);
            }
        }
    }

    pub fn push(&mut self, n: [u8; 5]) {
        let e = self.r16(0x5C65);
        self.bus.mem[e as usize..e as usize + 5].copy_from_slice(&n);
        self.w16(0x5C65, e + 5);
    }

    pub fn stack(&self) -> Vec<[u8; 5]> {
        let e = self.r16(0x5C65);
        let mut v = Vec::new();
        let mut a = STK;
        while a < e {
            let mut n = [0u8; 5];
            n.copy_from_slice(&self.bus.mem[a as usize..a as usize + 5]);
            v.push(n);
            a += 5;
        }
        v
    }

    /// Run calculator literals on the given inputs; returns the stack.
    pub fn calc(&mut self, inputs: &[[u8; 5]], lits: &[u8]) -> Result<Vec<[u8; 5]>, u8> {
        self.reset();
        for &n in inputs {
            self.push(n);
        }
        let mut a = CODE as usize;
        self.bus.mem[a] = 0xEF; // RST 28
        a += 1;
        for &l in lits {
            self.bus.mem[a] = l;
            a += 1;
        }
        self.bus.mem[a] = 0x38;
        a += 1;
        self.bus.mem[a] = 0xC9; // RET
        let stop = 0x7000;
        let mut out = Vec::new();
        // B holds the operation offset for the comparisons (BREG)
        self.cpu.bc = (lits.first().copied().unwrap_or(0) as u16) << 8;
        self.run(CODE, stop, &mut out)?;
        Ok(self.stack())
    }

    pub fn print_fp(&mut self, x: [u8; 5]) -> Result<Vec<u8>, u8> {
        self.reset();
        self.push(x);
        let mut out = Vec::new();
        self.run(0x2DE3, 0x7000, &mut out)?;
        Ok(out)
    }

    /// DEC-TO-FP on text placed at 0x6000 (terminated by 0x0D).
    pub fn dec_to_fp(&mut self, text: &[u8]) -> Result<([u8; 5], usize), u8> {
        self.reset();
        let base = 0x6000usize;
        self.bus.mem[base..base + text.len()].copy_from_slice(text);
        self.bus.mem[base + text.len()] = 0x0D;
        self.w16(0x5C5D, base as u16); // CH_ADD
        self.cpu.set_a(text[0]);
        let mut out = Vec::new();
        self.run(0x2C9B, 0x7000, &mut out)?;
        let st = self.stack();
        let ch = self.r16(0x5C5D) as usize - base;
        Ok((st[st.len() - 1], ch))
    }
}
