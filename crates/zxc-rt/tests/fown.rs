//! The own Float routines (`fown.asm`, `[compile] float = "own"`) on the
//! Z80 core against zx-romfp (the ROM calculator's arithmetic, bit-exact):
//! random operands of every kind for the six entry points, the contracts
//! (checked statically, and the same interface as `fcalc`'s), and the
//! speed against the ROM calculator route (`fcalc.asm` + `fmath.asm`
//! running the real 48K ROM).

use z80::{Bus, Z80};
use zx_romfp::{self as romfp, Fp, FpError};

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

const FOWN: &str = include_str!("../asm/fown.asm");
/// Where the routines return to.
const RET: u16 = 0xFFF0;
/// `__zxc_ferror` in the fown test: reaching it is the error report L.
const TRAP: u16 = 0x7F00;
/// The operands and the result.
const PA: u16 = 0xA000;
const PB: u16 = 0xA010;
const PD: u16 = 0xA020;

/// The six routines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Neg,
    Cmp,
}

const OPS: [Op; 6] = [Op::Add, Op::Sub, Op::Mul, Op::Div, Op::Neg, Op::Cmp];

impl Op {
    fn name(self) -> &'static str {
        match self {
            Op::Add => "__zxc_fadd",
            Op::Sub => "__zxc_fsub",
            Op::Mul => "__zxc_fmul",
            Op::Div => "__zxc_fdiv",
            Op::Neg => "__zxc_fneg",
            Op::Cmp => "__zxc_fcmp",
        }
    }

    /// The ROM's result: the 5 bytes (fcmp: the class in byte 0) or the
    /// report byte of the error (5 = "6 Number too big", 9 = "A Invalid
    /// argument").
    fn model(self, a: Fp, b: Fp) -> Result<Fp, u8> {
        let code = |e: FpError| match e {
            FpError::Overflow => 5,
            FpError::Invalid => 9,
            FpError::Range => 10,
        };
        match self {
            Op::Add => romfp::add(a, b).map_err(code),
            Op::Sub => romfp::sub(a, b).map_err(code),
            Op::Mul => romfp::mul(a, b).map_err(code),
            Op::Div => romfp::div(a, b).map_err(code),
            Op::Neg => Ok(romfp::negate(a)),
            Op::Cmp => romfp::sub(a, b).map_err(code).map(|d| {
                let c = if romfp::is_zero(&d) {
                    0
                } else if romfp::is_neg(&d) {
                    0xFF
                } else {
                    1
                };
                [c, 0, 0, 0, 0]
            }),
        }
    }
}

/// fown.asm at $8000 with its scratch and a trap for `__zxc_ferror`.
struct Fown {
    asm: z80_asm::Assembly,
    bus: Flat,
    cpu: Z80,
}

impl Fown {
    fn new() -> Fown {
        let mut src = format!("__zxc_ferror equ ${TRAP:04X}\n  org $8000\n{FOWN}\n");
        for (m, label, n) in zxc_rt::BSS {
            if *m == "fown" {
                src.push_str(&format!("{label}: ds {n}\n"));
            }
        }
        let asm = z80_asm::assemble(&src).unwrap_or_else(|e| panic!("{e:?}"));
        let mut mem = vec![0u8; 65536];
        for (a, b) in &asm.chunks {
            mem[*a as usize..*a as usize + b.len()].copy_from_slice(b);
        }
        Fown { asm, bus: Flat { mem, t: 0 }, cpu: Z80::new() }
    }

    fn sym(&self, n: &str) -> u16 {
        self.asm.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"))
    }

    /// Bytes of code (the scratch excluded).
    fn code_size(&self) -> usize {
        (self.sym("__zxc_fown_tmp") - 0x8000) as usize
    }

