//! SingleStepTests/z80 (https://github.com/SingleStepTests/z80), v1 JSON:
//! 1604 files x 1000 single-instruction tests with the full register state
//! (including Q, MEMPTR, the EI and LD A,I/R latches), RAM, a per-T-state
//! bus trace and the I/O transactions.
//!
//! The data (1.4 GB) lives outside the source tree; the test is skipped with
//! a message when it is absent. Location: $SST_Z80_DIR, else
//! /root/thingy/third_party/sst-z80/v1. $SST_FILTER (substring of the file
//! name) restricts the run. A small JSON parser is included so that the crate
//! needs no dependencies at all.
//!
//! The bus trace is rebuilt from the `Bus` calls in SingleStepTests' format
//! (one entry per T-state: address, data, pins r/w/m/i):
//!
//! * fetch:    pc ----, pc r-m-, IR+opcode ----, IR ----
//! * read:     a ----,  a r-m-,  a+data ----
//! * write:    a ----,  a+data -wm-, a ----
//! * input:    p ----,  p ----,  p r--i, p+data ----
//! * output:   p ----,  p ----,  p+data -w-i, p ----
//! * internal: n x (addr ----)
//!
//! Everything is compared: T-state count, pins, data and address of every
//! T-state, and the port list. The one tolerance: for internal T-states with
//! IR on the bus the core reports IR after the R increment of the preceding
//! M1 (the FUSE convention, which only the high byte matters for
//! contention), whereas SingleStepTests shows the refresh address still on
//! the pins (R before the increment). Both values are accepted there.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use z80::{Bus, Z80};

