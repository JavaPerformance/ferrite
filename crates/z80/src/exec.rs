//! Instruction execution: interrupt acceptance, the opcode dispatchers and
//! the ALU. Every bus cycle goes through the [`Bus`] in hardware order; see
//! the crate documentation for the timing contract.
//!
//! The unprefixed and the DD/FD-prefixed opcode tables are one dispatcher,
//! [`Z80::exec`], monomorphised three times through the const parameter `I`
//! (HL, IX or IY): `I` replaces HL by IX/IY, H/L by IXH/IXL (IYH/IYL) and
//! `(HL)` by `(IX+d)`, exactly as the prefix does in hardware. Instructions
//! the prefix does not affect simply run unchanged (the prefix then acted as
//! a 4 T-state NOP), which is also what the chip does.

use crate::flags::{C, H, N, P, S, X, Y, Z};
use crate::tables::{DEC, INC, SZ53, SZ53P, parity};
use crate::{Bus, Z80};

/// Selector values for the const parameter `I` of the dispatcher.
const HL: u8 = 0;
const IX: u8 = 1;
const IY: u8 = 2;

/// Upper bound on the DD/FD prefixes run inside a single `step`. A chain this
/// long means the whole 64K address space reads as prefixes; `step` then
/// returns (with `ei_pending` set, so INT stays blocked) instead of hanging
/// the machine forever. Unreachable with any real memory contents.
const PREFIX_LIMIT: u32 = 0x1_0000;

#[inline(always)]
const fn hi(v: u16) -> u8 {
    (v >> 8) as u8
}
#[inline(always)]
const fn lo(v: u16) -> u8 {
    v as u8
}
#[inline(always)]
const fn with_hi(r: u16, v: u8) -> u16 {
    (r & 0x00FF) | (v as u16) << 8
}
#[inline(always)]
const fn with_lo(r: u16, v: u8) -> u16 {
    (r & 0xFF00) | v as u16
}
#[inline(always)]
const fn word(lo: u8, hi: u8) -> u16 {
    (hi as u16) << 8 | lo as u16
}
/// Sign-extended 8-bit displacement, for wrapping addition.
#[inline(always)]
const fn sext(d: u8) -> u16 {
    d as i8 as u16
}

impl Z80 {
    // ------------------------------------------------------------------
    // Step / interrupts
    // ------------------------------------------------------------------

    #[inline]
    pub(crate) fn step_impl<B: Bus>(&mut self, bus: &mut B) {
        if self.nmi_pending {
            self.accept_nmi(bus);
            return;
        }
        if self.iff1 && !self.ei_pending && bus.int_line() {
            self.accept_int(bus);
            return;
        }
        let prev_q = self.q;
        self.q = 0;
        self.ei_pending = false;
        self.ld_a_ir = false;
        if self.halted {
            // A NOP M1 cycle at the address after HALT; PC stays put.
            bus.fetch(self.pc, self.ir());
            self.inc_r();
            return;
        }
        let op = self.fetch_op(bus);
        self.exec::<B, HL>(bus, op, prev_q);
    }

    /// NMI: an M1 cycle whose opcode is discarded, one internal T-state with
    /// IR on the bus, then PC is pushed (11 T). IFF2 keeps the old IFF1.
    #[inline(never)]
    fn accept_nmi<B: Bus>(&mut self, bus: &mut B) {
        self.nmi_pending = false;
        self.ei_pending = false;
        self.ld_a_ir = false;
        self.q = 0;
        self.halted = false;
        self.iff1 = false;
        bus.fetch(self.pc, self.ir());
        self.inc_r();
        self.idle(bus, 1);
        let pc = self.pc;
        self.push(bus, pc);
        self.pc = 0x0066;
        self.wz = 0x0066;
    }

    /// Maskable interrupt in the current mode (IM 0/1: 13 T for RST n,
    /// IM 2: 19 T).
    #[inline(never)]
    fn accept_int<B: Bus>(&mut self, bus: &mut B) {
        if self.ld_a_ir {
            // NMOS Z80: P/V of LD A,I / LD A,R reads IFF2 after the
            // acknowledge has already cleared it.
            let f = self.f() & !P;
            self.set_f(f);
        }
        self.ld_a_ir = false;
        self.q = 0;
        self.halted = false;
        self.iff1 = false;
        self.iff2 = false;
        self.inc_r();
        let data = bus.int_ack();
        let pc = self.pc;
        match self.im {
            2 => {
                self.push(bus, pc);
                let vector = word(data, self.i);
                self.pc = self.read16(bus, vector);
            }
            0 if data & 0xC7 != 0xC7 => {
                // IM 0 with something other than RST n on the bus: execute
                // it as the opcode of the acknowledge cycle. Any further
                // bytes are read from memory at PC (see the README).
                self.exec::<B, HL>(bus, data, 0);
                return;
            }
            0 => {
                self.push(bus, pc);
                self.pc = (data & 0x38) as u16;
            }
            _ => {
                self.push(bus, pc);
                self.pc = 0x0038;
            }
        }
        self.wz = self.pc;
    }

    // ------------------------------------------------------------------
    // Bus cycle helpers
    // ------------------------------------------------------------------

    #[inline(always)]
    fn inc_r(&mut self) {
        self.r = (self.r & 0x80) | (self.r.wrapping_add(1) & 0x7F);
    }

