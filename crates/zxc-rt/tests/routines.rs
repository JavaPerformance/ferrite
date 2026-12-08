//! Every runtime helper on the Z80 core against the IR's reference
//! semantics (zxc_ir::eval_bin), over edge cases and random operands; and
//! every contract against the assembled code with the static checker.

use z80::{Bus, Z80};
use zxc_ir::{BinOp, Ty, eval_bin};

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

const RET: u16 = 0xFFF0;
const HEAP: u16 = 0xC000;
const HEAP_SIZE: u16 = 4768;

struct Rt {
    asm: z80_asm::Assembly,
    bus: Flat,
    cpu: Z80,
}

impl Rt {
    fn new() -> Rt {
        Rt::with(false)
    }

    /// All modules (the rom start-up) at $8000; the heap at HEAP.
    fn with(checks: bool) -> Rt {
        let mut src = format!(
            "__ZXC_CHECKS equ {}\n__zxc_heap equ ${HEAP:04X}\n__zxc_heap_end equ ${:04X}\n  org $8000\n_main: ret\n",
            checks as u8,
            HEAP + HEAP_SIZE
        );
        src.push_str("__zxc_bss:\n");
        for (_, label, n) in zxc_rt::BSS {
            src.push_str(&format!("{label}: ds {n}\n"));
        }
        src.push_str("__zxc_bss_end:\n");
        // The compiled program's DATA table (bdata): empty.
        src.push_str("__zxc_data: db 0\n__zxc_data_ptr: dw __zxc_data\n");
        // BASIC graphics (bgfx): the Kit's pixel module, as the driver links it.
        src.push_str("__ZXC_GYMAX equ 191\nGX_GUARD equ 64\nscr_hi: db $40\n        align 256\nGX_TAB: ds 1280\n");
        src.push_str(zxc_rt::KIT_PIXEL);
        src.push('\n');
        for m in zxc_rt::MODULES.iter().filter(|m| !zxc_rt::is_variant(m.name)) {
            src.push_str(m.source);
            src.push('\n');
        }
        let asm = z80_asm::assemble(&src).unwrap_or_else(|e| panic!("{e:?}"));
        let mut mem = vec![0u8; 65536];
        for (a, b) in &asm.chunks {
            mem[*a as usize..*a as usize + b.len()].copy_from_slice(b);
        }
        Rt { asm, bus: Flat { mem, t: 0 }, cpu: Z80::new() }
    }

    fn sym(&self, n: &str) -> u16 {
        self.asm.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"))
    }

    /// Call `name` with registers set by `f`; returns the T-states.
    fn call(&mut self, name: &str, f: impl FnOnce(&mut Z80)) -> u64 {
        let pc = self.sym(name);
        self.cpu.sp = 0xFF00;
        self.cpu.sp -= 2;
        self.bus.mem[self.cpu.sp as usize] = RET as u8;
        self.bus.mem[self.cpu.sp as usize + 1] = (RET >> 8) as u8;
        self.cpu.pc = pc;
        self.cpu.iy = 0x5C3A;
        self.cpu.ix = 0x1234;
        f(&mut self.cpu);
        let t0 = self.bus.t;
        let mut n = 0;
        while self.cpu.pc != RET {
            self.cpu.step(&mut self.bus);
            n += 1;
            assert!(n < 1_000_000, "{name} does not return");
        }
        assert_eq!(self.cpu.sp, 0xFF00, "{name}: stack balanced");
        assert_eq!((self.cpu.ix, self.cpu.iy), (0x1234, 0x5C3A), "{name}: IX/IY kept");
        self.bus.t - t0
    }