    /// Call `name` with HL, DE, BC: Ok(T-states) when it returns, Err(L)
    /// when it reaches `__zxc_ferror`. IX, IY, SP and (for the routines
    /// that do not declare ALT) the alternate registers must be kept.
    fn call(&mut self, name: &str, hl: u16, de: u16, bc: u16, seed: u64) -> Result<u64, u8> {
        let pc = self.sym(name);
        let c = &mut self.cpu;
        c.sp = 0xFF00 - 2;
        self.bus.mem[c.sp as usize] = RET as u8;
        self.bus.mem[c.sp as usize + 1] = (RET >> 8) as u8;
        c.pc = pc;
        c.hl = hl;
        c.de = de;
        c.bc = bc;
        c.af = seed as u16;
        c.ix = (seed >> 16) as u16;
        c.iy = (seed >> 32) as u16;
        c.af_alt = (seed >> 48) as u16;
        c.bc_alt = (seed >> 8) as u16;
        c.de_alt = (seed >> 24) as u16;
        c.hl_alt = (seed >> 40) as u16;
        let keep = (c.ix, c.iy, c.af_alt, c.bc_alt, c.de_alt, c.hl_alt);
        let t0 = self.bus.t;
        let mut n = 0;
        while self.cpu.pc != RET {
            if self.cpu.pc == TRAP {
                return Err(self.cpu.l());
            }
            self.cpu.step(&mut self.bus);
            n += 1;
            assert!(n < 100_000, "{name} does not return");
        }
        let c = &self.cpu;
        assert_eq!(c.sp, 0xFF00, "{name}: stack balanced");
        assert_eq!((c.ix, c.iy), (keep.0, keep.1), "{name}: IX/IY kept");
        if !matches!(name, "__zxc_fmul" | "__zxc_fdiv") {
            assert_eq!((c.af_alt, c.bc_alt, c.de_alt, c.hl_alt), (keep.2, keep.3, keep.4, keep.5), "{name}: no ALT");
        }
        Ok(self.bus.t - t0)
    }

    fn put(&mut self, at: u16, n: Fp) {
        self.bus.mem[at as usize..at as usize + 5].copy_from_slice(&n);
    }

    fn get(&self, at: u16) -> Fp {
        self.bus.mem[at as usize..at as usize + 5].try_into().unwrap()
    }

    /// Run `op` on a and b the way the compiler calls it; `alias` puts
    /// the result over an operand (1: a, 2: b) or passes a twice (3).
    /// Returns the result as [`Op::model`] does, and the T-states.
    fn run(&mut self, op: Op, a: Fp, b: Fp, alias: u8, seed: u64) -> (Result<Fp, u8>, u64) {
        // Leftovers in the scratch must not matter.
        let tmp = self.sym("__zxc_fown_tmp") as usize;
        for (i, x) in self.bus.mem[tmp..tmp + 16].iter_mut().enumerate() {
            *x = (seed >> (i * 4 % 64)) as u8;
        }
        self.put(PA, a);
        self.put(PB, b);
        self.put(PD, [0xEE; 5]);
        let (d, pb) = match alias {
            1 => (PA, PB),
            2 => (PB, PB),
            3 => (PD, PA),
            _ => (PD, PB),
        };
        let r = match op {
            Op::Neg => self.call(op.name(), d, PA, 0x5555, seed),
            Op::Cmp => self.call(op.name(), 0x5555, PA, pb, seed),
            _ => self.call(op.name(), d, PA, pb, seed),
        };
        match r {
            Err(l) => (Err(l), 0),
            Ok(t) if op == Op::Cmp => (Ok([self.cpu.a(), 0, 0, 0, 0]), t),
            Ok(t) => (Ok(self.get(d)), t),
        }
    }
}

// ------------------------------------------------------------ operands

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as u64) as i64
    }
}

fn float(e: u8, m: u32) -> Fp {
    let b = m.to_be_bytes();
    [e, b[0], b[1], b[2], b[3]]
}

fn small(v: i32) -> Fp {
    if v == -65536 { [0, 0xFF, 0, 0, 0] } else { romfp::small_int(v) }
}

fn rand_exp(r: &mut Rng) -> u8 {
    match r.below(6) {
        0 => r.range(1, 4) as u8,
        1 => r.range(252, 255) as u8,
        2 => r.range(0x78, 0x98) as u8,
        _ => r.range(1, 255) as u8,
    }
}