    /// M1 opcode fetch at PC (refresh address = IR before the increment).
    #[inline(always)]
    fn fetch_op<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let op = bus.fetch(self.pc, self.ir());
        self.pc = self.pc.wrapping_add(1);
        self.inc_r();
        op
    }

    /// `n` internal T-states with IR on the address bus.
    #[inline(always)]
    fn idle<B: Bus>(&mut self, bus: &mut B, n: u32) {
        bus.internal(self.ir(), n);
    }

    #[inline(always)]
    fn imm8<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let v = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    #[inline(always)]
    fn imm16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let l = self.imm8(bus);
        let h = self.imm8(bus);
        word(l, h)
    }

    #[inline(always)]
    fn read16<B: Bus>(&mut self, bus: &mut B, a: u16) -> u16 {
        let l = bus.read(a);
        let h = bus.read(a.wrapping_add(1));
        word(l, h)
    }

    #[inline(always)]
    fn write16<B: Bus>(&mut self, bus: &mut B, a: u16, v: u16) {
        bus.write(a, lo(v));
        bus.write(a.wrapping_add(1), hi(v));
    }

    #[inline(always)]
    fn push<B: Bus>(&mut self, bus: &mut B, v: u16) {
        self.sp = self.sp.wrapping_sub(1);
        bus.write(self.sp, hi(v));
        self.sp = self.sp.wrapping_sub(1);
        bus.write(self.sp, lo(v));
    }

    #[inline(always)]
    fn pop<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let l = bus.read(self.sp);
        self.sp = self.sp.wrapping_add(1);
        let h = bus.read(self.sp);
        self.sp = self.sp.wrapping_add(1);
        word(l, h)
    }

    /// Write F and latch it into Q (the instruction modified the flags).
    #[inline(always)]
    fn set_fq(&mut self, f: u8) {
        self.af = with_lo(self.af, f);
        self.q = f;
    }

    // ------------------------------------------------------------------
    // Register selection
    // ------------------------------------------------------------------

    #[inline(always)]
    fn xy<const I: u8>(&self) -> u16 {
        match I {
            HL => self.hl,
            IX => self.ix,
            _ => self.iy,
        }
    }

    #[inline(always)]
    fn set_xy<const I: u8>(&mut self, v: u16) {
        match I {
            HL => self.hl = v,
            IX => self.ix = v,
            _ => self.iy = v,
        }
    }

    /// 8-bit register by opcode encoding (B C D E H L - A); with `I` = IX/IY
    /// codes 4/5 select IXH/IXL (IYH/IYL).
    #[inline(always)]
    fn get_r<const I: u8>(&self, r: u8) -> u8 {
        match r & 7 {
            0 => hi(self.bc),
            1 => lo(self.bc),
            2 => hi(self.de),
            3 => lo(self.de),
            4 => hi(self.xy::<I>()),
            5 => lo(self.xy::<I>()),
            6 => 0,
            _ => hi(self.af),
        }
    }

    #[inline(always)]
    fn set_r<const I: u8>(&mut self, r: u8, v: u8) {
        match r & 7 {
            0 => self.bc = with_hi(self.bc, v),
            1 => self.bc = with_lo(self.bc, v),
            2 => self.de = with_hi(self.de, v),
            3 => self.de = with_lo(self.de, v),
            4 => self.set_xy::<I>(with_hi(self.xy::<I>(), v)),
            5 => self.set_xy::<I>(with_lo(self.xy::<I>(), v)),
            6 => {}
            _ => self.af = with_hi(self.af, v),
        }
    }

    /// Register pair by opcode encoding (BC DE HL SP); `AF` for PUSH/POP is
    /// handled by the callers.
    #[inline(always)]
    fn rp<const I: u8>(&self, p: u8) -> u16 {
        match p & 3 {
            0 => self.bc,
            1 => self.de,
            2 => self.xy::<I>(),
            _ => self.sp,
        }
    }

    #[inline(always)]
    fn set_rp<const I: u8>(&mut self, p: u8, v: u16) {
        match p & 3 {
            0 => self.bc = v,
            1 => self.de = v,
            2 => self.set_xy::<I>(v),
            _ => self.sp = v,
        }
    }

    /// Address of the `(HL)` operand: HL, or IX/IY plus a displacement read
    /// from PC followed by 5 internal T-states on the displacement address.
    #[inline(always)]
    fn addr_hl<B: Bus, const I: u8>(&mut self, bus: &mut B) -> u16 {
        if I == HL {
            self.hl
        } else {
            let d = bus.read(self.pc);
            bus.internal(self.pc, 5);
            self.pc = self.pc.wrapping_add(1);
            let a = self.xy::<I>().wrapping_add(sext(d));
            self.wz = a;
            a
        }
    }

    #[inline(always)]
    fn cond<const CC: u8>(&self) -> bool {
        let f = self.f();
        match CC {
            0 => f & Z == 0,
            1 => f & Z != 0,
            2 => f & C == 0,
            3 => f & C != 0,
            4 => f & P == 0,
            5 => f & P != 0,
            6 => f & S == 0,
            _ => f & S != 0,
        }
    }

    // ------------------------------------------------------------------
    // ALU
    // ------------------------------------------------------------------

    #[inline(always)]
    fn add8(&mut self, v: u8, carry: u8) {
        let a = self.a() as u32;
        let b = v as u32;
        let r = a + b + carry as u32;
        let f = SZ53[(r & 0xFF) as usize]
            | ((a ^ b ^ r) as u8 & H)
            | ((((a ^ b ^ 0x80) & (a ^ r)) >> 5) as u8 & P)
            | (r >> 8) as u8;
        self.af = (r as u16 & 0xFF) << 8 | f as u16;
        self.q = f;
    }

    #[inline(always)]
    fn sub8(&mut self, v: u8, carry: u8) {
        let a = self.a() as u32;
        let b = v as u32;
        let r = a.wrapping_sub(b).wrapping_sub(carry as u32);
        let f = SZ53[(r & 0xFF) as usize]
            | N
            | ((a ^ b ^ r) as u8 & H)
            | ((((a ^ b) & (a ^ r)) >> 5) as u8 & P)
            | ((r >> 8) as u8 & C);
        self.af = (r as u16 & 0xFF) << 8 | f as u16;
        self.q = f;
    }

    /// CP: like SUB without storing; X and Y come from the operand.
    #[inline(always)]
    fn cp8(&mut self, v: u8) {
        let a = self.a() as u32;
        let b = v as u32;
        let r = a.wrapping_sub(b);
        let f = (SZ53[(r & 0xFF) as usize] & (S | Z))
            | (v & (X | Y))
            | N
            | ((a ^ b ^ r) as u8 & H)
            | ((((a ^ b) & (a ^ r)) >> 5) as u8 & P)
            | ((r >> 8) as u8 & C);
        self.set_fq(f);
    }

    #[inline(always)]
    fn logic8(&mut self, r: u8, h: u8) {
        let f = SZ53P[r as usize] | h;
        self.af = (r as u16) << 8 | f as u16;
        self.q = f;
    }

    /// ADD ADC SUB SBC AND XOR OR CP by opcode bits 5-3.
    #[inline(always)]
    fn alu<const OP: u8>(&mut self, v: u8) {
        match OP {
            0 => self.add8(v, 0),
            1 => self.add8(v, self.f() & C),
            2 => self.sub8(v, 0),
            3 => self.sub8(v, self.f() & C),
            4 => self.logic8(self.a() & v, H),
            5 => self.logic8(self.a() ^ v, 0),
            6 => self.logic8(self.a() | v, 0),
            _ => self.cp8(v),
        }
    }

    #[inline(always)]
    fn inc8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        self.set_fq((self.f() & C) | INC[r as usize]);
        r
    }

    #[inline(always)]
    fn dec8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        self.set_fq((self.f() & C) | DEC[r as usize]);
        r
    }

    /// ADD HL/IX/IY,rr (the caller has spent the 7 internal T-states).
    #[inline(always)]
    fn add16(&mut self, a: u16, b: u16) -> u16 {
        let r = a as u32 + b as u32;
        self.wz = a.wrapping_add(1);
        let f = (self.f() & (S | Z | P))
            | ((r >> 8) as u8 & (X | Y))
            | (((a as u32 ^ b as u32 ^ r) >> 8) as u8 & H)
            | (r >> 16) as u8;
        self.set_fq(f);
        r as u16
    }

    #[inline(always)]
    fn adc16(&mut self, b: u16) {
        let a = self.hl as u32;
        let b = b as u32;
        let r = a + b + (self.f() & C) as u32;
        self.wz = self.hl.wrapping_add(1);
        let f = ((r >> 8) as u8 & (S | X | Y))
            | if r & 0xFFFF == 0 { Z } else { 0 }
            | (((a ^ b ^ r) >> 8) as u8 & H)
            | ((((a ^ b ^ 0x8000) & (a ^ r)) >> 13) as u8 & P)
            | (r >> 16) as u8;
        self.hl = r as u16;
        self.set_fq(f);
    }

    #[inline(always)]
    fn sbc16(&mut self, b: u16) {
        let a = self.hl as u32;
        let b = b as u32;
        let r = a.wrapping_sub(b).wrapping_sub((self.f() & C) as u32);
        self.wz = self.hl.wrapping_add(1);
        let f = ((r >> 8) as u8 & (S | X | Y))
            | if r & 0xFFFF == 0 { Z } else { 0 }
            | (((a ^ b ^ r) >> 8) as u8 & H)
            | ((((a ^ b) & (a ^ r)) >> 13) as u8 & P)
            | ((r >> 16) as u8 & C)
            | N;
        self.hl = r as u16;
        self.set_fq(f);
    }

    fn daa(&mut self) {
        let a = self.a();
        let f = self.f();
        let mut diff = 0u8;
        let mut c = f & C;
        if f & H != 0 || a & 0x0F > 9 {
            diff = 0x06;
        }
        if c != 0 || a > 0x99 {
            diff |= 0x60;
            c = C;
        }
        let (r, h) = if f & N != 0 {
            (a.wrapping_sub(diff), if f & H != 0 && a & 0x0F < 6 { H } else { 0 })
        } else {
            (a.wrapping_add(diff), if a & 0x0F > 9 { H } else { 0 })
        };
        self.set_a(r);
        self.set_fq(SZ53P[r as usize] | c | (f & N) | h);
    }

    /// SCF / CCF: X and Y = ((Q ^ F) | A), the NMOS Zilog behaviour.
    #[inline(always)]
    fn scf_ccf(&mut self, prev_q: u8, ccf: bool) {
        let f = self.f();
        let xy = ((prev_q ^ f) | self.a()) & (X | Y);
        let ch = if !ccf {
            C
        } else if f & C != 0 {
            H
        } else {
            C
        };
        self.set_fq((f & (S | Z | P)) | ch | xy);
    }

    /// CB-group rotate/shift (RLC RRC RL RR SLA SRA SLL SRL by bits 5-3).
    #[inline(always)]
    fn rot(&mut self, y: u8, v: u8) -> u8 {
        let fc = self.f() & C;
        let (r, c) = match y & 7 {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | fc, v >> 7),
            3 => (v >> 1 | fc << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | (v & 0x80), v & 1),
            6 => (v << 1 | 1, v >> 7),
            _ => (v >> 1, v & 1),
        };
        self.set_fq(SZ53P[r as usize] | c);
        r
    }

    /// Rotate/shift (00-3F), RES (80-BF) or SET (C0-FF) applied to `v`.
    #[inline(always)]
    fn cb_op(&mut self, op: u8, v: u8) -> u8 {
        let y = (op >> 3) & 7;
        match op >> 6 {
            0 => self.rot(y, v),
            2 => v & !(1 << y),
            _ => v | (1 << y),
        }
    }

    /// BIT y,v; X and Y are copied from `xy` (the operand, or the high byte
    /// of the effective address / MEMPTR for the memory forms).
    #[inline(always)]
    fn bit(&mut self, y: u8, v: u8, xy: u8) {
        let r = v & (1 << y);
        let f = (self.f() & C) | H | if r != 0 { r & S } else { Z | P } | (xy & (X | Y));
        self.set_fq(f);
    }

    // ------------------------------------------------------------------
    // Instruction groups shared by the HL/IX/IY dispatchers
    // ------------------------------------------------------------------

    #[inline(always)]
    fn op_ld_r_r<B: Bus, const I: u8, const D: u8, const R: u8>(&mut self, bus: &mut B) {
        if R == 6 {
            let a = self.addr_hl::<B, I>(bus);
            let v = bus.read(a);
            self.set_r::<HL>(D, v);
        } else if D == 6 {
            let a = self.addr_hl::<B, I>(bus);
            bus.write(a, self.get_r::<HL>(R));
        } else {
            self.set_r::<I>(D, self.get_r::<I>(R));
        }
    }

    #[inline(always)]
    fn op_ld_r_n<B: Bus, const I: u8, const R: u8>(&mut self, bus: &mut B) {
        if R != 6 {
            let n = self.imm8(bus);
            self.set_r::<I>(R, n);
        } else if I == HL {
            let n = self.imm8(bus);
            bus.write(self.hl, n);
        } else {
            // LD (IX+d),n: d and n are read, then 2 T on n's address.
            let d = self.imm8(bus);
            let n = bus.read(self.pc);
            bus.internal(self.pc, 2);
            self.pc = self.pc.wrapping_add(1);
            let a = self.xy::<I>().wrapping_add(sext(d));
            self.wz = a;
            bus.write(a, n);
        }
    }

    #[inline(always)]
    fn op_alu<B: Bus, const I: u8, const OP: u8, const R: u8>(&mut self, bus: &mut B) {
        let v = if R == 6 {
            let a = self.addr_hl::<B, I>(bus);
            bus.read(a)
        } else {
            self.get_r::<I>(R)
        };
        self.alu::<OP>(v);
    }

    #[inline(always)]
    fn op_alu_n<B: Bus, const OP: u8>(&mut self, bus: &mut B) {
        let v = self.imm8(bus);
        self.alu::<OP>(v);
    }

    #[inline(always)]
    fn op_inc<B: Bus, const I: u8, const R: u8>(&mut self, bus: &mut B) {
        if R == 6 {
            let a = self.addr_hl::<B, I>(bus);
            let v = bus.read(a);
            bus.internal(a, 1);
            let v = self.inc8(v);
            bus.write(a, v);
        } else {
            let v = self.inc8(self.get_r::<I>(R));
            self.set_r::<I>(R, v);
        }
    }

    #[inline(always)]
    fn op_dec<B: Bus, const I: u8, const R: u8>(&mut self, bus: &mut B) {
        if R == 6 {
            let a = self.addr_hl::<B, I>(bus);
            let v = bus.read(a);
            bus.internal(a, 1);
            let v = self.dec8(v);
            bus.write(a, v);
        } else {
            let v = self.dec8(self.get_r::<I>(R));
            self.set_r::<I>(R, v);
        }
    }

    #[inline(always)]
    fn op_ld_rr_nn<B: Bus, const I: u8, const RP: u8>(&mut self, bus: &mut B) {
        let v = self.imm16(bus);
        self.set_rp::<I>(RP, v);
    }

    #[inline(always)]
    fn op_inc_rr<B: Bus, const I: u8, const RP: u8>(&mut self, bus: &mut B) {
        self.idle(bus, 2);
        self.set_rp::<I>(RP, self.rp::<I>(RP).wrapping_add(1));
    }

    #[inline(always)]
    fn op_dec_rr<B: Bus, const I: u8, const RP: u8>(&mut self, bus: &mut B) {
        self.idle(bus, 2);
        self.set_rp::<I>(RP, self.rp::<I>(RP).wrapping_sub(1));
    }

    #[inline(always)]
    fn op_add_rr<B: Bus, const I: u8, const RP: u8>(&mut self, bus: &mut B) {
        self.idle(bus, 7);
        let r = self.add16(self.xy::<I>(), self.rp::<I>(RP));
        self.set_xy::<I>(r);
    }

    /// PUSH BC/DE/HL/AF (RP 3 = AF).
    #[inline(always)]
    fn op_push<B: Bus, const I: u8, const RP: u8>(&mut self, bus: &mut B) {
        self.idle(bus, 1);
        let v = if RP == 3 { self.af } else { self.rp::<I>(RP) };
        self.push(bus, v);
    }

    #[inline(always)]
    fn op_pop<B: Bus, const I: u8, const RP: u8>(&mut self, bus: &mut B) {
        let v = self.pop(bus);
        if RP == 3 {
            self.af = v;
        } else {
            self.set_rp::<I>(RP, v);
        }
    }

    #[inline(always)]
    fn op_jp<B: Bus, const CC: u8>(&mut self, bus: &mut B) {
        let nn = self.imm16(bus);
        self.wz = nn;
        if CC == 8 || self.cond::<CC>() {
            self.pc = nn;
        }
    }

    /// JR e (CC 8) / JR cc,e (CC 0-3). The displacement is always read.
    #[inline(always)]
    fn op_jr<B: Bus, const CC: u8>(&mut self, bus: &mut B) {
        let d = self.imm8(bus);
        if CC == 8 || self.cond::<CC>() {
            bus.internal(self.pc.wrapping_sub(1), 5);
            self.pc = self.pc.wrapping_add(sext(d));
            self.wz = self.pc;
        }
    }

    #[inline(always)]
    fn op_call<B: Bus, const CC: u8>(&mut self, bus: &mut B) {
        let nn = self.imm16(bus);
        self.wz = nn;
        if CC == 8 || self.cond::<CC>() {
            bus.internal(self.pc.wrapping_sub(1), 1);
            let pc = self.pc;
            self.push(bus, pc);
            self.pc = nn;
        }
    }

    #[inline(always)]
    fn op_ret_cc<B: Bus, const CC: u8>(&mut self, bus: &mut B) {
        self.idle(bus, 1);
        if self.cond::<CC>() {
            self.pc = self.pop(bus);
            self.wz = self.pc;
        }
    }

    #[inline(always)]
    fn op_rst<B: Bus, const N: u16>(&mut self, bus: &mut B) {
        self.idle(bus, 1);
        let pc = self.pc;
        self.push(bus, pc);
        self.pc = N;
        self.wz = N;
    }

    // ------------------------------------------------------------------
    // Main dispatcher (unprefixed, or DD/FD-prefixed with I = IX/IY)
    // ------------------------------------------------------------------

    fn exec<B: Bus, const I: u8>(&mut self, bus: &mut B, op: u8, prev_q: u8) {
        match op {
            0x00 => {}
            0x01 => self.op_ld_rr_nn::<B, I, 0>(bus),
            0x02 => {
                bus.write(self.bc, self.a());
                self.wz = (self.bc.wrapping_add(1) & 0x00FF) | (self.af & 0xFF00);
            }
            0x03 => self.op_inc_rr::<B, I, 0>(bus),
            0x04 => self.op_inc::<B, I, 0>(bus),
            0x05 => self.op_dec::<B, I, 0>(bus),
            0x06 => self.op_ld_r_n::<B, I, 0>(bus),
            0x07 => {
                let a = self.a().rotate_left(1);
                self.set_a(a);
                self.set_fq((self.f() & (S | Z | P)) | (a & (X | Y | C)));
            }
            0x08 => core::mem::swap(&mut self.af, &mut self.af_alt),
            0x09 => self.op_add_rr::<B, I, 0>(bus),
            0x0A => {
                self.set_a(bus.read(self.bc));
                self.wz = self.bc.wrapping_add(1);
            }
            0x0B => self.op_dec_rr::<B, I, 0>(bus),
            0x0C => self.op_inc::<B, I, 1>(bus),
            0x0D => self.op_dec::<B, I, 1>(bus),
            0x0E => self.op_ld_r_n::<B, I, 1>(bus),
            0x0F => {
                let a = self.a();
                let r = a.rotate_right(1);
                self.set_a(r);
                self.set_fq((self.f() & (S | Z | P)) | (r & (X | Y)) | (a & C));
            }

            0x10 => {
                self.idle(bus, 1);
                let d = self.imm8(bus);
                let b = self.b().wrapping_sub(1);
                self.bc = with_hi(self.bc, b);
                if b != 0 {
                    bus.internal(self.pc.wrapping_sub(1), 5);
                    self.pc = self.pc.wrapping_add(sext(d));
                    self.wz = self.pc;
                }
            }
            0x11 => self.op_ld_rr_nn::<B, I, 1>(bus),
            0x12 => {
                bus.write(self.de, self.a());
                self.wz = (self.de.wrapping_add(1) & 0x00FF) | (self.af & 0xFF00);
            }
            0x13 => self.op_inc_rr::<B, I, 1>(bus),
            0x14 => self.op_inc::<B, I, 2>(bus),
            0x15 => self.op_dec::<B, I, 2>(bus),
            0x16 => self.op_ld_r_n::<B, I, 2>(bus),
            0x17 => {
                let a = self.a();
                let r = a << 1 | (self.f() & C);
                self.set_a(r);
                self.set_fq((self.f() & (S | Z | P)) | (r & (X | Y)) | (a >> 7));
            }
            0x18 => self.op_jr::<B, 8>(bus),
            0x19 => self.op_add_rr::<B, I, 1>(bus),
            0x1A => {
                self.set_a(bus.read(self.de));
                self.wz = self.de.wrapping_add(1);
            }
            0x1B => self.op_dec_rr::<B, I, 1>(bus),
            0x1C => self.op_inc::<B, I, 3>(bus),
            0x1D => self.op_dec::<B, I, 3>(bus),
            0x1E => self.op_ld_r_n::<B, I, 3>(bus),
            0x1F => {
                let a = self.a();
                let r = a >> 1 | (self.f() & C) << 7;
                self.set_a(r);
                self.set_fq((self.f() & (S | Z | P)) | (r & (X | Y)) | (a & C));
            }

            0x20 => self.op_jr::<B, 0>(bus),
            0x21 => self.op_ld_rr_nn::<B, I, 2>(bus),
            0x22 => {
                let nn = self.imm16(bus);
                let v = self.xy::<I>();
                self.write16(bus, nn, v);
                self.wz = nn.wrapping_add(1);
            }
            0x23 => self.op_inc_rr::<B, I, 2>(bus),
            0x24 => self.op_inc::<B, I, 4>(bus),
            0x25 => self.op_dec::<B, I, 4>(bus),
            0x26 => self.op_ld_r_n::<B, I, 4>(bus),
            0x27 => self.daa(),
            0x28 => self.op_jr::<B, 1>(bus),
            0x29 => self.op_add_rr::<B, I, 2>(bus),
            0x2A => {
                let nn = self.imm16(bus);
                let v = self.read16(bus, nn);
                self.set_xy::<I>(v);
                self.wz = nn.wrapping_add(1);
            }
            0x2B => self.op_dec_rr::<B, I, 2>(bus),
            0x2C => self.op_inc::<B, I, 5>(bus),
            0x2D => self.op_dec::<B, I, 5>(bus),
            0x2E => self.op_ld_r_n::<B, I, 5>(bus),
            0x2F => {
                let a = !self.a();
                self.set_a(a);
                self.set_fq((self.f() & (S | Z | P | C)) | H | N | (a & (X | Y)));
            }

            0x30 => self.op_jr::<B, 2>(bus),
            0x31 => self.op_ld_rr_nn::<B, I, 3>(bus),
            0x32 => {
                let nn = self.imm16(bus);
                bus.write(nn, self.a());
                self.wz = (nn.wrapping_add(1) & 0x00FF) | (self.af & 0xFF00);
            }
            0x33 => self.op_inc_rr::<B, I, 3>(bus),
            0x34 => self.op_inc::<B, I, 6>(bus),
            0x35 => self.op_dec::<B, I, 6>(bus),
            0x36 => self.op_ld_r_n::<B, I, 6>(bus),
            0x37 => self.scf_ccf(prev_q, false),
            0x38 => self.op_jr::<B, 3>(bus),
            0x39 => self.op_add_rr::<B, I, 3>(bus),
            0x3A => {
                let nn = self.imm16(bus);
                self.set_a(bus.read(nn));
                self.wz = nn.wrapping_add(1);
            }
            0x3B => self.op_dec_rr::<B, I, 3>(bus),
            0x3C => self.op_inc::<B, I, 7>(bus),
            0x3D => self.op_dec::<B, I, 7>(bus),
            0x3E => self.op_ld_r_n::<B, I, 7>(bus),
            0x3F => self.scf_ccf(prev_q, true),

            0x40 => {}
            0x41 => self.op_ld_r_r::<B, I, 0, 1>(bus),
            0x42 => self.op_ld_r_r::<B, I, 0, 2>(bus),
            0x43 => self.op_ld_r_r::<B, I, 0, 3>(bus),
            0x44 => self.op_ld_r_r::<B, I, 0, 4>(bus),
            0x45 => self.op_ld_r_r::<B, I, 0, 5>(bus),
            0x46 => self.op_ld_r_r::<B, I, 0, 6>(bus),
            0x47 => self.op_ld_r_r::<B, I, 0, 7>(bus),
            0x48 => self.op_ld_r_r::<B, I, 1, 0>(bus),
            0x49 => {}
            0x4A => self.op_ld_r_r::<B, I, 1, 2>(bus),
            0x4B => self.op_ld_r_r::<B, I, 1, 3>(bus),
            0x4C => self.op_ld_r_r::<B, I, 1, 4>(bus),
            0x4D => self.op_ld_r_r::<B, I, 1, 5>(bus),
            0x4E => self.op_ld_r_r::<B, I, 1, 6>(bus),
            0x4F => self.op_ld_r_r::<B, I, 1, 7>(bus),
            0x50 => self.op_ld_r_r::<B, I, 2, 0>(bus),
            0x51 => self.op_ld_r_r::<B, I, 2, 1>(bus),
            0x52 => {}
            0x53 => self.op_ld_r_r::<B, I, 2, 3>(bus),
            0x54 => self.op_ld_r_r::<B, I, 2, 4>(bus),
            0x55 => self.op_ld_r_r::<B, I, 2, 5>(bus),
            0x56 => self.op_ld_r_r::<B, I, 2, 6>(bus),
            0x57 => self.op_ld_r_r::<B, I, 2, 7>(bus),
            0x58 => self.op_ld_r_r::<B, I, 3, 0>(bus),
            0x59 => self.op_ld_r_r::<B, I, 3, 1>(bus),
            0x5A => self.op_ld_r_r::<B, I, 3, 2>(bus),
            0x5B => {}
            0x5C => self.op_ld_r_r::<B, I, 3, 4>(bus),
            0x5D => self.op_ld_r_r::<B, I, 3, 5>(bus),
            0x5E => self.op_ld_r_r::<B, I, 3, 6>(bus),
            0x5F => self.op_ld_r_r::<B, I, 3, 7>(bus),
            0x60 => self.op_ld_r_r::<B, I, 4, 0>(bus),
            0x61 => self.op_ld_r_r::<B, I, 4, 1>(bus),
            0x62 => self.op_ld_r_r::<B, I, 4, 2>(bus),
            0x63 => self.op_ld_r_r::<B, I, 4, 3>(bus),
            0x64 => {}
            0x65 => self.op_ld_r_r::<B, I, 4, 5>(bus),
            0x66 => self.op_ld_r_r::<B, I, 4, 6>(bus),
            0x67 => self.op_ld_r_r::<B, I, 4, 7>(bus),
            0x68 => self.op_ld_r_r::<B, I, 5, 0>(bus),
            0x69 => self.op_ld_r_r::<B, I, 5, 1>(bus),
            0x6A => self.op_ld_r_r::<B, I, 5, 2>(bus),
            0x6B => self.op_ld_r_r::<B, I, 5, 3>(bus),
            0x6C => self.op_ld_r_r::<B, I, 5, 4>(bus),
            0x6D => {}
            0x6E => self.op_ld_r_r::<B, I, 5, 6>(bus),
            0x6F => self.op_ld_r_r::<B, I, 5, 7>(bus),
            0x70 => self.op_ld_r_r::<B, I, 6, 0>(bus),
            0x71 => self.op_ld_r_r::<B, I, 6, 1>(bus),
            0x72 => self.op_ld_r_r::<B, I, 6, 2>(bus),
            0x73 => self.op_ld_r_r::<B, I, 6, 3>(bus),
            0x74 => self.op_ld_r_r::<B, I, 6, 4>(bus),
            0x75 => self.op_ld_r_r::<B, I, 6, 5>(bus),
            // HALT: PC already points past it; NOP M1 cycles follow.
            0x76 => self.halted = true,
            0x77 => self.op_ld_r_r::<B, I, 6, 7>(bus),
            0x78 => self.op_ld_r_r::<B, I, 7, 0>(bus),
            0x79 => self.op_ld_r_r::<B, I, 7, 1>(bus),
            0x7A => self.op_ld_r_r::<B, I, 7, 2>(bus),
            0x7B => self.op_ld_r_r::<B, I, 7, 3>(bus),
            0x7C => self.op_ld_r_r::<B, I, 7, 4>(bus),
            0x7D => self.op_ld_r_r::<B, I, 7, 5>(bus),
            0x7E => self.op_ld_r_r::<B, I, 7, 6>(bus),
            0x7F => {}

            0x80 => self.op_alu::<B, I, 0, 0>(bus),
            0x81 => self.op_alu::<B, I, 0, 1>(bus),
            0x82 => self.op_alu::<B, I, 0, 2>(bus),
            0x83 => self.op_alu::<B, I, 0, 3>(bus),
            0x84 => self.op_alu::<B, I, 0, 4>(bus),
            0x85 => self.op_alu::<B, I, 0, 5>(bus),
            0x86 => self.op_alu::<B, I, 0, 6>(bus),
            0x87 => self.op_alu::<B, I, 0, 7>(bus),
            0x88 => self.op_alu::<B, I, 1, 0>(bus),
            0x89 => self.op_alu::<B, I, 1, 1>(bus),
            0x8A => self.op_alu::<B, I, 1, 2>(bus),
            0x8B => self.op_alu::<B, I, 1, 3>(bus),
            0x8C => self.op_alu::<B, I, 1, 4>(bus),
            0x8D => self.op_alu::<B, I, 1, 5>(bus),
            0x8E => self.op_alu::<B, I, 1, 6>(bus),
            0x8F => self.op_alu::<B, I, 1, 7>(bus),
            0x90 => self.op_alu::<B, I, 2, 0>(bus),
            0x91 => self.op_alu::<B, I, 2, 1>(bus),
            0x92 => self.op_alu::<B, I, 2, 2>(bus),
            0x93 => self.op_alu::<B, I, 2, 3>(bus),
            0x94 => self.op_alu::<B, I, 2, 4>(bus),
            0x95 => self.op_alu::<B, I, 2, 5>(bus),
            0x96 => self.op_alu::<B, I, 2, 6>(bus),
            0x97 => self.op_alu::<B, I, 2, 7>(bus),
            0x98 => self.op_alu::<B, I, 3, 0>(bus),
            0x99 => self.op_alu::<B, I, 3, 1>(bus),
            0x9A => self.op_alu::<B, I, 3, 2>(bus),
            0x9B => self.op_alu::<B, I, 3, 3>(bus),
            0x9C => self.op_alu::<B, I, 3, 4>(bus),
            0x9D => self.op_alu::<B, I, 3, 5>(bus),
            0x9E => self.op_alu::<B, I, 3, 6>(bus),
            0x9F => self.op_alu::<B, I, 3, 7>(bus),
            0xA0 => self.op_alu::<B, I, 4, 0>(bus),
            0xA1 => self.op_alu::<B, I, 4, 1>(bus),
            0xA2 => self.op_alu::<B, I, 4, 2>(bus),
            0xA3 => self.op_alu::<B, I, 4, 3>(bus),
            0xA4 => self.op_alu::<B, I, 4, 4>(bus),
            0xA5 => self.op_alu::<B, I, 4, 5>(bus),
            0xA6 => self.op_alu::<B, I, 4, 6>(bus),
            0xA7 => self.op_alu::<B, I, 4, 7>(bus),
            0xA8 => self.op_alu::<B, I, 5, 0>(bus),
            0xA9 => self.op_alu::<B, I, 5, 1>(bus),
            0xAA => self.op_alu::<B, I, 5, 2>(bus),
            0xAB => self.op_alu::<B, I, 5, 3>(bus),
            0xAC => self.op_alu::<B, I, 5, 4>(bus),
            0xAD => self.op_alu::<B, I, 5, 5>(bus),
            0xAE => self.op_alu::<B, I, 5, 6>(bus),
            0xAF => self.op_alu::<B, I, 5, 7>(bus),
            0xB0 => self.op_alu::<B, I, 6, 0>(bus),
            0xB1 => self.op_alu::<B, I, 6, 1>(bus),
            0xB2 => self.op_alu::<B, I, 6, 2>(bus),
            0xB3 => self.op_alu::<B, I, 6, 3>(bus),
            0xB4 => self.op_alu::<B, I, 6, 4>(bus),
            0xB5 => self.op_alu::<B, I, 6, 5>(bus),
            0xB6 => self.op_alu::<B, I, 6, 6>(bus),
            0xB7 => self.op_alu::<B, I, 6, 7>(bus),
            0xB8 => self.op_alu::<B, I, 7, 0>(bus),
            0xB9 => self.op_alu::<B, I, 7, 1>(bus),
            0xBA => self.op_alu::<B, I, 7, 2>(bus),
            0xBB => self.op_alu::<B, I, 7, 3>(bus),
            0xBC => self.op_alu::<B, I, 7, 4>(bus),
            0xBD => self.op_alu::<B, I, 7, 5>(bus),
            0xBE => self.op_alu::<B, I, 7, 6>(bus),
            0xBF => self.op_alu::<B, I, 7, 7>(bus),

            0xC0 => self.op_ret_cc::<B, 0>(bus),
            0xC1 => self.op_pop::<B, I, 0>(bus),
            0xC2 => self.op_jp::<B, 0>(bus),
            0xC3 => self.op_jp::<B, 8>(bus),
            0xC4 => self.op_call::<B, 0>(bus),
            0xC5 => self.op_push::<B, I, 0>(bus),
            0xC6 => self.op_alu_n::<B, 0>(bus),
            0xC7 => self.op_rst::<B, 0x00>(bus),
            0xC8 => self.op_ret_cc::<B, 1>(bus),
            0xC9 => {
                self.pc = self.pop(bus);
                self.wz = self.pc;
            }
            0xCA => self.op_jp::<B, 1>(bus),
            0xCB => {
                if I == HL {
                    self.exec_cb(bus)
                } else {
                    self.exec_xycb::<B, I>(bus)
                }
            }
            0xCC => self.op_call::<B, 1>(bus),
            0xCD => self.op_call::<B, 8>(bus),
            0xCE => self.op_alu_n::<B, 1>(bus),
            0xCF => self.op_rst::<B, 0x08>(bus),

            0xD0 => self.op_ret_cc::<B, 2>(bus),
            0xD1 => self.op_pop::<B, I, 1>(bus),
            0xD2 => self.op_jp::<B, 2>(bus),
            0xD3 => {
                let n = self.imm8(bus);
                let a = self.a();
                bus.output(word(n, a), a);
                self.wz = word(n.wrapping_add(1), a);
            }
            0xD4 => self.op_call::<B, 2>(bus),
            0xD5 => self.op_push::<B, I, 1>(bus),
            0xD6 => self.op_alu_n::<B, 2>(bus),
            0xD7 => self.op_rst::<B, 0x10>(bus),
            0xD8 => self.op_ret_cc::<B, 3>(bus),
            0xD9 => {
                core::mem::swap(&mut self.bc, &mut self.bc_alt);
                core::mem::swap(&mut self.de, &mut self.de_alt);
                core::mem::swap(&mut self.hl, &mut self.hl_alt);
            }
            0xDA => self.op_jp::<B, 3>(bus),
            0xDB => {
                let port = word(self.imm8(bus), self.a());
                let v = bus.input(port);
                self.set_a(v);
                self.wz = port.wrapping_add(1);
            }
            0xDC => self.op_call::<B, 3>(bus),
            0xDD => self.exec_prefix(bus, IX),
            0xDE => self.op_alu_n::<B, 3>(bus),
            0xDF => self.op_rst::<B, 0x18>(bus),

            0xE0 => self.op_ret_cc::<B, 4>(bus),
            0xE1 => self.op_pop::<B, I, 2>(bus),
            0xE2 => self.op_jp::<B, 4>(bus),
            0xE3 => {
                let sp = self.sp;
                let l = bus.read(sp);
                let h = bus.read(sp.wrapping_add(1));
                bus.internal(sp.wrapping_add(1), 1);
                let v = self.xy::<I>();
                bus.write(sp.wrapping_add(1), hi(v));
                bus.write(sp, lo(v));
                bus.internal(sp, 2);
                self.wz = word(l, h);
                self.set_xy::<I>(self.wz);
            }
            0xE4 => self.op_call::<B, 4>(bus),
            0xE5 => self.op_push::<B, I, 2>(bus),
            0xE6 => self.op_alu_n::<B, 4>(bus),
            0xE7 => self.op_rst::<B, 0x20>(bus),
            0xE8 => self.op_ret_cc::<B, 5>(bus),
            0xE9 => self.pc = self.xy::<I>(),
            0xEA => self.op_jp::<B, 5>(bus),
            // EX DE,HL is not affected by DD/FD.
            0xEB => core::mem::swap(&mut self.de, &mut self.hl),
            0xEC => self.op_call::<B, 5>(bus),
            0xED => self.exec_ed(bus),
            0xEE => self.op_alu_n::<B, 5>(bus),
            0xEF => self.op_rst::<B, 0x28>(bus),

            0xF0 => self.op_ret_cc::<B, 6>(bus),
            0xF1 => self.op_pop::<B, I, 3>(bus),
            0xF2 => self.op_jp::<B, 6>(bus),
            0xF3 => {
                self.iff1 = false;
                self.iff2 = false;
            }
            0xF4 => self.op_call::<B, 6>(bus),
            0xF5 => self.op_push::<B, I, 3>(bus),
            0xF6 => self.op_alu_n::<B, 6>(bus),
            0xF7 => self.op_rst::<B, 0x30>(bus),
            0xF8 => self.op_ret_cc::<B, 7>(bus),
            0xF9 => {
                self.idle(bus, 2);
                self.sp = self.xy::<I>();
            }
            0xFA => self.op_jp::<B, 7>(bus),
            0xFB => {
                self.iff1 = true;
                self.iff2 = true;
                self.ei_pending = true;
            }
            0xFC => self.op_call::<B, 7>(bus),
            0xFD => self.exec_prefix(bus, IY),
            0xFE => self.op_alu_n::<B, 7>(bus),
            0xFF => self.op_rst::<B, 0x38>(bus),
        }
    }

    /// After a DD/FD prefix M1: fetch the next opcode. Further DD/FD
    /// prefixes make the previous one a 4 T NOP (the last one wins); the
    /// whole chain runs inside one `step`, so no interrupt is accepted
    /// before the instruction completes. The prefix resets Q.
    #[inline(never)]
    fn exec_prefix<B: Bus>(&mut self, bus: &mut B, mut idx: u8) {
        let mut chain = 1;
        loop {
            let op = self.fetch_op(bus);
            match op {
                0xDD => idx = IX,
                0xFD => idx = IY,
                // DD ED xx: the prefix is ignored.
                0xED => return self.exec_ed(bus),
                _ => {
                    return if idx == IX {
                        self.exec::<B, IX>(bus, op, 0)
                    } else {
                        self.exec::<B, IY>(bus, op, 0)
                    };
                }
            }
            chain += 1;
            if chain >= PREFIX_LIMIT {
                self.ei_pending = true;
                return;
            }
        }
    }

    // ------------------------------------------------------------------
    // CB and DD CB / FD CB
    // ------------------------------------------------------------------

    #[inline(never)]
    fn exec_cb<B: Bus>(&mut self, bus: &mut B) {
        let op = self.fetch_op(bus);
        let r = op & 7;
        let y = (op >> 3) & 7;
        if r == 6 {
            let a = self.hl;
            let v = bus.read(a);
            bus.internal(a, 1);
            if op >> 6 == 1 {
                // BIT n,(HL): X/Y from the high byte of MEMPTR.
                self.bit(y, v, hi(self.wz));
            } else {
                let v = self.cb_op(op, v);
                bus.write(a, v);
            }
        } else {
            let v = self.get_r::<HL>(r);
            if op >> 6 == 1 {
                self.bit(y, v, v);
            } else {
                let v = self.cb_op(op, v);
                self.set_r::<HL>(r, v);
            }
        }
    }

    /// DD CB d op / FD CB d op. The displacement and the opcode are ordinary
    /// memory reads (no M1, no R increment).
    #[inline(never)]
    fn exec_xycb<B: Bus, const I: u8>(&mut self, bus: &mut B) {
        let d = self.imm8(bus);
        let op = bus.read(self.pc);
        bus.internal(self.pc, 2);
        self.pc = self.pc.wrapping_add(1);
        let a = self.xy::<I>().wrapping_add(sext(d));
        self.wz = a;
        let v = bus.read(a);
        bus.internal(a, 1);
        if op >> 6 == 1 {
            // BIT n,(IX+d), all eight register encodings.
            self.bit((op >> 3) & 7, v, hi(a));
            return;
        }
        let v = self.cb_op(op, v);
        bus.write(a, v);
        // Undocumented: the result is also copied to the register.
        self.set_r::<HL>(op & 7, v);
    }

    // ------------------------------------------------------------------
    // ED
    // ------------------------------------------------------------------

    #[inline(never)]
    fn exec_ed<B: Bus>(&mut self, bus: &mut B) {
        let op = self.fetch_op(bus);
        match op {
            0x40 => self.ed_in::<B, 0>(bus),
            0x48 => self.ed_in::<B, 1>(bus),
            0x50 => self.ed_in::<B, 2>(bus),
            0x58 => self.ed_in::<B, 3>(bus),
            0x60 => self.ed_in::<B, 4>(bus),
            0x68 => self.ed_in::<B, 5>(bus),
            0x70 => self.ed_in::<B, 6>(bus), // IN F,(C): flags only
            0x78 => self.ed_in::<B, 7>(bus),

            0x41 => self.ed_out::<B, 0>(bus),
            0x49 => self.ed_out::<B, 1>(bus),
            0x51 => self.ed_out::<B, 2>(bus),
            0x59 => self.ed_out::<B, 3>(bus),
            0x61 => self.ed_out::<B, 4>(bus),
            0x69 => self.ed_out::<B, 5>(bus),
            0x71 => self.ed_out::<B, 6>(bus), // OUT (C),0 (NMOS)
            0x79 => self.ed_out::<B, 7>(bus),

            0x42 | 0x52 | 0x62 | 0x72 => {
                self.idle(bus, 7);
                self.sbc16(self.rp::<HL>(op >> 4));
            }
            0x4A | 0x5A | 0x6A | 0x7A => {
                self.idle(bus, 7);
                self.adc16(self.rp::<HL>(op >> 4));
            }
            0x43 | 0x53 | 0x63 | 0x73 => {
                let nn = self.imm16(bus);
                let v = self.rp::<HL>(op >> 4);
                self.write16(bus, nn, v);
                self.wz = nn.wrapping_add(1);
            }
            0x4B | 0x5B | 0x6B | 0x7B => {
                let nn = self.imm16(bus);
                let v = self.read16(bus, nn);
                self.set_rp::<HL>(op >> 4, v);
                self.wz = nn.wrapping_add(1);
            }

            // NEG and its mirrors
            0x44 | 0x4C | 0x54 | 0x5C | 0x64 | 0x6C | 0x74 | 0x7C => {
                let v = self.a();
                self.set_a(0);
                self.sub8(v, 0);
            }
            // RETN / RETI and mirrors: all copy IFF2 to IFF1.
            0x45 | 0x4D | 0x55 | 0x5D | 0x65 | 0x6D | 0x75 | 0x7D => {
                self.iff1 = self.iff2;
                self.pc = self.pop(bus);
                self.wz = self.pc;
            }
            // IM n (ED 4E / 6E act as IM 0 on the NMOS part)
            0x46 | 0x4E | 0x66 | 0x6E => self.im = 0,
            0x56 | 0x76 => self.im = 1,
            0x5E | 0x7E => self.im = 2,

            0x47 => {
                self.idle(bus, 1);
                self.i = self.a();
            }
            0x4F => {
                self.idle(bus, 1);
                self.r = self.a();
            }
            0x57 | 0x5F => {
                self.idle(bus, 1);
                let v = if op == 0x57 { self.i } else { self.r };
                self.set_a(v);
                let pv = if self.iff2 { P } else { 0 };
                self.set_fq((self.f() & C) | SZ53[v as usize] | pv);
                self.ld_a_ir = true;
            }
            0x67 => {
                // RRD
                let a = self.hl;
                let v = bus.read(a);
                bus.internal(a, 4);
                let acc = self.a();
                bus.write(a, acc << 4 | v >> 4);
                let acc = (acc & 0xF0) | (v & 0x0F);
                self.set_a(acc);
                self.set_fq((self.f() & C) | SZ53P[acc as usize]);
                self.wz = a.wrapping_add(1);
            }
            0x6F => {
                // RLD
                let a = self.hl;
                let v = bus.read(a);
                bus.internal(a, 4);
                let acc = self.a();
                bus.write(a, v << 4 | (acc & 0x0F));
                let acc = (acc & 0xF0) | v >> 4;
                self.set_a(acc);
                self.set_fq((self.f() & C) | SZ53P[acc as usize]);
                self.wz = a.wrapping_add(1);
            }

            0xA0 => self.ed_ld::<B, false, false>(bus),
            0xA8 => self.ed_ld::<B, true, false>(bus),
            0xB0 => self.ed_ld::<B, false, true>(bus),
            0xB8 => self.ed_ld::<B, true, true>(bus),
            0xA1 => self.ed_cp::<B, false, false>(bus),
            0xA9 => self.ed_cp::<B, true, false>(bus),
            0xB1 => self.ed_cp::<B, false, true>(bus),
            0xB9 => self.ed_cp::<B, true, true>(bus),
            0xA2 => self.ed_ini::<B, false, false>(bus),
            0xAA => self.ed_ini::<B, true, false>(bus),
            0xB2 => self.ed_ini::<B, false, true>(bus),
            0xBA => self.ed_ini::<B, true, true>(bus),
            0xA3 => self.ed_outi::<B, false, false>(bus),
            0xAB => self.ed_outi::<B, true, false>(bus),
            0xB3 => self.ed_outi::<B, false, true>(bus),
            0xBB => self.ed_outi::<B, true, true>(bus),

            // ED 00-3F, 77, 7F, 80-9F, A4-A7, AC-AF, B4-B7, BC-FF: 8 T NOPs
            _ => {}
        }
    }

    #[inline(always)]
    fn ed_in<B: Bus, const R: u8>(&mut self, bus: &mut B) {
        let v = bus.input(self.bc);
        self.wz = self.bc.wrapping_add(1);
        self.set_fq((self.f() & C) | SZ53P[v as usize]);
        self.set_r::<HL>(R, v);
    }

    #[inline(always)]
    fn ed_out<B: Bus, const R: u8>(&mut self, bus: &mut B) {
        bus.output(self.bc, self.get_r::<HL>(R));
        self.wz = self.bc.wrapping_add(1);
    }

    /// The repeat step of LDIR & co: 5 internal T-states on `addr`, PC back
    /// to the instruction, MEMPTR = PC + 1, and (2018 research) X/Y taken
    /// from the high byte of PC.
    #[inline(always)]
    fn block_repeat<B: Bus>(&mut self, bus: &mut B, addr: u16, f: u8) -> u8 {
        bus.internal(addr, 5);
        self.pc = self.pc.wrapping_sub(2);
        self.wz = self.pc.wrapping_add(1);
        (f & !(X | Y)) | (hi(self.pc) & (X | Y))
    }

    /// LDI / LDD / LDIR / LDDR
    #[inline(always)]
    fn ed_ld<B: Bus, const DEC: bool, const REP: bool>(&mut self, bus: &mut B) {
        let v = bus.read(self.hl);
        let de = self.de;
        bus.write(de, v);
        bus.internal(de, 2);
        if DEC {
            self.hl = self.hl.wrapping_sub(1);
            self.de = de.wrapping_sub(1);
        } else {
            self.hl = self.hl.wrapping_add(1);
            self.de = de.wrapping_add(1);
        }
        self.bc = self.bc.wrapping_sub(1);
        let n = v.wrapping_add(self.a());
        let mut f = (self.f() & (S | Z | C))
            | if self.bc != 0 { P } else { 0 }
            | (n & X)
            | ((n << 4) & Y);
        if REP && self.bc != 0 {
            f = self.block_repeat(bus, de, f);
        }
        self.set_fq(f);
    }

    /// CPI / CPD / CPIR / CPDR
    #[inline(always)]
    fn ed_cp<B: Bus, const DEC: bool, const REP: bool>(&mut self, bus: &mut B) {
        let hl = self.hl;
        let v = bus.read(hl);
        bus.internal(hl, 5);
        let a = self.a();
        let r = a.wrapping_sub(v);
        let h = (a ^ v ^ r) & H;
        let n = r.wrapping_sub(h >> 4);
        if DEC {
            self.hl = hl.wrapping_sub(1);
            self.wz = self.wz.wrapping_sub(1);
        } else {
            self.hl = hl.wrapping_add(1);
            self.wz = self.wz.wrapping_add(1);
        }
        self.bc = self.bc.wrapping_sub(1);
        let mut f = (self.f() & C)
            | N
            | (r & S)
            | if r == 0 { Z } else { 0 }
            | h
            | if self.bc != 0 { P } else { 0 }
            | (n & X)
            | ((n << 4) & Y);
        if REP && self.bc != 0 && r != 0 {
            f = self.block_repeat(bus, hl, f);
        }
        self.set_fq(f);
    }

    /// Flags of INI/IND/OUTI/OUTD: `v` is the byte transferred, `k` the
    /// 9-bit sum (v + C±1, or v + L).
    #[inline(always)]
    fn io_block_flags(&self, v: u8, k: u16) -> u8 {
        let b = self.b();
        SZ53[b as usize]
            | ((v >> 6) & N)
            | if k > 0xFF { H | C } else { 0 }
            | parity((k as u8 & 7) ^ b)
    }

    /// Extra flag changes when INIR/INDR/OTIR/OTDR repeat (D. Banks, 2018):
    /// H and P/V reflect the B increment/decrement the ALU performs while
    /// PC is being rewound.
    #[inline(always)]
    fn io_repeat_flags(&self, mut f: u8, v: u8) -> u8 {
        let b = self.b();
        if f & C != 0 {
            f &= !H;
            if v & 0x80 != 0 {
                f ^= parity(b.wrapping_sub(1) & 7) ^ P;
                if b & 0x0F == 0x00 {
                    f |= H;
                }
            } else {
                f ^= parity(b.wrapping_add(1) & 7) ^ P;
                if b & 0x0F == 0x0F {
                    f |= H;
                }
            }
        } else {
            f ^= parity(b & 7) ^ P;
        }
        f
    }

    /// INI / IND / INIR / INDR
    #[inline(always)]
    fn ed_ini<B: Bus, const DEC: bool, const REP: bool>(&mut self, bus: &mut B) {
        self.idle(bus, 1);
        let v = bus.input(self.bc);
        let (wz, c) = if DEC {
            (self.bc.wrapping_sub(1), self.c().wrapping_sub(1))
        } else {
            (self.bc.wrapping_add(1), self.c().wrapping_add(1))
        };
        self.wz = wz;
        self.bc = self.bc.wrapping_sub(0x100);
        let hl = self.hl;
        bus.write(hl, v);
        self.hl = if DEC { hl.wrapping_sub(1) } else { hl.wrapping_add(1) };
        let mut f = self.io_block_flags(v, v as u16 + c as u16);
        if REP && self.b() != 0 {
            f = self.block_repeat(bus, hl, f);
            f = self.io_repeat_flags(f, v);
        }
        self.set_fq(f);
    }

    /// OUTI / OUTD / OTIR / OTDR (B is decremented before the output)
    #[inline(always)]
    fn ed_outi<B: Bus, const DEC: bool, const REP: bool>(&mut self, bus: &mut B) {
        self.idle(bus, 1);
        let v = bus.read(self.hl);
        self.bc = self.bc.wrapping_sub(0x100);
        bus.output(self.bc, v);
        if DEC {
            self.hl = self.hl.wrapping_sub(1);
            self.wz = self.bc.wrapping_sub(1);
        } else {
            self.hl = self.hl.wrapping_add(1);
            self.wz = self.bc.wrapping_add(1);
        }
        let mut f = self.io_block_flags(v, v as u16 + self.l() as u16);
        if REP && self.b() != 0 {
            f = self.block_repeat(bus, self.bc, f);
            f = self.io_repeat_flags(f, v);
        }
        self.set_fq(f);
    }
}
