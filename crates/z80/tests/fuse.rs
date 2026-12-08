//! The FUSE Z80 test suite (tests/data/tests.in, tests.expected; format in
//! tests/data/README), compared on the final state AND on the complete bus
//! event log (MC/MR/MW/PC/PR/PW lines with their T-states).
//!
//! The test bus keeps the T-state counter (the bus owns the clock) and turns
//! every `Bus` call into FUSE events:
//!
//! * `fetch` at t: `t MC addr`, `t+4 MR addr data`
//! * `read`/`write` at t: `t MC addr`, `t+3 MR/MW addr data`
//! * `internal(addr, n)` at t: `t+i MC addr` for each of the n T-states
//! * `input`/`output` at t: FUSE's Spectrum I/O contention pattern around
//!   `t+1 PR/PW port data` (the FUSE harness returns A15-A8 on reads)
//!
//! Three documented differences are accepted, each only in its exact form
//! (the harness checks the precise expected change, see `classify`):
//!
//! 1. JR cc / DJNZ not taken: the Z80 reads the displacement byte in a
//!    normal 3 T memory cycle; FUSE contends that cycle but logs no `MR`.
//!    The logs must be identical after removing exactly that one `MR`.
//! 2. HALT: FUSE keeps PC on the HALT opcode, this core (like the chip and
//!    SingleStepTests) leaves PC after it. Expected PC + 1 is accepted when
//!    the expected state is halted.
//! 3. Repeating block instructions: FUSE 1.8 predates the 2018 findings, so
//!    for a final step that repeated an LDxR/CPxR/INxR/OTxR the expectation
//!    is corrected by the published rule (X/Y = bits 13/11 of PC; for the
//!    I/O forms also H and P/V, and MEMPTR = PC + 1) before comparing. The
//!    correction is computed here from FUSE's own expected values, so it is
//!    an independent check of the core's implementation.

use z80::{Bus, Z80};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Event {
    t: u32,
    kind: &'static str,
    addr: u16,
    data: Option<u8>,
}

impl std::fmt::Display for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.data {
            Some(d) => write!(f, "{:5} {} {:04x} {:02x}", self.t, self.kind, self.addr, d),
            None => write!(f, "{:5} {} {:04x}", self.t, self.kind, self.addr),
        }
    }
}

struct FuseBus {
    mem: Vec<u8>,
    t: u32,
    events: Vec<Event>,
}

impl FuseBus {
    fn ev(&mut self, t: u32, kind: &'static str, addr: u16, data: Option<u8>) {
        self.events.push(Event { t, kind, addr, data });
    }

    fn io(&mut self, port: u16, kind: &'static str, data: u8) {
        let t = self.t;
        let high = port & 0xC000 == 0x4000;
        if high {
            self.ev(t, "PC", port, None);
        }
        self.ev(t + 1, kind, port, Some(data));
        if port & 1 == 0 {
            self.ev(t + 1, "PC", port, None);
        } else if high {
            for i in 1..4 {
                self.ev(t + i, "PC", port, None);
            }
        }
        self.t += 4;
    }
}

impl Bus for FuseBus {
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        let v = self.mem[addr as usize];
        self.ev(self.t, "MC", addr, None);
        self.ev(self.t + 4, "MR", addr, Some(v));
        self.t += 4;
        v
    }
    fn read(&mut self, addr: u16) -> u8 {
        let v = self.mem[addr as usize];
        self.ev(self.t, "MC", addr, None);
        self.ev(self.t + 3, "MR", addr, Some(v));
        self.t += 3;
        v
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ev(self.t, "MC", addr, None);
        self.ev(self.t + 3, "MW", addr, Some(value));
        self.mem[addr as usize] = value;
        self.t += 3;
    }
    fn internal(&mut self, addr: u16, n: u32) {
        for i in 0..n {
            self.ev(self.t + i, "MC", addr, None);
        }
        self.t += n;
    }
    fn input(&mut self, port: u16) -> u8 {
        let v = (port >> 8) as u8;
        self.io(port, "PR", v);
        v
    }
    fn output(&mut self, port: u16, value: u8) {
        self.io(port, "PW", value);
    }
    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    /// AF BC DE HL AF' BC' DE' HL' IX IY SP PC MEMPTR
    reg: [u16; 13],
    i: u8,
    r: u8,
    iff1: bool,
    iff2: bool,
    im: u8,
    halted: bool,
    tstates: u32,
}