    /// Call `name` until it returns (Ok) or reaches `stop` (Err).
    fn call_or_stop(&mut self, name: &str, stop: u16, f: impl FnOnce(&mut Z80)) -> Result<(), ()> {
        let pc = self.sym(name);
        self.cpu.sp = 0xFEFE;
        self.bus.mem[0xFEFE] = RET as u8;
        self.bus.mem[0xFEFF] = (RET >> 8) as u8;
        self.cpu.pc = pc;
        f(&mut self.cpu);
        let mut n = 0;
        while self.cpu.pc != RET {
            if self.cpu.pc == stop {
                return Err(());
            }
            self.cpu.step(&mut self.bus);
            n += 1;
            assert!(n < 1_000_000, "{name} does not return");
        }
        Ok(())
    }

    fn w32(&mut self, at: &str, v: u32) {
        let a = self.sym(at) as usize;
        self.bus.mem[a..a + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn r32(&self, at: &str) -> u32 {
        let a = self.sym(at) as usize;
        u32::from_le_bytes(self.bus.mem[a..a + 4].try_into().unwrap())
    }
}

fn samples16() -> Vec<u16> {
    let mut v = vec![0, 1, 2, 3, 7, 0x7F, 0x80, 0xFF, 0x100, 0x7FFF, 0x8000, 0x8001, 0xFFFE, 0xFFFF, 1000, 12345];
    let mut x: u32 = 0x9E37_79B9;
    for _ in 0..60 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        v.push(x as u16);
        v.push((x >> 16) as u16 & 0xFF);
    }
    v
}

fn samples32() -> Vec<u32> {
    let mut v = vec![0, 1, 2, 7, 0xFF, 0xFFFF, 0x10000, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF, 0xFFFF_FFFE, 100_000, 3, 0xFFFF_8000, 0xFFFF_F000, 0x7FFF, 0x8000, 0xFFFF_7FFF, 0x1000, 0xFFFF_C123];
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    for _ in 0..40 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.push(x as u32);
        v.push((x >> 40) as u32 & 0xFFFF);
    }
    v
}

/// `__zxc_utoa16` (every 16-bit value) and `__zxc_utoa` (16-bit values
/// take the same path; 32-bit samples): the digits, how many, where.
#[test]
fn decimal_conversion() {
    let mut rt = Rt::new();
    let digits = |rt: &Rt| -> String {
        let (p, n) = (rt.cpu.hl as usize, (rt.cpu.bc >> 8) as usize);
        assert_eq!(p + n, rt.sym("__zxc_num_buf") as usize + 10, "the digits end the buffer");
        String::from_utf8(rt.bus.mem[p..p + n].to_vec()).unwrap()
    };
    let mut worst = 0;
    for v in 0..=0xFFFFu32 {
        let t = rt.call("__zxc_utoa16", |c| c.hl = v as u16);
        worst = worst.max(t);
        assert_eq!(digits(&rt), v.to_string(), "utoa16 {v}");
    }
    for v in samples32().into_iter().chain([65535, 65536, 99999, 4_294_967_295]) {
        rt.call("__zxc_utoa", |c| {
            c.hl = v as u16;
            c.de = (v >> 16) as u16;
        });
        assert_eq!(digits(&rt), v.to_string(), "utoa {v}");
    }
    assert!(worst < 1400, "utoa16 takes up to {worst} T");
}

