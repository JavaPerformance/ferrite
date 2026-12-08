//! The backend's instruction model (`zxc_z80::minst::MInst::cost`)
//! against the real thing: every instruction form the backend emits for
//! the corpus and a set of random programs is assembled with z80-asm (size)
//! and executed on the Z80 core (T-states, taken and not taken).

mod common;

use std::collections::BTreeMap;

use common::*;
use z80::{Bus, Z80};
use zxc::Profile;
use zxc_z80::Item;
use zxc_z80::minst::{Imm, MInst, Mn, Op};

struct Flat {
    mem: Vec<u8>,
    t: u64,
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
    fn input(&mut self, _p: u16) -> u8 {
        self.t += 4;
        0xFF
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

/// Symbols and labels replaced by numbers (jump targets in JR range).
fn concrete(i: &MInst) -> MInst {
    let ops = i
        .ops
        .iter()
        .map(|o| match o {
            Op::Imm(Imm { sym: Some(_), off }) => Op::Imm(Imm::num(0x9000 + off)),
            Op::Mem(Imm { sym: Some(_), off }) => Op::Mem(Imm::num(0x9000 + off)),
            Op::Label(_) => Op::Imm(Imm::num(0x8010)),
            o => o.clone(),
        })
        .collect();
    MInst::new(i.mn, ops)
}

/// T-states of one execution at 8000h with the given flags and BC.
fn time(code: &[u8], f: u8, bc: u16) -> u64 {
    let mut bus = Flat { mem: vec![0; 65536], t: 0 };
    bus.mem[0x8000..0x8000 + code.len()].copy_from_slice(code);
    let mut cpu = Z80::new();
    cpu.pc = 0x8000;
    cpu.sp = 0xF000;
    cpu.af = 0x1200 | f as u16;
    cpu.bc = bc;
    cpu.hl = 0xA000;
    cpu.de = 0xA100;
    cpu.ix = 0xB000;
    cpu.iy = 0xB100;
    cpu.step(&mut bus);
    bus.t
}

#[test]
fn cost_model_matches_assembler_and_cpu() {
    let mut forms: BTreeMap<String, MInst> = BTreeMap::new();
    let mut add = |b: &zxc::Build| {
        for l in &b.backend.code {
            if let Item::Inst(i) = &l.item {
                let c = concrete(i);
                forms.entry(c.to_string()).or_insert(c);
            }
        }
    };
    for c in corpus() {
        for p in [Profile::Debug, Profile::Release] {
            if let Ok(b) = build(&c.name, &c.text, p) {
                add(&b);
            }
        }
    }
    for seed in 0..40 {
        let src = zxc_c::fuzz::generate(seed);
        for p in [Profile::Debug, Profile::Release] {
            if let Ok(b) = build("f.c", &src, p) {
                add(&b);
            }
        }
    }
    assert!(forms.len() > 300, "only {} forms", forms.len());
    let mut bad = Vec::new();
    for (text, i) in &forms {
        if i.mn == Mn::Halt {
            continue;
        }
        let cost = i.cost();
        let src = format!("        org 32768\n        {text}\n");
        let a = match z80_asm::assemble(&src) {
            Ok(a) => a,
            Err(e) => {
                bad.push(format!("{text}: does not assemble: {e:?}"));
                continue;
            }
        };
        let code: Vec<u8> = a.listing.iter().flat_map(|l| l.bytes.clone()).collect();
        if code.len() != cost.bytes as usize {
            bad.push(format!("{text}: {} bytes, model says {}", code.len(), cost.bytes));
        }
        // Both outcomes of a condition: flags all clear / all set; DJNZ
        // and LDIR: B (BC) 1 or 2.
        let (t1, t2) = match i.mn {
            Mn::Djnz => (time(&code, 0, 0x0200), time(&code, 0, 0x0100)),
            Mn::Ldir | Mn::Lddr => (time(&code, 0, 2), time(&code, 0, 1)),
            _ => (time(&code, 0x00, 0x0100), time(&code, 0xFF, 0x0100)),
        };
        let (lo, hi) = (t1.min(t2), t1.max(t2));
        let (mlo, mhi) = (cost.t.min(cost.t_not) as u64, cost.t.max(cost.t_not) as u64);
        let ok = match i.mn {
            Mn::Djnz | Mn::Ldir | Mn::Lddr => (t1, t2) == (cost.t as u64, cost.t_not as u64),
            _ => (lo, hi) == (mlo, mhi) || (lo == hi && lo == cost.t as u64 && lo == cost.t_not as u64),
        };
        if !ok {
            bad.push(format!("{text}: {t1}/{t2} T, model says {}/{}", cost.t, cost.t_not));
        }
    }
    println!("{} instruction forms checked", forms.len());
    assert!(bad.is_empty(), "{} of {} forms wrong:\n{}", bad.len(), forms.len(), bad.join("\n"));
}