const REG_NAMES: [&str; 13] =
    ["AF", "BC", "DE", "HL", "AF'", "BC'", "DE'", "HL'", "IX", "IY", "SP", "PC", "MEMPTR"];

fn parse_state(l1: &str, l2: &str) -> State {
    let mut s = State::default();
    let r: Vec<u16> = l1.split_whitespace().map(|x| u16::from_str_radix(x, 16).unwrap()).collect();
    assert_eq!(r.len(), 13, "register line {l1:?}");
    s.reg.copy_from_slice(&r);
    let f: Vec<&str> = l2.split_whitespace().collect();
    assert_eq!(f.len(), 7, "state line {l2:?}");
    s.i = u8::from_str_radix(f[0], 16).unwrap();
    s.r = u8::from_str_radix(f[1], 16).unwrap();
    s.iff1 = f[2] != "0";
    s.iff2 = f[3] != "0";
    s.im = f[4].parse().unwrap();
    s.halted = f[5] != "0";
    s.tstates = f[6].parse().unwrap();
    s
}

/// "addr b b b ... -1" applied to `mem`; false for the terminating "-1".
fn apply_mem(line: &str, mem: &mut [u8]) -> bool {
    let mut it = line.split_whitespace();
    let a = it.next().unwrap();
    if a == "-1" {
        return false;
    }
    let start = usize::from_str_radix(a, 16).unwrap();
    for (addr, b) in (start..).zip(it.take_while(|&b| b != "-1")) {
        mem[addr & 0xFFFF] = u8::from_str_radix(b, 16).unwrap();
    }
    true
}

struct Test {
    name: String,
    input: State,
    mem: Vec<u8>,
    want: State,
    want_mem: Vec<u8>,
    want_events: Vec<Event>,
}

fn load() -> Vec<Test> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");
    let tin = std::fs::read_to_string(format!("{dir}/tests.in")).unwrap();
    let texp = std::fs::read_to_string(format!("{dir}/tests.expected")).unwrap();
    let mut lin = tin.lines().peekable();
    let mut lexp = texp.lines().peekable();
    let mut tests = Vec::new();
    loop {
        while lin.peek().is_some_and(|l| l.trim().is_empty()) {
            lin.next();
        }
        let Some(name) = lin.next() else { break };
        let input = parse_state(lin.next().unwrap(), lin.next().unwrap());
        let mut mem = vec![0u8; 0x10000];
        while apply_mem(lin.next().unwrap(), &mut mem) {}

        while lexp.peek().is_some_and(|l| l.trim().is_empty()) {
            lexp.next();
        }
        assert_eq!(lexp.next().unwrap(), name, "tests.in / tests.expected out of step");
        let mut want_events = Vec::new();
        let regs = loop {
            let l = lexp.next().unwrap();
            if !l.starts_with(' ') {
                break l;
            }
            let f: Vec<&str> = l.split_whitespace().collect();
            let kind = match f[1] {
                "MC" => "MC",
                "MR" => "MR",
                "MW" => "MW",
                "PC" => "PC",
                "PR" => "PR",
                "PW" => "PW",
                k => panic!("unknown event {k}"),
            };
            want_events.push(Event {
                t: f[0].parse().unwrap(),
                kind,
                addr: u16::from_str_radix(f[2], 16).unwrap(),
                data: f.get(3).map(|d| u8::from_str_radix(d, 16).unwrap()),
            });
        };
        let want = parse_state(regs, lexp.next().unwrap());
        let mut want_mem = mem.clone();
        for l in lexp.by_ref() {
            if l.trim().is_empty() {
                break;
            }
            apply_mem(l, &mut want_mem);
        }
        tests.push(Test { name: name.to_string(), input, mem, want, want_mem, want_events });
    }
    tests
}