#[test]
fn mul_and_div_16() {
    let mut rt = Rt::new();
    let s = samples16();
    let mut worst = (0, 0);
    for &a in &s {
        for &b in s.iter().step_by(3) {
            let t = rt.call("__zxc_mul16", |c| {
                c.hl = a;
                c.de = b;
            });
            assert_eq!(rt.cpu.hl as u64, eval_bin(BinOp::Mul, Ty::I16, a as u64, b as u64), "{a} * {b}");
            worst.0 = worst.0.max(t);
            let t = rt.call("__zxc_udiv16", |c| {
                c.hl = a;
                c.de = b;
            });
            assert_eq!(rt.cpu.hl as u64, eval_bin(BinOp::UDiv, Ty::I16, a as u64, b as u64), "{a} / {b}");
            assert_eq!(rt.cpu.de as u64, eval_bin(BinOp::URem, Ty::I16, a as u64, b as u64), "{a} % {b}");
            worst.1 = worst.1.max(t);
            rt.call("__zxc_sdiv16", |c| {
                c.hl = a;
                c.de = b;
            });
            assert_eq!(rt.cpu.hl as u64, eval_bin(BinOp::SDiv, Ty::I16, a as u64, b as u64), "{a} sdiv {b}");
            assert_eq!(rt.cpu.de as u64, eval_bin(BinOp::SRem, Ty::I16, a as u64, b as u64), "{a} srem {b}");
            rt.call("__zxc_umul16x32", |c| {
                c.bc = a;
                c.de = b;
            });
            assert_eq!((rt.cpu.de as u32) << 16 | rt.cpu.hl as u32, a as u32 * b as u32);
        }
    }
    assert!(worst.0 < 900 && worst.1 < 1400, "worst T-states {worst:?}");
}

#[test]
fn shifts() {
    let mut rt = Rt::new();
    for &a in &samples16() {
        for n in [0u8, 1, 3, 7, 8, 9, 15, 16, 17, 31, 32, 200, 255] {
            for (name, op) in [("__zxc_shl16", BinOp::Shl), ("__zxc_lshr16", BinOp::LShr), ("__zxc_ashr16", BinOp::AShr)] {
                rt.call(name, |c| {
                    c.hl = a;
                    c.af = (n as u16) << 8;
                });
                assert_eq!(rt.cpu.hl as u64, eval_bin(op, Ty::I16, a as u64, n as u64), "{name} {a:#x} {n}");
            }
        }
    }
    for &a in &samples32() {
        for n in [0u8, 1, 5, 8, 16, 24, 31, 32, 33, 255] {
            for (name, op) in [("__zxc_shl32", BinOp::Shl), ("__zxc_lshr32", BinOp::LShr), ("__zxc_ashr32", BinOp::AShr)] {
                rt.call(name, |c| {
                    c.hl = a as u16;
                    c.de = (a >> 16) as u16;
                    c.af = (n as u16) << 8;
                });
                let got = (rt.cpu.de as u64) << 16 | rt.cpu.hl as u64;
                assert_eq!(got, eval_bin(op, Ty::I32, a as u64, n as u64), "{name} {a:#x} {n}");
            }
        }
    }
}

#[test]
fn mul_and_div_32() {
    let mut rt = Rt::new();
    let s = samples32();
    for &a in &s {
        for &b in s.iter().step_by(4) {
            rt.w32("__zxc_l", a);
            rt.w32("__zxc_r", b);
            rt.call("__zxc_mul32", |_| {});
            assert_eq!(rt.r32("__zxc_l") as u64, eval_bin(BinOp::Mul, Ty::I32, a as u64, b as u64), "{a} * {b}");
            for (name, q, r) in [("__zxc_udiv32", BinOp::UDiv, BinOp::URem), ("__zxc_sdiv32", BinOp::SDiv, BinOp::SRem)] {
                rt.w32("__zxc_l", a);
                rt.w32("__zxc_r", b);
                rt.call(name, |_| {});
                assert_eq!(rt.r32("__zxc_l") as u64, eval_bin(q, Ty::I32, a as u64, b as u64), "{name} {a} / {b}");
                assert_eq!(rt.r32("__zxc_r") as u64, eval_bin(r, Ty::I32, a as u64, b as u64), "{name} {a} % {b}");
            }
        }
    }
}