fn rand_mant(r: &mut Rng) -> u32 {
    let sign = (r.below(2) as u32) << 31;
    let m = r.next() as u32 & 0x7FFF_FFFF;
    sign | match r.below(8) {
        0 => m & 0x7F00_0000,
        1 => m & 0x7FFF_0000,
        2 => m & 0x7FFF_FF00,
        3 => 0,
        4 => 0x7FFF_FFFF,
        5 => m | 0x00FF_FFFF,
        6 => m & 0x00FF_FFFF,
        _ => m,
    }
}

fn rand_small(r: &mut Rng) -> Fp {
    const SPECIAL: [i32; 18] =
        [0, 1, -1, 2, -2, 3, 10, -10, 255, 256, -256, 32767, 32768, -32768, 65535, -65535, -65536, 65534];
    small(match r.below(5) {
        0 => SPECIAL[r.below(SPECIAL.len() as u64) as usize],
        1 => r.range(-20, 20) as i32,
        2 => {
            let v = 1 << r.below(16);
            if r.below(2) == 0 { v } else { -v }
        }
        3 => r.range(-300, 300) as i32,
        _ => r.range(-65535, 65535) as i32,
    })
}

fn rand_operand(r: &mut Rng) -> Fp {
    match r.below(10) {
        0..=3 => float(rand_exp(r), rand_mant(r)),
        4..=6 => rand_small(r),
        // An integer's float form (as after a multiplication).
        7 => {
            let v = r.range(-70000, 70000) as f64;
            let n = romfp::from_f64(v).unwrap();
            if n[0] == 0 && v != 0.0 {
                let m = (v.abs() as u32) << (v.abs() as u32).leading_zeros();
                float(0x80 + 32 - (v.abs() as u32).leading_zeros() as u8, m & 0x7FFF_FFFF | (v < 0.0) as u32 * 0x8000_0000)
            } else {
                n
            }
        }
        // Decimal fractions.
        8 => {
            let v = (r.range(-2_000_000, 2_000_000) as f64) / [1.0, 10.0, 100.0, 1000.0, 7.0][r.below(5) as usize];
            romfp::from_f64(v).unwrap()
        }
        _ => float(r.range(1, 255) as u8, (r.below(2) as u32) << 31),
    }
}

/// `x` moved a little: near-equal operands, for cancellation.
fn near(r: &mut Rng, x: Fp) -> Fp {
    if x[0] == 0 {
        let v = romfp::to_f64(x) as i32 + r.range(-2, 2) as i32;
        return small(v.clamp(-65535, 65535));
    }
    let mut y = x;
    match r.below(5) {
        0 => {
            let m = u32::from_be_bytes([y[1], y[2], y[3], y[4]]).wrapping_add(r.range(-4, 4) as u32);
            y[1..].copy_from_slice(&m.to_be_bytes());
        }
        1 => y[1] ^= 0x80,
        2 => y[0] = (y[0] as i32 + r.range(-1, 1) as i32).clamp(1, 255) as u8,
        3 => {
            y[4] ^= 1 << r.below(8);
            y[1] ^= 0x80;
        }
        _ => {}
    }
    y
}

fn rand_pair(r: &mut Rng, op: Op) -> (Fp, Fp) {
    let x = rand_operand(r);
    match r.below(12) {
        0 | 1 => (x, near(r, x)),
        2 => (x, x),
        // Small integers whose sum or product leaves the small form.
        3 => {
            let a = r.range(-65535, 65535) as i32;
            let b = if op == Op::Mul { r.range(-65535, 65535) / r.range(1, 300) } else { r.range(-65535, 65535) } as i32;
            (small(a), small(b))
        }
        // Exponents at the edges of the result's range.
        4 => {
            let ex = r.range(1, 255);
            let t = [-2, -1, 0, 1, 2, 254, 255, 256, 257, 258][r.below(10) as usize];
            let ey = match op {
                Op::Mul => 128 + t - ex,
                Op::Div => ex + 129 - t,
                _ => ex + r.range(-40, 40),
            };
            (float(ex as u8, rand_mant(r)), float(ey.clamp(1, 255) as u8, rand_mant(r)))
        }
        _ => (x, rand_operand(r)),
    }
}