fn run(t: &Test) -> (State, Vec<u8>, Vec<Event>) {
    let mut cpu = Z80::new();
    let r = &t.input.reg;
    cpu.af = r[0];
    cpu.bc = r[1];
    cpu.de = r[2];
    cpu.hl = r[3];
    cpu.af_alt = r[4];
    cpu.bc_alt = r[5];
    cpu.de_alt = r[6];
    cpu.hl_alt = r[7];
    cpu.ix = r[8];
    cpu.iy = r[9];
    cpu.sp = r[10];
    cpu.pc = r[11];
    cpu.wz = r[12];
    cpu.i = t.input.i;
    cpu.r = t.input.r;
    cpu.iff1 = t.input.iff1;
    cpu.iff2 = t.input.iff2;
    cpu.im = t.input.im;
    cpu.halted = t.input.halted;
    let mut bus = FuseBus { mem: t.mem.clone(), t: 0, events: Vec::new() };
    while bus.t < t.input.tstates {
        cpu.step(&mut bus);
    }
    let got = State {
        reg: [
            cpu.af, cpu.bc, cpu.de, cpu.hl, cpu.af_alt, cpu.bc_alt, cpu.de_alt, cpu.hl_alt, cpu.ix,
            cpu.iy, cpu.sp, cpu.pc, cpu.wz,
        ],
        i: cpu.i,
        r: cpu.r,
        iff1: cpu.iff1,
        iff2: cpu.iff2,
        im: cpu.im,
        halted: cpu.halted,
        tstates: bus.t,
    };
    (got, bus.mem, bus.events)
}

fn state_diff(got: &State, want: &State) -> String {
    let mut d = String::new();
    for ((name, g), w) in REG_NAMES.iter().zip(got.reg).zip(want.reg) {
        if g != w {
            d += &format!(" {name}={g:04x}(want {w:04x})");
        }
    }
    let pairs = [
        ("I", got.i as u32, want.i as u32),
        ("R", got.r as u32, want.r as u32),
        ("IFF1", got.iff1 as u32, want.iff1 as u32),
        ("IFF2", got.iff2 as u32, want.iff2 as u32),
        ("IM", got.im as u32, want.im as u32),
        ("halted", got.halted as u32, want.halted as u32),
        ("T", got.tstates, want.tstates),
    ];
    for (n, g, w) in pairs {
        if g != w {
            d += &format!(" {n}={g}(want {w})");
        }
    }
    d
}

/// Known difference 1: identical after dropping one MR of the displacement
/// byte of a JR cc / DJNZ.
fn only_jr_displacement_read(t: &Test, got: &[Event]) -> bool {
    if got.len() != t.want_events.len() + 1 {
        return false;
    }
    (0..got.len()).any(|skip| {
        let e = got[skip];
        let op = t.mem[e.addr.wrapping_sub(1) as usize];
        e.kind == "MR"
            && matches!(op, 0x10 | 0x20 | 0x28 | 0x30 | 0x38)
            && got.iter().enumerate().filter(|&(i, _)| i != skip).map(|(_, e)| e).eq(t.want_events.iter())
    })
}

/// Known difference 3: FUSE's expectation corrected for the flags and MEMPTR
/// of a repeating block instruction, or None if the test did not end with one.
fn block_repeat_correction(t: &Test) -> Option<State> {
    let pc = t.want.reg[11];
    let op = t.mem[pc.wrapping_add(1) as usize];
    let repeats = pc == t.input.reg[11]
        && t.mem[pc as usize] == 0xED
        && matches!(op, 0xB0..=0xB3 | 0xB8..=0xBB);
    if !repeats {
        return None;
    }
    let mut w = t.want.clone();
    let mut f = (w.reg[0] as u8 & !0x28) | ((pc >> 8) as u8 & 0x28);
    if op & 3 >= 2 {
        // INxR / OTxR. B is the decremented counter; N is bit 7 of the data.
        let b = (w.reg[1] >> 8) as u8;
        let odd = |v: u8| v.count_ones() & 1 == 1;
        if f & 0x01 != 0 {
            f &= !0x10;
            let (bb, h) = if f & 0x02 != 0 {
                (b.wrapping_sub(1), b & 0x0F == 0x00)
            } else {
                (b.wrapping_add(1), b & 0x0F == 0x0F)
            };
            if odd(bb & 7) {
                f ^= 0x04;
            }
            if h {
                f |= 0x10;
            }
        } else if odd(b & 7) {
            f ^= 0x04;
        }
        w.reg[12] = pc.wrapping_add(1);
    }
    w.reg[0] = (w.reg[0] & 0xFF00) | f as u16;
    Some(w)
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Pass,
    KnownJr,
    KnownHalt,
    KnownBlock,
    Fail(String),
}