// ---------------------------------------------------------------------------
// Minimal JSON
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum J {
    Null,
    Bool(bool),
    Num(i64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    fn get(&self, k: &str) -> Option<&J> {
        match self {
            J::Obj(v) => v.iter().find(|(n, _)| n == k).map(|(_, v)| v),
            _ => None,
        }
    }
    fn at(&self, k: &str) -> &J {
        self.get(k).unwrap_or_else(|| panic!("missing key {k}"))
    }
    fn num(&self) -> i64 {
        match self {
            J::Num(n) => *n,
            J::Bool(b) => *b as i64,
            _ => panic!("not a number: {self:?}"),
        }
    }
    fn opt_num(&self) -> Option<i64> {
        match self {
            J::Null => None,
            _ => Some(self.num()),
        }
    }
    fn arr(&self) -> &[J] {
        match self {
            J::Arr(v) => v,
            _ => panic!("not an array"),
        }
    }
    fn str(&self) -> &str {
        match self {
            J::Str(s) => s,
            _ => panic!("not a string"),
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) {
        self.ws();
        assert_eq!(self.b[self.i], c, "JSON: expected '{}' at {}", c as char, self.i);
        self.i += 1;
    }
    fn value(&mut self) -> J {
        self.ws();
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.b[self.i] == b'}' {
                    self.i += 1;
                    return J::Obj(v);
                }
                loop {
                    self.ws();
                    let J::Str(k) = self.value() else { panic!("JSON: key") };
                    self.eat(b':');
                    let val = self.value();
                    v.push((k, val));
                    self.ws();
                    self.i += 1;
                    if self.b[self.i - 1] == b'}' {
                        return J::Obj(v);
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.b[self.i] == b']' {
                    self.i += 1;
                    return J::Arr(v);
                }
                loop {
                    v.push(self.value());
                    self.ws();
                    self.i += 1;
                    if self.b[self.i - 1] == b']' {
                        return J::Arr(v);
                    }
                }
            }
            b'"' => {
                self.i += 1;
                let s = self.i;
                while self.b[self.i] != b'"' {
                    assert_ne!(self.b[self.i], b'\\', "JSON: escapes not supported");
                    self.i += 1;
                }
                self.i += 1;
                J::Str(String::from_utf8_lossy(&self.b[s..self.i - 1]).into_owned())
            }
            b'n' => {
                self.i += 4;
                J::Null
            }
            b't' => {
                self.i += 4;
                J::Bool(true)
            }
            b'f' => {
                self.i += 5;
                J::Bool(false)
            }
            _ => {
                let neg = self.b[self.i] == b'-';
                if neg {
                    self.i += 1;
                }
                let mut n: i64 = 0;
                while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                    n = n * 10 + (self.b[self.i] - b'0') as i64;
                    self.i += 1;
                }
                assert!(!matches!(self.b.get(self.i), Some(b'.' | b'e' | b'E')), "JSON: float");
                J::Num(if neg { -n } else { n })
            }
        }
    }
}

fn parse(text: &[u8]) -> J {
    Parser { b: text, i: 0 }.value()
}

// ---------------------------------------------------------------------------
// Test bus
// ---------------------------------------------------------------------------

const PIN_R: u8 = 1;
const PIN_W: u8 = 2;
const PIN_M: u8 = 4;
const PIN_I: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tick {
    addr: u16,
    /// Second acceptable address (IR before the R increment).
    alt: Option<u16>,
    data: Option<u8>,
    pins: u8,
}

struct SstBus {
    mem: Vec<u8>,
    ticks: Vec<Tick>,
    ports: Vec<(u16, u8, bool)>,
    /// Values for port reads, taken from the test.
    port_reads: Vec<u8>,
    last_refresh: u16,
}

impl SstBus {
    fn tick(&mut self, addr: u16, data: Option<u8>, pins: u8) {
        self.ticks.push(Tick { addr, alt: None, data, pins });
    }
}

impl Bus for SstBus {
    fn fetch(&mut self, addr: u16, ir: u16) -> u8 {
        let v = self.mem[addr as usize];
        self.tick(addr, None, 0);
        self.tick(addr, None, PIN_R | PIN_M);
        self.tick(ir, Some(v), 0);
        self.tick(ir, None, 0);
        self.last_refresh = ir;
        v
    }
    fn read(&mut self, addr: u16) -> u8 {
        let v = self.mem[addr as usize];
        self.tick(addr, None, 0);
        self.tick(addr, None, PIN_R | PIN_M);
        self.tick(addr, Some(v), 0);
        v
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.tick(addr, None, 0);
        self.tick(addr, Some(value), PIN_W | PIN_M);
        self.tick(addr, None, 0);
        self.mem[addr as usize] = value;
    }
    fn internal(&mut self, addr: u16, n: u32) {
        let r = self.last_refresh;
        let ir_after = (r & 0xFF80) | (r.wrapping_add(1) & 0x7F);
        let alt = (addr == ir_after).then_some(r);
        for _ in 0..n {
            self.ticks.push(Tick { addr, alt, data: None, pins: 0 });
        }
    }
    fn input(&mut self, port: u16) -> u8 {
        let v = if self.ports.len() < self.port_reads.len() { self.port_reads[self.ports.len()] } else { 0xFF };
        self.tick(port, None, 0);
        self.tick(port, None, 0);
        self.tick(port, None, PIN_R | PIN_I);
        self.tick(port, Some(v), 0);
        self.ports.push((port, v, false));
        v
    }
    fn output(&mut self, port: u16, value: u8) {
        self.tick(port, None, 0);
        self.tick(port, None, 0);
        self.tick(port, Some(value), PIN_W | PIN_I);
        self.tick(port, None, 0);
        self.ports.push((port, value, true));
    }
    fn int_ack(&mut self) -> u8 {
        panic!("no interrupts in SingleStepTests");
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

// ---------------------------------------------------------------------------
// Running one test
// ---------------------------------------------------------------------------

/// Comparison categories, reported separately.
#[derive(Clone, Copy)]
enum Cat {
    Regs,
    Mem,
    Q,
    Wz,
    EiP,
    CycleCount,
    CycleBus,
    Ports,
}
const NCAT: usize = 8;
const CAT_NAMES: [&str; NCAT] = [
    "registers (incl. R, I, IFFs, IM)",
    "memory",
    "Q",
    "MEMPTR (WZ)",
    "EI / LD A,I-R latches",
    "T-state count",
    "per-T-state bus (addr/data/pins)",
    "I/O ports",
];

fn n(s: &J, k: &str) -> u16 {
    s.at(k).num() as u16
}

fn load_state(cpu: &mut Z80, s: &J) {
    let pair = |h: &str, l: &str| (n(s, h) << 8) | n(s, l);
    cpu.af = pair("a", "f");
    cpu.bc = pair("b", "c");
    cpu.de = pair("d", "e");
    cpu.hl = pair("h", "l");
    cpu.af_alt = n(s, "af_");
    cpu.bc_alt = n(s, "bc_");
    cpu.de_alt = n(s, "de_");
    cpu.hl_alt = n(s, "hl_");
    cpu.ix = n(s, "ix");
    cpu.iy = n(s, "iy");
    cpu.sp = n(s, "sp");
    cpu.pc = n(s, "pc");
    cpu.wz = n(s, "wz");
    cpu.i = n(s, "i") as u8;
    cpu.r = n(s, "r") as u8;
    cpu.iff1 = n(s, "iff1") != 0;
    cpu.iff2 = n(s, "iff2") != 0;
    cpu.im = n(s, "im") as u8;
    cpu.q = n(s, "q") as u8;
    cpu.ei_pending = n(s, "ei") != 0;
    cpu.ld_a_ir = n(s, "p") != 0;
    cpu.halted = false;
    cpu.nmi_pending = false;
}

/// Returns a bit set of failed categories and a description of the first
/// difference.
fn run_test(t: &J, bus: &mut SstBus) -> (u32, String) {
    let init = t.at("initial");
    let fin = t.at("final");
    let mut cpu = Z80::new();
    load_state(&mut cpu, init);
    let ram: Vec<(u16, u8)> =
        init.at("ram").arr().iter().map(|e| (e.arr()[0].num() as u16, e.arr()[1].num() as u8)).collect();
    for &(a, v) in &ram {
        bus.mem[a as usize] = v;
    }
    let want_ports: Vec<(u16, u8, bool)> = t
        .get("ports")
        .map(|p| {
            p.arr()
                .iter()
                .map(|e| {
                    let e = e.arr();
                    (e[0].num() as u16, e[1].num() as u8, e[2].str() == "w")
                })
                .collect()
        })
        .unwrap_or_default();
    bus.ticks.clear();
    bus.ports.clear();
    bus.port_reads = want_ports.iter().filter(|p| !p.2).map(|p| p.1).collect();
    bus.last_refresh = 0;

    cpu.step(bus);

    let mut fail = 0u32;
    let mut why = String::new();
    let mut flag = |c: Cat, msg: String| {
        if fail == 0 {
            why = msg;
        }
        fail |= 1 << c as u32;
    };

    let mut want = Z80::new();
    load_state(&mut want, fin);
    let mut got_regs = cpu.clone();
    got_regs.q = 0;
    got_regs.wz = 0;
    got_regs.ei_pending = false;
    got_regs.ld_a_ir = false;
    got_regs.halted = false;
    let mut want_regs = want.clone();
    want_regs.q = 0;
    want_regs.wz = 0;
    want_regs.ei_pending = false;
    want_regs.ld_a_ir = false;
    if got_regs != want_regs {
        flag(Cat::Regs, format!("registers\n   got  {got_regs:?}\n   want {want_regs:?}"));
    }
    if cpu.q != want.q {
        flag(Cat::Q, format!("Q {:02x} want {:02x}", cpu.q, want.q));
    }
    if cpu.wz != want.wz {
        flag(Cat::Wz, format!("WZ {:04x} want {:04x}", cpu.wz, want.wz));
    }
    if cpu.ei_pending != want.ei_pending || cpu.ld_a_ir != want.ld_a_ir {
        flag(
            Cat::EiP,
            format!("ei {} p {} want ei {} p {}", cpu.ei_pending, cpu.ld_a_ir, want.ei_pending, want.ld_a_ir),
        );
    }
    for e in fin.at("ram").arr() {
        let (a, v) = (e.arr()[0].num() as u16, e.arr()[1].num() as u8);
        if bus.mem[a as usize] != v {
            flag(Cat::Mem, format!("mem[{a:04x}] = {:02x} want {v:02x}", bus.mem[a as usize]));
            break;
        }
    }

    let cycles = t.at("cycles").arr();
    if cycles.len() != bus.ticks.len() {
        flag(Cat::CycleCount, format!("{} T-states, want {}", bus.ticks.len(), cycles.len()));
    }
    for (i, (c, g)) in cycles.iter().zip(bus.ticks.iter()).enumerate() {
        let c = c.arr();
        let addr = c[0].opt_num().map(|a| a as u16);
        let data = c[1].opt_num().map(|d| d as u8);
        let pins = c[2].str().bytes().fold(0u8, |p, ch| {
            p | match ch {
                b'r' => PIN_R,
                b'w' => PIN_W,
                b'm' => PIN_M,
                b'i' => PIN_I,
                _ => 0,
            }
        });
        let addr_ok = addr.is_none_or(|a| a == g.addr || Some(a) == g.alt);
        if !addr_ok || data != g.data || pins != g.pins {
            flag(
                Cat::CycleBus,
                format!("T{i}: got {:04x} {:?} {:x} want {:?} {:?} {:x}", g.addr, g.data, g.pins, addr, data, pins),
            );
            break;
        }
    }
    if bus.ports != want_ports {
        flag(Cat::Ports, format!("ports {:?} want {:?}", bus.ports, want_ports));
    }

    // Clean the shared memory for the next test.
    for &(a, _) in &ram {
        bus.mem[a as usize] = 0;
    }
    for tk in &bus.ticks {
        if tk.pins == PIN_W | PIN_M {
            bus.mem[tk.addr as usize] = 0;
        }
    }
    (fail, why)
}

#[test]
fn single_step_tests() {
    let dir = std::env::var("SST_Z80_DIR").unwrap_or_else(|_| "/root/thingy/third_party/sst-z80/v1".into());
    let filter = std::env::var("SST_FILTER").ok();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        println!("SKIPPED: SingleStepTests data not found in {dir} (set SST_Z80_DIR)");
        return;
    };
    let mut files: Vec<_> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter(|p| filter.as_ref().is_none_or(|f| p.file_name().unwrap().to_string_lossy().contains(f.as_str())))
        .collect();
    files.sort();
    if files.is_empty() {
        println!("SKIPPED: no SingleStepTests JSON files in {dir}");
        return;
    }

    let next = AtomicUsize::new(0);
    let total = AtomicUsize::new(0);
    // per category: failing tests; plus the files with failures
    let cat_fails = Mutex::new([0usize; NCAT]);
    let bad_files: Mutex<Vec<(String, u32, usize, String)>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut bus = SstBus {
                    mem: vec![0; 0x10000],
                    ticks: Vec::with_capacity(64),
                    ports: Vec::new(),
                    port_reads: Vec::new(),
                    last_refresh: 0,
                };
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = files.get(i) else { break };
                    let text = std::fs::read(path).unwrap();
                    let tests = parse(&text);
                    let mut mask = 0u32;
                    let mut nfail = 0;
                    let mut first = String::new();
                    let mut counts = [0usize; NCAT];
                    for t in tests.arr() {
                        let (f, why) = run_test(t, &mut bus);
                        if f != 0 {
                            if nfail == 0 {
                                first = format!("{}: {why}", t.at("name").str());
                            }
                            nfail += 1;
                            mask |= f;
                            for (c, count) in counts.iter_mut().enumerate() {
                                if f & (1 << c) != 0 {
                                    *count += 1;
                                }
                            }
                        }
                    }
                    total.fetch_add(tests.arr().len(), Ordering::Relaxed);
                    let mut cf = cat_fails.lock().unwrap();
                    for c in 0..NCAT {
                        cf[c] += counts[c];
                    }
                    drop(cf);
                    if mask != 0 {
                        let name = path.file_name().unwrap().to_string_lossy().into_owned();
                        bad_files.lock().unwrap().push((name, mask, nfail, first));
                    }
                }
            });
        }
    });

    let total = total.into_inner();
    let cat_fails = cat_fails.into_inner().unwrap();
    let mut bad = bad_files.into_inner().unwrap();
    bad.sort();
    println!("SingleStepTests: {} files, {} tests", files.len(), total);
    for c in 0..NCAT {
        println!("  {:34} {:>8} passed, {:>6} failed", CAT_NAMES[c], total - cat_fails[c], cat_fails[c]);
    }
    for (name, mask, nfail, first) in bad.iter().take(60) {
        let cats: Vec<&str> = (0..NCAT).filter(|c| mask & (1 << c) != 0).map(|c| CAT_NAMES[c]).collect();
        println!("FAIL {name}: {nfail} tests [{}]\n     first: {first}", cats.join(", "));
    }
    assert!(bad.is_empty(), "{} SingleStepTests files had failures", bad.len());
}
