//! Instruction timing from the emulator's own Z80 core (`crates/z80`):
//! the instruction runs on a bus that counts T-states (4 per opcode
//! fetch, 3 per memory access, the core's internal cycles), so the
//! figures are the emulator's, not a second table. Conditional
//! instructions run twice, once with every flag clear and B = BC = 1,
//! once with every flag set and B = BC = 2: the run that jumps (or
//! repeats) is "taken". The flags an instruction changes are found the
//! same way, over a set of seeded register states.

use z80::{Bus, Z80};

/// The timing of one instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstrTiming {
    /// The instruction as the disassembler reads it (upper case).
    pub text: String,
    pub bytes: Vec<u8>,
    /// T-states (uncontended); a conditional instruction: when taken.
    pub t: u32,
    /// A conditional instruction: T-states when not taken.
    pub t_not: Option<u32>,
    /// The flags it may change (`S Z H P/V N C`), empty if none.
    pub flags: String,
    /// Code in contended memory ($4000-$7FFF on a 48K): the fewest and
    /// most T-states over the ULA's 8-T-state pattern, when the
    /// instruction runs during the screen's lines (`None`: the code is
    /// not in contended memory or its address is unknown).
    pub contended: Option<(u32, u32)>,
}

impl InstrTiming {
    /// "13/8 T" or "7 T".
    pub fn t_text(&self) -> String {
        match self.t_not {
            Some(n) => format!("{}/{} T", self.t, n),
            None => format!("{} T", self.t),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cycle {
    /// A memory cycle (fetch 4 T, read/write 3 T) at an address.
    Mem(u16, u32),
    /// `n` internal T-states with an address on the bus.
    Internal(u16, u32),
    /// I/O (4 T; the ULA's I/O contention is not modelled here).
    Io(u32),
}

struct Count {
    code: Vec<u8>,
    at: u16,
    writes: Vec<(u16, u8)>,
    t: u32,
    cycles: Vec<Cycle>,
}

impl Count {
    fn peek(&self, a: u16) -> u8 {
        if let Some((_, v)) = self.writes.iter().rev().find(|(w, _)| *w == a) {
            return *v;
        }
        self.code.get(a.wrapping_sub(self.at) as usize).copied().unwrap_or(0)
    }
}

impl Bus for Count {
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        self.t += 4;
        self.cycles.push(Cycle::Mem(addr, 4));
        self.peek(addr)
    }
    fn read(&mut self, addr: u16) -> u8 {
        self.t += 3;
        self.cycles.push(Cycle::Mem(addr, 3));
        self.peek(addr)
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.t += 3;
        self.cycles.push(Cycle::Mem(addr, 3));
        self.writes.push((addr, value));
    }
    fn internal(&mut self, addr: u16, n: u32) {
        self.t += n;
        self.cycles.push(Cycle::Internal(addr, n));
    }
    fn input(&mut self, _port: u16) -> u8 {
        self.t += 4;
        self.cycles.push(Cycle::Io(4));
        0xFF
    }
    fn output(&mut self, _port: u16, _value: u8) {
        self.t += 4;
        self.cycles.push(Cycle::Io(4));
    }
    fn int_ack(&mut self) -> u8 {
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

/// Data the instruction may touch lives here (uncontended RAM).
const DATA: u16 = 0xC000;

fn run(bytes: &[u8], addr: u16, setup: &dyn Fn(&mut Z80)) -> (Z80, Count) {
    let mut cpu = Z80::new();
    cpu.pc = addr;
    cpu.sp = 0xFF00;
    cpu.hl = DATA;
    cpu.de = DATA + 0x100;
    cpu.ix = DATA;
    cpu.iy = DATA;
    cpu.i = 0x3F;
    setup(&mut cpu);
    let mut bus = Count { code: bytes.to_vec(), at: addr, writes: Vec::new(), t: 0, cycles: Vec::new() };
    cpu.step(&mut bus);
    (cpu, bus)
}

/// The 48K ULA's wait states for an access starting at each T-state of
/// an 8-T-state group during a screen line (the pattern `crates/zx`'s
/// `Timing` uses for the 16K/48K/128K ULA).
const ULA: [u32; 8] = [6, 5, 4, 3, 2, 1, 0, 0];

fn contended(a: u16) -> bool {
    (0x4000..0x8000).contains(&a)
}

/// T-states of a recorded cycle sequence starting at phase `phase` of
/// the ULA's pattern, every contended access delayed.
fn with_contention(cycles: &[Cycle], phase: u32) -> u32 {
    let mut t = phase;
    for c in cycles {
        match *c {
            Cycle::Mem(a, n) => {
                if contended(a) {
                    t += ULA[(t % 8) as usize];
                }
                t += n;
            }
            Cycle::Internal(a, n) => {
                for _ in 0..n {
                    if contended(a) {
                        t += ULA[(t % 8) as usize];
                    }
                    t += 1;
                }
            }
            Cycle::Io(n) => t += n,
        }
    }
    t - phase
}

/// Time the instruction whose bytes are `bytes` at address `addr`
/// (`known`: the address is where the code really is, so contention can
/// be worked out).
pub fn time(bytes: &[u8], addr: u16, known: bool) -> Option<InstrTiming> {
    time_with(bytes, addr, known, true)
}

fn time_with(bytes: &[u8], addr: u16, known: bool, want_flags: bool) -> Option<InstrTiming> {
    if bytes.is_empty() {
        return None;
    }
    let peek = |a: u16| bytes.get(a.wrapping_sub(addr) as usize).copied().unwrap_or(0);
    let (text, len) = z80::disassemble(peek, addr);
    let len = (len as usize).clamp(1, 4).min(bytes.len());
    let bytes = &bytes[..len];
    let next = addr.wrapping_add(len as u16);
    // Three states: every flag clear with B = 1 (DJNZ, INIR... end), every
    // flag set with B = BC = 2 (all repeat), BC = 1 (LDIR, CPIR... end).
    let states: [(u16, u16); 3] = [(0x5500, 0x0101), (0x55FF, 0x0202), (0x5500, 0x0001)];
    let runs: Vec<(u32, bool, Vec<Cycle>)> = states
        .iter()
        .map(|&(af, bc)| {
            let (c, b) = run(bytes, addr, &|c: &mut Z80| {
                c.af = af;
                c.bc = bc;
            });
            (b.t, c.pc != next, b.cycles)
        })
        .collect();
    let taken = runs.iter().filter(|r| r.1).max_by_key(|r| r.0);
    let not = runs.iter().filter(|r| !r.1).min_by_key(|r| r.0);
    let (t, t_not, cycles) = match (taken, not) {
        (Some(a), Some(b)) if a.0 != b.0 => (a.0, Some(b.0), a.2.clone()),
        (Some(a), _) => (a.0, None, a.2.clone()),
        (None, Some(b)) => (b.0, None, b.2.clone()),
        (None, None) => return None,
    };
    // Flags: every documented flag any of a set of seeded states changes.
    let mut changed = 0u8;
    let mut seed: u32 = 0x1234_5678;
    for _ in 0..if want_flags { 24 } else { 0 } {
        let mut r = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 8) as u16
        };
        let (af, bc, de, hl) = (r(), r(), r(), r());
        let setup = |c: &mut Z80| {
            c.af = af;
            c.bc = bc;
            c.de = (de & 0x3FFF) | DATA;
            c.hl = (hl & 0x3FFF) | DATA;
        };
        let (c, _) = run(bytes, addr, &setup);
        changed |= (c.af as u8) ^ (af as u8);
    }
    let names = [(0x80, "S"), (0x40, "Z"), (0x10, "H"), (0x04, "P/V"), (0x02, "N"), (0x01, "C")];
    let flags: Vec<&str> = names.iter().filter(|(m, _)| changed & m != 0).map(|(_, n)| *n).collect();
    let contended = (known && (addr..addr.wrapping_add(len as u16)).any(contended)).then(|| {
        let all: Vec<u32> = (0..8).map(|p| with_contention(&cycles, p)).collect();
        (*all.iter().min().unwrap(), *all.iter().max().unwrap())
    });
    Some(InstrTiming { text, bytes: bytes.to_vec(), t, t_not, flags: flags.join(" "), contended })
}

/// Time every instruction of a run of code bytes (a source line's
/// output): (taken, not taken) summed, as the compiler's listing sums a
/// line's instructions.
pub fn time_run(bytes: &[u8], addr: u16) -> (u32, u32) {
    let (mut t, mut t_not, mut i) = (0, 0, 0usize);
    while i < bytes.len() {
        let Some(x) = time_with(&bytes[i..], addr.wrapping_add(i as u16), false, false) else { break };
        t += x.t;
        t_not += x.t_not.unwrap_or(x.t);
        i += x.bytes.len().max(1);
    }
    (t, t_not)
}