// ------------------------------------------------------------ the comparison

/// Run `n` random operations of each kind; returns (operations, mismatches
/// by kind) and panics with the first few mismatches.
fn compare(n: u64, seed: u64) -> (u64, [u64; 6]) {
    let mut m = Fown::new();
    let mut r = Rng(seed);
    let mut total = 0;
    let mut bad = [0u64; 6];
    let mut report = Vec::new();
    for (k, op) in OPS.iter().enumerate() {
        for i in 0..n {
            let (a, b) = rand_pair(&mut r, *op);
            let alias = match r.below(8) {
                0 => 1,
                1 => 2,
                2 if a == b => 3,
                _ => 0,
            };
            let want = op.model(a, b);
            let (got, _) = m.run(*op, a, b, alias, r.next());
            total += 1;
            if got != want {
                bad[k] += 1;
                if report.len() < 20 {
                    report.push(format!("{:?} #{i} {a:02X?} {b:02X?} alias {alias}: want {want:02X?} got {got:02X?}", op));
                }
            }
        }
    }
    assert!(report.is_empty(), "{} mismatches:\n{}", bad.iter().sum::<u64>(), report.join("\n"));
    (total, bad)
}

/// Hand-picked cases: the small-form boundaries, -65536, signed zeros,
/// the smallest and largest numbers, overflow and division by zero.
#[test]
fn edge_cases() {
    let mut m = Fown::new();
    let mut ops = vec![
        small(0),
        small(1),
        small(-1),
        small(65535),
        small(-65535),
        small(-65536),
        small(32768),
        small(-32768),
        small(256),
        [0, 0, 0, 0, 7],
        [1, 0, 0, 0, 0],
        [1, 0x80, 0, 0, 0],
        [1, 0x7F, 0xFF, 0xFF, 0xFF],
        [2, 0, 0, 0, 1],
        [255, 0x7F, 0xFF, 0xFF, 0xFF],
        [255, 0xFF, 0xFF, 0xFF, 0xFF],
        [255, 0, 0, 0, 0],
        [254, 0x80, 0, 0, 0],
        [0x80, 0, 0, 0, 0],
        [0x81, 0, 0, 0, 0],
        [0x81, 0x80, 0, 0, 0],
        [0x91, 0, 0, 0, 0],
        [0x91, 0x80, 0, 0, 0],
        [0x90, 0x7F, 0xFF, 0, 0],
        [0xA0, 0x7F, 0xFF, 0xFF, 0xFF],
        [0x7F, 0x4C, 0xCC, 0xCC, 0xCD],
    ];
    for e in [0x40u8, 0x60, 0x7E, 0x82, 0x88, 0xA1, 0xC0] {
        ops.push([e, 0x00, 0x00, 0x00, 0x01]);
        ops.push([e, 0xFF, 0xFF, 0xFF, 0xFF]);
    }
    let mut seed = Rng(99);
    let mut n = 0;
    for &a in &ops {
        for &b in &ops {
            for op in OPS {
                for alias in 0..3 {
                    let want = op.model(a, b);
                    let (got, _) = m.run(op, a, b, alias, seed.next());
                    assert_eq!(got, want, "{op:?} {a:02X?} {b:02X?} alias {alias}");
                    n += 1;
                }
            }
        }
    }
    eprintln!("edge cases: {n} operations, 0 mismatches");
}

/// The default run: 50 000 random operations per routine.
#[test]
fn fown_matches_romfp() {
    let (total, bad) = compare(50_000, 0x1234_5678_9ABC_DEF1);
    eprintln!("fown_matches_romfp: {total} operations, mismatches {bad:?}");
}

/// At least a million random operations over the six routines.
#[test]
#[ignore]
fn fown_million() {
    let per = 170_000;
    let (total, bad) = compare(per, 0x0DDB_A11C_AFE5_7E11);
    assert!(total >= 1_000_000);
    for (op, b) in OPS.iter().zip(bad) {
        eprintln!("{:?}: {per} operations, {b} mismatches", op);
    }
    eprintln!("fown_million: {total} operations, {} mismatches", bad.iter().sum::<u64>());
}