/// Fixed 16.16 multiplication: the magnitudes' product rounded to the
/// nearest 1/65536 (bits 16-47 of the 64-bit product plus $8000), then
/// signed (zxbc's rule).
#[test]
fn fixed_multiply() {
    let mut rt = Rt::new();
    let mut rng = Rng(77);
    let mut s: Vec<u32> = samples32();
    for _ in 0..600 {
        let v = rng.next() as u32;
        s.push(v);
        s.push(v >> rng.next() % 24);
    }
    let b_at = 0xA000u16;
    let mut worst = 0u64;
    for (i, &a) in s.iter().enumerate() {
        for &b in s.iter().skip(i % 7).step_by(9) {
            rt.bus.mem[b_at as usize..b_at as usize + 4].copy_from_slice(&b.to_le_bytes());
            let t = rt.call("__zxc_fixmul", |c| {
                c.de = (a >> 16) as u16;
                c.hl = a as u16;
                c.bc = b_at;
            });
            worst = worst.max(t);
            let got = (rt.cpu.de as u32) << 16 | rt.cpu.hl as u32;
            let (ma, mb) = ((a as i32).unsigned_abs() as u64, (b as i32).unsigned_abs() as u64);
            let m = ((ma * mb + 0x8000) >> 16) as u32;
            let want = if (a as i32 ^ b as i32) < 0 { m.wrapping_neg() } else { m };
            assert_eq!(got, want, "{a:08X} * {b:08X}");
        }
    }
    eprintln!("fixmul: at most {worst} T");
}

#[test]
fn string_functions() {
    let mut rt = Rt::new();
    let (a, b) = (0xA000u16, 0xB000u16);
    let put = |rt: &mut Rt, at: u16, s: &[u8]| rt.bus.mem[at as usize..at as usize + s.len()].copy_from_slice(s);
    put(&mut rt, a, b"hello\0");
    rt.call("__zxc_strlen", |c| c.hl = a);
    assert_eq!(rt.cpu.hl, 5);
    rt.call("__zxc_strcpy", |c| {
        c.hl = b;
        c.de = a;
    });
    assert_eq!(&rt.bus.mem[b as usize..b as usize + 6], b"hello\0");
    assert_eq!(rt.cpu.hl, b);
    put(&mut rt, a, b" world\0");
    rt.call("__zxc_strcat", |c| {
        c.hl = b;
        c.de = a;
    });
    assert_eq!(&rt.bus.mem[b as usize..b as usize + 12], b"hello world\0");
    for (x, y, want) in [(&b"abc\0"[..], &b"abd\0"[..], -1i16), (b"abc\0", b"abc\0", 0), (b"b\0", b"abc\0", 1), (b"ab\0", b"abc\0", -99)] {
        put(&mut rt, a, x);
        put(&mut rt, b, y);
        rt.call("__zxc_strcmp", |c| {
            c.hl = a;
            c.de = b;
        });
        let got = rt.cpu.hl as i16;
        assert_eq!(got.signum(), want.signum(), "strcmp {x:?} {y:?}");
    }
    put(&mut rt, a, b"12345678");
    rt.call("__zxc_memmove", |c| {
        c.hl = a + 2;
        c.de = a;
        c.bc = 5;
    });
    assert_eq!(&rt.bus.mem[a as usize..a as usize + 8], b"12123458");
    rt.call("__zxc_memmove", |c| {
        c.hl = a;
        c.de = a + 1;
        c.bc = 4;
    });
    assert_eq!(&rt.bus.mem[a as usize..a as usize + 8], b"21233458");
    rt.call("__zxc_memset", |c| {
        c.hl = a;
        c.de = b'x' as u16;
        c.bc = 3;
    });
    assert_eq!(&rt.bus.mem[a as usize..a as usize + 4], b"xxx3");
    rt.call("__zxc_memcpy", |c| {
        c.hl = b;
        c.de = a;
        c.bc = 0;
    });
    rt.call("__zxc_memcmp", |c| {
        c.hl = a;
        c.de = a;
        c.bc = 4;
    });
    assert_eq!(rt.cpu.hl, 0);
    put(&mut rt, a, b"xyz\0");
    rt.call("__zxc_strchr", |c| {
        c.hl = a;
        c.de = b'z' as u16;
    });
    assert_eq!(rt.cpu.hl, a + 2);
    rt.call("__zxc_strchr", |c| {
        c.hl = a;
        c.de = b'q' as u16;
    });
    assert_eq!(rt.cpu.hl, 0);
    rt.call("__zxc_abs", |c| c.hl = (-5i16) as u16);
    assert_eq!(rt.cpu.hl, 5);
}