fn classify(t: &Test) -> Outcome {
    let (got, mem, events) = run(t);
    let mem_ok = mem == t.want_mem;
    let ev_ok = events == t.want_events;
    let jr_ok = !ev_ok && only_jr_displacement_read(t, &events);

    let mut want = t.want.clone();
    let mut known = None;
    if got != want {
        if want.halted && got.halted && got.reg[11] == want.reg[11].wrapping_add(1) {
            want.reg[11] = want.reg[11].wrapping_add(1);
            known = Some(Outcome::KnownHalt);
        } else if let Some(w) = block_repeat_correction(t) {
            want = w;
            known = Some(Outcome::KnownBlock);
        }
    }
    let state_ok = got == want && mem_ok;
    if !state_ok || !(ev_ok || jr_ok) {
        let mut msg = String::new();
        if got != want {
            msg += &format!(" state:{}", state_diff(&got, &want));
        }
        if !mem_ok {
            let a = (0..0x10000).find(|&a| mem[a] != t.want_mem[a]).unwrap();
            msg += &format!(" mem[{a:04x}]={:02x}(want {:02x})", mem[a], t.want_mem[a]);
        }
        if !(ev_ok || jr_ok) {
            msg += &format!("\n    events ({} got | {} expected):", events.len(), t.want_events.len());
            for i in 0..events.len().max(t.want_events.len()) {
                let g = events.get(i).map(|e| e.to_string()).unwrap_or_default();
                let w = t.want_events.get(i).map(|e| e.to_string()).unwrap_or_default();
                msg += &format!("\n      {g:22} | {w}{}", if g != w { "   <--" } else { "" });
            }
        }
        return Outcome::Fail(msg);
    }
    match (known, jr_ok) {
        (Some(k), false) => k,
        (None, true) => Outcome::KnownJr,
        (None, false) => Outcome::Pass,
        (Some(_), true) => Outcome::Fail(" two known differences at once".into()),
    }
}

#[test]
fn fuse_suite() {
    let tests = load();
    assert_eq!(tests.len(), 1356);
    let mut pass = 0;
    let mut known: Vec<(String, &str)> = Vec::new();
    let mut fails = Vec::new();
    for t in &tests {
        match classify(t) {
            Outcome::Pass => pass += 1,
            Outcome::KnownJr => known.push((t.name.clone(), "JR/DJNZ not taken: displacement MR")),
            Outcome::KnownHalt => known.push((t.name.clone(), "HALT: PC after the opcode")),
            Outcome::KnownBlock => known.push((t.name.clone(), "block repeat flags/MEMPTR (2018 rule)")),
            Outcome::Fail(m) => fails.push(format!("FAIL {}{}", t.name, m)),
        }
    }
    println!("FUSE tests: {}", tests.len());
    println!("  identical state and bus events: {pass}");
    println!("  known documented differences:   {}", known.len());
    for (n, why) in &known {
        println!("    {n:10} {why}");
    }
    println!("  failed:                         {}", fails.len());
    for f in fails.iter().take(40) {
        println!("{f}");
    }
    assert!(fails.is_empty(), "{} FUSE tests failed", fails.len());
    // Pin the known set so that any change in it is noticed.
    assert_eq!(known.iter().filter(|k| k.1.starts_with("JR")).count(), 5);
    assert_eq!(known.iter().filter(|k| k.1.starts_with("HALT")).count(), 1);
    assert_eq!(known.iter().filter(|k| k.1.starts_with("block")).count(), 5);
}