// ------------------------------------------------------------ contracts

/// Every contract holds for the code (the static checker), and the six
/// routines have exactly `fcalc`'s interface: the compiler calls them
/// through fcalc's contracts, so fown may change no more registers.
#[test]
fn contracts_hold() {
    let m = Fown::new();
    let own = zxc_contract::parse_source(FOWN);
    assert!(own.errors.is_empty(), "{:?}", own.errors);
    let rom = zxc_contract::parse_source(zxc_rt::module("fcalc").unwrap().source);
    let mut names: Vec<&str> = own.contracts.iter().map(|c| c.name.as_str()).collect();
    let mut want: Vec<&str> = rom.contracts.iter().map(|c| c.name.as_str()).collect();
    names.sort();
    want.sort();
    assert_eq!(names, want);
    let ferr = zxc_contract::parse_source(zxc_rt::module("ferr").unwrap().source);
    let ferror = ferr.contract("__zxc_ferror").unwrap().clone();
    assert!(ferror.noreturn);
    let mut by_addr: Vec<(u16, zxc_contract::Contract)> = own.contracts.iter().map(|c| (m.sym(&c.name), c.clone())).collect();
    by_addr.push((TRAP, ferror));
    let mem = m.bus.mem.clone();
    for c in &own.contracts {
        let r = zxc_contract::check(c, m.sym(&c.name), &|a| mem[a as usize], &|a| {
            by_addr.iter().find(|(x, cc)| *x == a && cc.name != c.name).map(|(_, cc)| cc.clone())
        });
        assert!(r.ok(), "{}: {r:?} (changed {})", c.name, r.changed);
        assert!(r.returns, "{} returns", c.name);
        let rc = rom.contract(&c.name).unwrap();
        assert_eq!((&c.inputs, &c.outputs), (&rc.inputs, &rc.outputs), "{}: fcalc's signature", c.name);
        assert!((c.changed() - rc.changed()).is_empty(), "{}: changes more than fcalc's contract allows", c.name);
        eprintln!("{}: changes {} (declared {}), stack {}", c.name, r.changed, c.changed(), r.max_stack);
    }
}

// ------------------------------------------------------------ speed

/// The ROM calculator route: fcalc.asm + fmath.asm at $8000 with the 48K
/// ROM at 0, the calculator's system variables set up.
struct RomRoute {
    asm: z80_asm::Assembly,
    bus: Flat,
    cpu: Z80,
}