/// Runtime routines that run the ROM's calculator (RST 28).
const ROM_CALC: &[&str] = &[
    "__zxc_fcalc1",
    "__zxc_fcalc2",
    "__zxc_fadd",
    "__zxc_fsub",
    "__zxc_fmul",
    "__zxc_fdiv",
    "__zxc_fneg",
    "__zxc_fcmp",
    "__zxc_fpow",
    "__zxc_fval",
];

/// Every contract holds for the assembled code.
#[test]
fn contracts_hold() {
    let rt = Rt::new();
    let all = zxc_rt::contracts();
    assert!(all.errors.is_empty(), "{:?}", all.errors);
    let by_addr: Vec<(u16, zxc_contract::Contract)> =
        all.contracts.iter().filter_map(|c| rt.asm.symbol(&c.name).map(|a| (a, c.clone()))).collect();
    let mem = rt.bus.mem.clone();
    for c in &all.contracts {
        let entry = rt.sym(&c.name);
        // Declarations of ROM routines (the test has no ROM).
        if entry < 0x4000 {
            continue;
        }
        let r = zxc_contract::check(c, entry, &|a| mem[a as usize], &|a| {
            by_addr.iter().find(|(x, cc)| *x == a && cc.name != c.name).map(|(_, cc)| cc.clone())
        });
        // The start-up code changes SP by design; USR jumps to the
        // user's machine code (a computed jump).
        if c.name == "__zxc_start" || c.name == "__zxc_exit" || c.name == "__zxc_usr" {
            continue;
        }
        // The ROM's calculator reads the literals after RST 28: those
        // routines are not checkable (the ROM is not ours).
        if r.not_checkable.is_some() && ROM_CALC.contains(&c.name.as_str()) {
            continue;
        }
        assert!(r.ok(), "{}: {r:?} (changed {})", c.name, r.changed);
    }
}

/// The cost claims of the contracts cover the measured T-states (min and
/// max over the samples; the RET to the caller included).
#[test]
fn costs_match_contracts() {
    let mut rt = Rt::new();
    let all = zxc_rt::contracts();
    let s = samples16();
    let mut report = Vec::new();
    let mut bad = Vec::new();
    for name in ["__zxc_mul16", "__zxc_udiv16", "__zxc_sdiv16", "__zxc_umul16x32", "__zxc_neg_hl", "__zxc_abs"] {
        let (mut lo, mut hi) = (u64::MAX, 0);
        for &a in &s {
            for &b in s.iter().step_by(2) {
                let t = rt.call(name, |c| {
                    c.hl = a;
                    c.de = b;
                    c.bc = a;
                });
                lo = lo.min(t);
                hi = hi.max(t);
            }
        }
        let c = all.contract(name).unwrap();
        let cost = c.cost.as_ref().unwrap();
        report.push(format!("{name}: {lo}..{hi} T (contract {cost})"));
        let ok = if cost.approx {
            let n = cost.min as u64;
            lo * 4 >= n * 3 && hi * 4 <= n * 5
        } else {
            lo >= cost.min as u64 && hi <= cost.max as u64
        };
        if !ok {
            bad.push(name);
        }
    }
    println!("{}", report.join("\n"));
    assert!(bad.is_empty(), "costs out of the contracts' range: {bad:?}\n{}", report.join("\n"));
}

/// The heap's reference: the same first-fit free list with coalescing,
/// so the Z80 code's addresses must match exactly.
struct HeapModel {
    /// Free blocks (address, size), in address order.
    free: Vec<(u32, u32)>,
    /// Allocated blocks: payload address -> block size.
    used: std::collections::BTreeMap<u32, u32>,
}

