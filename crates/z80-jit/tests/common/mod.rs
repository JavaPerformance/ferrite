//! A test FastBus with paging and an I/O log, and a differential runner.
#![allow(dead_code)]

use z80::Z80;
use z80::fast::{Engine, Exit, FastBus, MemoryMap};

pub const PAGE: usize = 0x4000;
/// RAM banks 0-7, ROM = bank 8, sink (ROM writes) = bank 9.
pub const ROM: usize = 8;
pub const SINK: usize = 9;

/// Memory in 16 KB banks. Port xxFD (when `paging`): bits 0-2 = bank in
/// slot 3, bit 3 = ROM in slot 0 (else bank 4), bit 4 = bank 6 in slot 2
/// (else 2). Inputs are a hash of (seed, port, t) and every I/O is logged.
#[derive(Clone)]
pub struct TestBus {
    pub mem: Vec<u8>,
    pub slot: [usize; 4],
    pub log: Vec<(bool, u16, u8, u64)>,
    pub seed: u64,
    pub paging: bool,
}

impl TestBus {
    pub fn flat() -> TestBus {
        TestBus { mem: vec![0; 10 * PAGE], slot: [0, 1, 2, 3], log: Vec::new(), seed: 0, paging: false }
    }

    pub fn load(&mut self, addr: u16, bytes: &[u8]) {
        for (i, &b) in bytes.iter().enumerate() {
            let a = addr.wrapping_add(i as u16);
            self.poke(a, b);
        }
    }

    pub fn peek(&self, addr: u16) -> u8 {
        self.mem[self.slot[(addr >> 14) as usize] * PAGE + (addr as usize & 0x3FFF)]
    }

    /// Write even into ROM (test setup).
    pub fn poke(&mut self, addr: u16, v: u8) {
        self.mem[self.slot[(addr >> 14) as usize] * PAGE + (addr as usize & 0x3FFF)] = v;
    }

    fn input_value(&self, port: u16, t: u64) -> u8 {
        let mut x = self.seed ^ (port as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ t.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        x ^= x >> 29;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 32;
        x as u8
    }
}

impl FastBus for TestBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.peek(addr)
    }
    fn write(&mut self, addr: u16, value: u8) {
        let s = self.slot[(addr >> 14) as usize];
        if s != ROM {
            self.mem[s * PAGE + (addr as usize & 0x3FFF)] = value;
        }
    }
    fn memory_map(&mut self) -> MemoryMap {
        let p = self.mem.as_mut_ptr();
        let mut m = MemoryMap { read: [core::ptr::null(); 4], write: [core::ptr::null_mut(); 4], id: [0; 4] };
        for i in 0..4 {
            let s = self.slot[i];
            m.read[i] = p.wrapping_add(s * PAGE);
            m.write[i] = p.wrapping_add(if s == ROM { SINK } else { s } * PAGE);
            m.id[i] = s as u16;
        }
        m
    }
    fn input(&mut self, port: u16, t: u64) -> u8 {
        let v = self.input_value(port, t);
        self.log.push((false, port, v, t));
        v
    }
    fn output(&mut self, port: u16, value: u8, t: u64) -> bool {
        self.log.push((true, port, value, t));
        if self.paging && port & 0xFF == 0xFD {
            let before = self.slot;
            self.slot[3] = (value & 7) as usize;
            self.slot[0] = if value & 8 != 0 { ROM } else { 4 };
            self.slot[2] = if value & 16 != 0 { 6 } else { 2 };
            return before != self.slot;
        }
        false
    }
}

/// Run `engine` and `Interpreter` from the same state through the same
/// sequence of `run` calls; panic with a description at the first
/// difference.
pub struct Pair<E: Engine> {
    pub jit: E,
    pub int: z80::fast::Interpreter,
    pub cj: Z80,
    pub ci: Z80,
    pub bj: TestBus,
    pub bi: TestBus,
    pub t: u64,
}

impl<E: Engine> Pair<E> {
    pub fn new(jit: E, cpu: Z80, bus: TestBus) -> Self {
        Pair { jit, int: z80::fast::Interpreter::default(), cj: cpu.clone(), ci: cpu, bj: bus.clone(), bi: bus, t: 0 }
    }

    pub fn set_stops(&mut self, s: &[u16]) {
        self.jit.set_stops(s);
        self.int.set_stops(s);
    }

    /// One `run` on both; returns the exit.
    pub fn run(&mut self, until: u64, ctx: &str) -> Exit {
        let (tj, ej) = self.jit.run(&mut self.cj, &mut self.bj, self.t, until);
        let (ti, ei) = self.int.run(&mut self.ci, &mut self.bi, self.t, until);
        self.compare(ctx, (tj, ej), (ti, ei));
        self.t = ti;
        ei
    }

    pub fn compare(&self, ctx: &str, j: (u64, Exit), i: (u64, Exit)) {
        let mut diffs = Vec::new();
        if j != i {
            diffs.push(format!("exit: jit {j:?} interpreter {i:?}"));
        }
        if self.cj != self.ci {
            diffs.push(format!("cpu:\n  jit {:?}\n  int {:?}", self.cj, self.ci));
        }
        if self.bj.slot != self.bi.slot {
            diffs.push(format!("slots jit {:?} int {:?}", self.bj.slot, self.bi.slot));
        }
        // The sink (where ROM writes go) is scratch memory.
        let n = SINK * PAGE;
        if self.bj.mem[..n] != self.bi.mem[..n] {
            let first: Vec<String> = (0..n)
                .filter(|&k| self.bj.mem[k] != self.bi.mem[k])
                .take(8)
                .map(|k| format!("bank {} {:04X}: jit {:02X} int {:02X}", k / PAGE, k % PAGE, self.bj.mem[k], self.bi.mem[k]))
                .collect();
            diffs.push(format!("memory: {}", first.join(", ")));
        }
        if self.bj.log != self.bi.log {
            let k = self.bj.log.iter().zip(&self.bi.log).position(|(a, b)| a != b).unwrap_or(self.bj.log.len().min(self.bi.log.len()));
            diffs.push(format!(
                "I/O log (len {} vs {}), first difference at {k}: jit {:?} int {:?}",
                self.bj.log.len(),
                self.bi.log.len(),
                self.bj.log.get(k),
                self.bi.log.get(k)
            ));
        }
        if !diffs.is_empty() {
            panic!("{ctx}: difference\n{}", diffs.join("\n"));
        }
    }
}