impl RomRoute {
    fn new() -> RomRoute {
        let fmath = zxc_rt::module("fmath").unwrap().source;
        let fcalc = zxc_rt::module("fcalc").unwrap().source;
        // Stubs for what fmath refers to and the arithmetic does not use.
        let mut stubs: Vec<String> = [
            "__zxc_str_new: ret",
            "__zxc_pr_char: ret",
            "__zxc_fp_buf: ds 16",
            "__zxc_fp_p: ds 2",
            "__zxc_fp_chan: ds 8",
            "__zxc_ftmp: ds 5",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        loop {
            let src = format!("  org $8000\n{fmath}\n{fcalc}\n{}\n", stubs.join("\n"));
            match z80_asm::assemble(&src) {
                Ok(asm) => {
                    let mut mem = vec![0u8; 65536];
                    mem[..16384].copy_from_slice(romfp::ROM);
                    for (a, b) in &asm.chunks {
                        mem[*a as usize..*a as usize + b.len()].copy_from_slice(b);
                    }
                    return RomRoute { asm, bus: Flat { mem, t: 0 }, cpu: Z80::new() };
                }
                Err(errs) => {
                    // Any other symbol fmath comes to need: a 16-byte stub.
                    let missing: Vec<String> = errs
                        .iter()
                        .filter_map(|e| e.message.strip_prefix("undefined symbol '")?.strip_suffix('\'').map(str::to_string))
                        .collect();
                    assert!(!missing.is_empty(), "{errs:?}");
                    for s in missing {
                        stubs.push(format!("{s}: ds 16"));
                    }
                }
            }
        }
    }

    fn w16(&mut self, a: u16, v: u16) {
        self.bus.mem[a as usize] = v as u8;
        self.bus.mem[a as usize + 1] = (v >> 8) as u8;
    }

    /// Run an fcalc entry point; Ok(T-states) or Err(the ROM's report).
    fn run(&mut self, op: Op, a: Fp, b: Fp) -> (Result<Fp, u8>, u64) {
        const STK: u16 = 0xB000;
        self.w16(0x5C63, STK); // STKBOT
        self.w16(0x5C65, STK); // STKEND
        self.w16(0x5C68, 0x5C92); // MEM = MEMBOT
        self.bus.mem[0x5C3A] = 0xFF; // ERR_NR
        self.bus.mem[0x5C3B] = 0x00; // FLAGS
        self.bus.mem[PA as usize..PA as usize + 5].copy_from_slice(&a);
        self.bus.mem[PB as usize..PB as usize + 5].copy_from_slice(&b);
        let pc = self.asm.symbol(op.name()).unwrap();
        let c = &mut self.cpu;
        c.sp = 0xFF00 - 2;
        self.bus.mem[c.sp as usize] = RET as u8;
        self.bus.mem[c.sp as usize + 1] = (RET >> 8) as u8;
        c.pc = pc;
        c.iy = 0x5C3A;
        (c.hl, c.de, c.bc) = (PD, PA, PB);
        let t0 = self.bus.t;
        let mut n = 0;
        while self.cpu.pc != RET {
            if self.cpu.pc == 0x0008 {
                // RST 8: the report byte follows the RST.
                let sp = self.cpu.sp as usize;
                let ret = self.bus.mem[sp] as usize | (self.bus.mem[sp + 1] as usize) << 8;
                return (Err(self.bus.mem[ret]), 0);
            }
            self.cpu.step(&mut self.bus);
            n += 1;
            assert!(n < 1_000_000, "{op:?} does not return");
        }
        let t = self.bus.t - t0;
        if op == Op::Cmp {
            (Ok([self.cpu.a(), 0, 0, 0, 0]), t)
        } else {
            (Ok(self.bus.mem[PD as usize..PD as usize + 5].try_into().unwrap()), t)
        }
    }
}

/// Average T-states per operation, fown against the ROM route, on the
/// same operands (those without errors), whose results must agree too.
#[test]
fn speed_against_rom() {
    let mut own = Fown::new();
    let mut rom = RomRoute::new();
    eprintln!("fown.asm: {} bytes of code", own.code_size());
    let kinds: [(&str, fn(&mut Rng, Op) -> (Fp, Fp)); 3] = [
        ("mixed", rand_pair),
        ("floats", |r, _| (float(r.range(0x60, 0xA0) as u8, r.next() as u32), float(r.range(0x60, 0xA0) as u8, r.next() as u32))),
        ("small ints", |r, _| (small(r.range(-1000, 1000) as i32), small(r.range(-200, 200) as i32))),
    ];
    let mut r = Rng(0x5EED);
    for (kind, pairs) in kinds {
        for op in OPS {
            let (mut to, mut tr, mut n) = (0u64, 0u64, 0u64);
            while n < 2000 {
                let (a, b) = pairs(&mut r, op);
                let want = op.model(a, b);
                if want.is_err() {
                    continue;
                }
                let (go, t1) = own.run(op, a, b, 0, r.next());
                let (gr, t2) = rom.run(op, a, b);
                assert_eq!(go, want, "fown {op:?} {a:02X?} {b:02X?}");
                assert_eq!(gr, want, "ROM route {op:?} {a:02X?} {b:02X?}");
                to += t1;
                tr += t2;
                n += 1;
            }
            eprintln!(
                "{kind:>10} {:>10}: fown {:>5} T, ROM {:>5} T, x{:.2}",
                op.name(),
                to / n,
                tr / n,
                tr as f64 / to as f64
            );
        }
    }
}