impl HeapModel {
    fn new() -> HeapModel {
        HeapModel { free: vec![(HEAP as u32, HEAP_SIZE as u32 & !1)], used: Default::default() }
    }

    fn malloc(&mut self, n: u32) -> u32 {
        if n + 3 > 0xFFFF {
            return 0;
        }
        let size = ((n + 3) & !1).max(4);
        let Some(i) = self.free.iter().position(|&(_, s)| s >= size) else { return 0 };
        let (a, s) = self.free[i];
        let block = if s - size >= 4 {
            self.free[i].1 = s - size;
            self.used.insert(a + s - size + 2, size);
            a + s - size
        } else {
            self.free.remove(i);
            self.used.insert(a + 2, s);
            a
        };
        block + 2
    }

    fn free(&mut self, p: u32) {
        if p == 0 {
            return;
        }
        let size = self.used.remove(&p).expect("model: not allocated");
        let b = p - 2;
        let i = self.free.iter().position(|&(a, _)| a > b).unwrap_or(self.free.len());
        self.free.insert(i, (b, size));
        if i + 1 < self.free.len() && b + self.free[i].1 == self.free[i + 1].0 {
            self.free[i].1 += self.free[i + 1].1;
            self.free.remove(i + 1);
        }
        if i > 0 && self.free[i - 1].0 + self.free[i - 1].1 == b {
            self.free[i - 1].1 += self.free[i].1;
            self.free.remove(i);
        }
    }

    fn payload(&self, p: u32) -> u32 {
        self.used[&p] - 2
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

/// Random malloc/calloc/realloc/free against the model: the same
/// addresses, contents kept, the free list consistent.
#[test]
fn heap_stress_against_a_model() {
    for seed in 1..=4u64 {
        let mut rt = Rt::new();
        let mut m = HeapModel::new();
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        // Live blocks: (payload address, bytes asked, fill byte).
        let mut live: Vec<(u32, u32, u8)> = Vec::new();
        // (failed allocations, reallocs in place, reallocs moved, max live)
        let mut seen = (0, 0, 0, 0);
        let check_fill = |rt: &Rt, p: u32, n: u32, v: u8| {
            for k in 0..n {
                assert_eq!(rt.bus.mem[(p + k) as usize], v, "seed {seed}: block {p:04X} byte {k} overwritten");
            }
        };
        for step in 0..3000 {
            let op = rng.next() % 10;
            // Mostly small blocks, sometimes big ones, sometimes too big.
            let n = match rng.next() % 16 {
                0 => rng.next() % 2000,
                1 => 4000 + rng.next() % 2000,
                _ => rng.next() % 64,
            };
            if op < 4 || live.is_empty() {
                let want = m.malloc(n);
                rt.call("__zxc_malloc", |c| c.hl = n as u16);
                assert_eq!(rt.cpu.hl as u32, want, "seed {seed} step {step}: malloc({n})");
                seen.0 += (want == 0) as u32;
                if want != 0 {
                    let v = rng.next() as u8;
                    rt.bus.mem[want as usize..(want + n) as usize].fill(v);
                    live.push((want, n, v));
                }
            } else if op < 5 {
                let k = 1 + rng.next() % 8;
                let total = n.min(400) * k;
                let want = if total > 0xFFFF { 0 } else { m.malloc(total) };
                if want > 0 && total > 2 {
                    // calloc zeroes: dirty the block first (not its first
                    // two bytes: a free block's link may be there).
                    rt.bus.mem[want as usize + 2..(want + total) as usize].fill(0xAA);
                }
                rt.call("__zxc_calloc", |c| {
                    c.hl = n.min(400) as u16;
                    c.de = k as u16;
                });
                assert_eq!(rt.cpu.hl as u32, want, "seed {seed} step {step}: calloc({}, {k})", n.min(400));
                if want != 0 {
                    check_fill(&rt, want, total, 0);
                    live.push((want, total, 0));
                }
            } else if op < 7 {
                let i = rng.next() as usize % live.len();
                let (p, len, v) = live[i];
                let n = n.max(1);
                let want = if n <= m.payload(p) {
                    p
                } else {
                    let q = m.malloc(n);
                    if q != 0 {
                        m.free(p);
                    }
                    q
                };
                rt.call("__zxc_realloc", |c| {
                    c.hl = p as u16;
                    c.de = n as u16;
                });
                assert_eq!(rt.cpu.hl as u32, want, "seed {seed} step {step}: realloc({p:04X}, {n})");
                if want == p {
                    seen.1 += 1;
                } else if want != 0 {
                    seen.2 += 1;
                }
                if want != 0 {
                    check_fill(&rt, want, len.min(n), v);
                    rt.bus.mem[want as usize..(want + n) as usize].fill(v);
                    live[i] = (want, n, v);
                }
            } else {
                let i = rng.next() as usize % live.len();
                let (p, len, v) = live.swap_remove(i);
                check_fill(&rt, p, len, v);
                m.free(p);
                rt.call("__zxc_free", |c| c.hl = p as u16);
            }
            // The Z80's free list is the model's.
            let mem = &rt.bus.mem;
            let w = |a: u32| mem[a as usize] as u32 | (mem[a as usize + 1] as u32) << 8;
            let mut list = Vec::new();
            let mut a = w(rt.sym("__zxc_heap_head") as u32);
            while a != 0 && list.len() < 5000 {
                list.push((a, w(a)));
                a = w(a + 2);
            }
            assert_eq!(list, m.free, "seed {seed} step {step}: free list");
            seen.3 = seen.3.max(live.len());
        }
        assert!(seen.0 > 10 && seen.1 > 10 && seen.2 > 10 && seen.3 > 20, "seed {seed}: {seen:?}");
        for (p, len, v) in live.drain(..) {
            check_fill(&rt, p, len, v);
            rt.call("__zxc_free", |c| c.hl = p as u16);
        }
        // Everything back: one block again.
        let mem = &rt.bus.mem;
        let head = rt.sym("__zxc_heap_head") as usize;
        assert_eq!(mem[head] as u16 | (mem[head + 1] as u16) << 8, HEAP);
        assert_eq!(mem[HEAP as usize] as u16 | (mem[HEAP as usize + 1] as u16) << 8, HEAP_SIZE & !1);
    }
}

/// Checked mode: out of memory, double free and bad pointers stop at the
/// report with the code.
#[test]
fn checked_heap_reports() {
    let report = |rt: &Rt| rt.bus.mem[rt.sym("__zxc_report_code") as usize];
    let mut rt = Rt::with(true);
    let stop = rt.sym("__zxc_report.stop");
    rt.call_or_stop("__zxc_malloc", stop, |c| c.hl = 10).unwrap();
    let a = rt.cpu.hl;
    rt.call_or_stop("__zxc_malloc", stop, |c| c.hl = 10).unwrap();
    let b = rt.cpu.hl;
    rt.call_or_stop("__zxc_malloc", stop, |c| c.hl = 10).unwrap();
    rt.call_or_stop("__zxc_free", stop, |c| c.hl = b).unwrap();
    // Twice: inside the free list.
    assert!(rt.call_or_stop("__zxc_free", stop, |c| c.hl = b).is_err());
    assert_eq!(report(&rt), 2);
    // A neighbour freed, then the merged block's second part again.
    let mut rt = Rt::with(true);
    rt.call_or_stop("__zxc_malloc", stop, |c| c.hl = 10).unwrap();
    rt.call_or_stop("__zxc_malloc", stop, |c| c.hl = 10).unwrap();
    let b = rt.cpu.hl;
    rt.call_or_stop("__zxc_free", stop, |c| c.hl = b).unwrap();
    rt.call_or_stop("__zxc_free", stop, |c| c.hl = a).unwrap();
    assert!(rt.call_or_stop("__zxc_free", stop, |c| c.hl = a).is_err());
    assert_eq!(report(&rt), 2);
    // A pointer not from malloc; realloc of one.
    let mut rt = Rt::with(true);
    assert!(rt.call_or_stop("__zxc_free", stop, |c| c.hl = 0x9000).is_err());
    let mut rt = Rt::with(true);
    rt.call_or_stop("__zxc_malloc", stop, |c| c.hl = 10).unwrap();
    assert!(rt.call_or_stop("__zxc_realloc", stop, |c| {
        c.hl = HEAP + 100;
        c.de = 4;
    })
    .is_err());
    assert_eq!(report(&rt), 2);
    // Out of memory.
    let mut rt = Rt::with(true);
    assert!(rt.call_or_stop("__zxc_malloc", stop, |c| c.hl = HEAP_SIZE).is_err());
    assert_eq!(report(&rt), 1);
    // Without checks: NULL, and the heap still works.
    let mut rt = Rt::new();
    rt.call("__zxc_malloc", |c| c.hl = HEAP_SIZE);
    assert_eq!(rt.cpu.hl, 0);
    rt.call("__zxc_calloc", |c| {
        c.hl = 300;
        c.de = 300;
    });
    assert_eq!(rt.cpu.hl, 0);
    rt.call("__zxc_malloc", |c| c.hl = HEAP_SIZE - 2);
    assert_eq!(rt.cpu.hl, HEAP + 2);
}

/// The 16-bit Float conversions (a demoted BASIC FOR counter's bytes)
/// give exactly what `__zxc_ffromi` gives, for every value, and the
/// normalised form of the number (zero: five zero bytes).
#[test]
fn float_from_16_bits() {
    let mut rt = Rt::new();
    let d = 0xA000u16;
    let norm = |v: i64| -> [u8; 5] {
        if v == 0 {
            return [0; 5];
        }
        let m = v.unsigned_abs();
        let bits = 64 - m.leading_zeros();
        let mant = (m << (32 - bits)) as u32;
        let b1 = ((mant >> 24) as u8 & 0x7F) | if v < 0 { 0x80 } else { 0 };
        [(128 + bits) as u8, b1, (mant >> 16) as u8, (mant >> 8) as u8, mant as u8]
    };
    let (mut tmax, mut t32) = (0, 0);
    for x in 0..=0xFFFFu32 {
        for (name, v) in [("__zxc_ffromu16", x as i64), ("__zxc_ffromi16", x as u16 as i16 as i64)] {
            rt.bus.mem[d as usize..d as usize + 5].fill(0xEE);
            let t = rt.call(name, |c| {
                c.hl = x as u16;
                c.de = d;
            });
            tmax = tmax.max(t);
            let got: [u8; 5] = rt.bus.mem[d as usize..d as usize + 5].try_into().unwrap();
            rt.bus.mem[d as usize..d as usize + 5].fill(0x11);
            let t2 = rt.call("__zxc_ffromi", |c| {
                c.hl = v as u32 as u16;
                c.de = (v as u32 >> 16) as u16;
                c.bc = d;
            });
            t32 = t32.max(t2);
            let want: [u8; 5] = rt.bus.mem[d as usize..d as usize + 5].try_into().unwrap();
            assert_eq!(got, want, "{name}({v})");
            assert_eq!(got, norm(v), "{name}({v})");
        }
    }
    println!("16-bit conversions: at most {tmax} T (__zxc_ffromi: {t32} T)");
    // Their contracts hold (as `contracts_hold` checks for all).
    let all = zxc_rt::contracts();
    let mem = rt.bus.mem.clone();
    for name in ["__zxc_ffromu16", "__zxc_ffromi16"] {
        let c = all.contract(name).unwrap();
        let r = zxc_contract::check(c, rt.sym(name), &|a| mem[a as usize], &|_| None);
        assert!(r.ok(), "{name}: {r:?}");
    }
}
