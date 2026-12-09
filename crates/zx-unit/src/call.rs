//! Calling one routine on a machine: registers and memory in, a return
//! address on the stack, run instruction by instruction (exact T-states)
//! until the routine returns to it or something else ends the run, and
//! what it did. Shared by the test runner and the AI designer's
//! `call_routine` tool.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use zx::Machine;
use zx::z80::Z80;

/// Default run limit, in frames.
pub const DEFAULT_FRAMES: u64 = 2;
/// The most frames one call may run.
pub const MAX_CALL_FRAMES: u64 = 100;

/// A CPU register (or pair) a test sets or checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reg {
    A,
    F,
    B,
    C,
    D,
    E,
    H,
    L,
    I,
    AF,
    BC,
    DE,
    HL,
    IX,
    IY,
    SP,
    PC,
    AltAF,
    AltBC,
    AltDE,
    AltHL,
}

impl Reg {
    /// Registers a call may set (`registers`): 8-bit and 16-bit, not SP
    /// (`sp`), PC (`routine`) or I.
    pub const INPUTS: [&'static str; 14] = ["A", "F", "B", "C", "D", "E", "H", "L", "AF", "BC", "DE", "HL", "IX", "IY"];

    /// `A`, `hl`, `IX`; `I`, `SP` and `PC` too (checks only). The
    /// alternate set is `alt.AF` (or `AF'`).
    pub fn parse(name: &str) -> Option<Reg> {
        let n = name.trim().to_ascii_uppercase();
        let alt = |r| match r {
            "AF" => Some(Reg::AltAF),
            "BC" => Some(Reg::AltBC),
            "DE" => Some(Reg::AltDE),
            "HL" => Some(Reg::AltHL),
            _ => None,
        };
        if let Some(r) = n.strip_prefix("ALT.").or_else(|| n.strip_suffix('\'')) {
            return alt(r);
        }
        Some(match n.as_str() {
            "A" => Reg::A,
            "F" => Reg::F,
            "B" => Reg::B,
            "C" => Reg::C,
            "D" => Reg::D,
            "E" => Reg::E,
            "H" => Reg::H,
            "L" => Reg::L,
            "I" => Reg::I,
            "AF" => Reg::AF,
            "BC" => Reg::BC,
            "DE" => Reg::DE,
            "HL" => Reg::HL,
            "IX" => Reg::IX,
            "IY" => Reg::IY,
            "SP" => Reg::SP,
            "PC" => Reg::PC,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Reg::A => "A",
            Reg::F => "F",
            Reg::B => "B",
            Reg::C => "C",
            Reg::D => "D",
            Reg::E => "E",
            Reg::H => "H",
            Reg::L => "L",
            Reg::I => "I",
            Reg::AF => "AF",
            Reg::BC => "BC",
            Reg::DE => "DE",
            Reg::HL => "HL",
            Reg::IX => "IX",
            Reg::IY => "IY",
            Reg::SP => "SP",
            Reg::PC => "PC",
            Reg::AltAF => "AF'",
            Reg::AltBC => "BC'",
            Reg::AltDE => "DE'",
            Reg::AltHL => "HL'",
        }
    }

    pub fn bits(self) -> u32 {
        match self {
            Reg::A | Reg::F | Reg::B | Reg::C | Reg::D | Reg::E | Reg::H | Reg::L | Reg::I => 8,
            _ => 16,
        }
    }

    pub fn get(self, c: &Z80) -> u16 {
        let (hi, lo) = (|w: u16| w >> 8, |w: u16| w & 0xFF);
        match self {
            Reg::A => hi(c.af),
            Reg::F => lo(c.af),
            Reg::B => hi(c.bc),
            Reg::C => lo(c.bc),
            Reg::D => hi(c.de),
            Reg::E => lo(c.de),
            Reg::H => hi(c.hl),
            Reg::L => lo(c.hl),
            Reg::I => c.i as u16,
            Reg::AF => c.af,
            Reg::BC => c.bc,
            Reg::DE => c.de,
            Reg::HL => c.hl,
            Reg::IX => c.ix,
            Reg::IY => c.iy,
            Reg::SP => c.sp,
            Reg::PC => c.pc,
            Reg::AltAF => c.af_alt,
            Reg::AltBC => c.bc_alt,
            Reg::AltDE => c.de_alt,
            Reg::AltHL => c.hl_alt,
        }
    }

    pub fn set(self, c: &mut Z80, v: u16) {
        let hi = |w: &mut u16| *w = (*w & 0x00FF) | (v << 8);
        let lo = |w: &mut u16| *w = (*w & 0xFF00) | (v & 0xFF);
        match self {
            Reg::A => hi(&mut c.af),
            Reg::F => lo(&mut c.af),
            Reg::B => hi(&mut c.bc),
            Reg::C => lo(&mut c.bc),
            Reg::D => hi(&mut c.de),
            Reg::E => lo(&mut c.de),
            Reg::H => hi(&mut c.hl),
            Reg::L => lo(&mut c.hl),
            Reg::I => c.i = v as u8,
            Reg::AF => c.af = v,
            Reg::BC => c.bc = v,
            Reg::DE => c.de = v,
            Reg::HL => c.hl = v,
            Reg::IX => c.ix = v,
            Reg::IY => c.iy = v,
            Reg::SP => c.sp = v,
            Reg::PC => c.pc = v,
            Reg::AltAF => c.af_alt = v,
            Reg::AltBC => c.bc_alt = v,
            Reg::AltDE => c.de_alt = v,
            Reg::AltHL => c.hl_alt = v,
        }
    }

    /// A value given for this register, range-checked (8-bit registers
    /// take 0-255 or -128..-1).
    pub fn value(self, n: i64) -> Result<u16, String> {
        let bits = self.bits();
        let max = (1i64 << bits) - 1;
        let min = -(1i64 << (bits - 1));
        if n < min || n > max {
            return Err(format!("{n} does not fit in {bits} bits"));
        }
        Ok((n & max) as u16)
    }
}

/// Flag bits of F.
pub const FLAG_NAMES: [(u8, &str); 6] = [(7, "S"), (6, "Z"), (4, "H"), (2, "PV"), (1, "N"), (0, "C")];

/// Set flags as letters ("Z PV C"; "none").
pub fn flags_text(f: u8) -> String {
    let set: Vec<&str> = FLAG_NAMES.iter().filter(|(b, _)| f >> b & 1 == 1).map(|(_, n)| *n).collect();
    if set.is_empty() { "none".into() } else { set.join(" ") }
}

/// What to call and how.
#[derive(Clone, Debug, Default)]
pub struct CallSpec {
    pub routine: u16,
    /// Applied in order to the machine's registers: 16-bit pairs first is
    /// the caller's choice (see [`sort_registers`]).
    pub registers: Vec<(Reg, u16)>,
    /// Memory written before the call.
    pub pokes: Vec<(u16, Vec<u8>)>,
    /// Stack pointer for the call (default: the machine's).
    pub sp: Option<u16>,
    /// Interrupts enabled during the call (default: DI).
    pub interrupts: bool,
    /// Give up after this many T-states (default 2 frames, at most 100).
    pub max_tstates: Option<u64>,
    /// Stop when PC reaches one of these (before it runs).
    pub breakpoints: Vec<u16>,
    /// Set from another thread to stop the call.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Bytes the caller pushed before the call (stack arguments, lowest
    /// address first: the return address goes just below them).
    pub stack: Vec<u8>,
    /// Bytes of `stack` the routine pops itself (BASIC's STDCALL and
    /// FASTCALL): the call ends on the return with SP that much higher.
    pub callee_pops: u16,
}

/// 16-bit pairs first, so A, F, B... given too refine them.
pub fn sort_registers(regs: &mut [(Reg, u16)]) {
    regs.sort_by_key(|(r, _)| match r.bits() {
        16 if matches!(r, Reg::AltAF | Reg::AltBC | Reg::AltDE | Reg::AltHL) => 2,
        16 => 0,
        _ => 1,
    });
}

/// How a call ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// RET to the return address with SP back where it was.
    Returned,
    /// The T-state limit.
    Limit,
    /// HALT with interrupts off: it would wait forever.
    HaltDi,
    /// PC went to 0000 (RST 0, or a RET with a broken stack).
    JumpedToZero,
    /// PC went into screen memory (a jump or RET to a bad address).
    PcInScreen,
    Breakpoint,
    Cancelled,
}

impl End {
    /// The name test files use (`stop = "..."`).
    pub fn id(self) -> &'static str {
        match self {
            End::Returned => "returns",
            End::Limit => "limit",
            End::HaltDi => "halt",
            End::JumpedToZero | End::PcInScreen => "crash",
            End::Breakpoint => "breakpoint",
            End::Cancelled => "cancelled",
        }
    }

    /// Why a run stopped, for people (bad PCs).
    pub fn why(self) -> &'static str {
        match self {
            End::JumpedToZero => "jumped to 0000 (a reset: RST 0, or a RET with a broken stack)",
            End::PcInScreen => "PC is in screen memory (a jump or RET to a bad address)",
            End::Returned => "returned",
            End::Limit => "did not return within the T-state limit",
            End::HaltDi => "stopped at HALT with interrupts off (it would wait forever)",
            End::Breakpoint => "stopped at a breakpoint",
            End::Cancelled => "cancelled",
        }
    }
}

/// What a call did.
#[derive(Clone, Debug)]
pub struct Call {
    pub routine: u16,
    pub end: End,
    /// T-states from the first instruction to the end (the RET included).
    pub tstates: u64,
    pub limit: u64,
    /// T-states of one frame (at the machine's CPU speed).
    pub frame: u64,
    /// Deepest stack use below the return address, in bytes.
    pub depth: u16,
    /// The return address (the machine's PC before the call).
    pub ret: u16,
    /// SP at the call (before the return address was pushed).
    pub sp0: u16,
    /// Where the return address is (sp0 - 2).
    pub slot: u16,
    /// Stack arguments above the return address (bytes).
    pub args: u16,
    pub interrupts: bool,
    /// The machine's CPU before the call was set up.
    pub cpu0: Z80,
    /// At the routine's first instruction.
    pub before: Z80,
    /// Where it stopped.
    pub after: Z80,
    /// The 64K memory map before the first instruction (after the pokes).
    pub mem0: Vec<u8>,
    pub paging0: String,
}

impl Call {
    pub fn returned(&self) -> bool {
        self.end == End::Returned
    }

    /// Is `addr` part of the stack the call used (return address included)?
    pub fn in_stack(&self, addr: u16) -> bool {
        let lo = self.slot.wrapping_sub(self.depth);
        addr.wrapping_sub(lo) < self.depth.wrapping_add(2).wrapping_add(self.args)
    }

    /// Addresses (4000 and above) whose byte changed, outside the stack.
    pub fn changed(&self, m: &Machine) -> Vec<u16> {
        (0x4000..=0xFFFFu16).filter(|&i| self.mem0[i as usize] != m.peek(i) && !self.in_stack(i)).collect()
    }
}

/// Call a routine. Errors (nothing run): SP not in free RAM, the stack not
/// writable. On an error the machine may have the pokes and registers
/// applied: callers snapshot it first.
pub fn call(m: &mut Machine, spec: &CallSpec) -> Result<Call, String> {
    let entry = prepare(m, spec)?;
    let Entry { cpu0, args, sp0, ret, slot } = entry;
    let routine = spec.routine;
    let before = m.cpu().clone();
    let mem0: Vec<u8> = (0..=0xFFFFu16).map(|i| m.peek(i)).collect();
    let paging0 = m.paging_description();

    // Run, one instruction at a time (exact T-states).
    let frame = m.model().frame_tstates() as u64 * m.cpu_speed().max(1) as u64;
    let limit = spec.max_tstates.unwrap_or(DEFAULT_FRAMES * frame).clamp(4, MAX_CALL_FRAMES * frame);
    let mut used: u64 = 0;
    let mut depth: u16 = 0;
    let mut steps: u64 = 0;
    let end = loop {
        if used >= limit {
            break End::Limit;
        }
        if steps.is_multiple_of(4096) && spec.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            break End::Cancelled;
        }
        let (f0, t0) = (m.frame_count(), m.frame_tstate());
        m.step_instruction();
        steps += 1;
        let dt = (m.frame_count() - f0) as i64 * frame as i64 + m.frame_tstate() as i64 - t0 as i64;
        used += dt.max(0) as u64;
        let c = m.cpu();
        let below = slot.wrapping_sub(c.sp);
        if below < 0x8000 {
            depth = depth.max(below);
        }
        if c.pc == ret && c.sp == sp0.wrapping_add(spec.callee_pops) {
            break End::Returned;
        }
        if c.halted && !c.iff1 {
            break End::HaltDi;
        }
        if c.pc == 0 && routine != 0 {
            break End::JumpedToZero;
        }
        if (0x4000..0x5B00).contains(&c.pc) {
            break End::PcInScreen;
        }
        if spec.breakpoints.contains(&c.pc) {
            break End::Breakpoint;
        }
    };
    Ok(Call {
        routine,
        end,
        tstates: used,
        limit,
        frame,
        depth,
        ret,
        sp0,
        slot,
        args,
        interrupts: spec.interrupts,
        cpu0,
        before,
        after: m.cpu().clone(),
        mem0,
        paging0,
    })
}

/// The return address and stack layout before the first instruction.
pub(crate) struct Entry {
    cpu0: Z80,
    args: u16,
    sp0: u16,
    ret: u16,
    slot: u16,
}

pub(crate) fn prepare(m: &mut Machine, spec: &CallSpec) -> Result<Entry, String> {
    let cpu0 = m.cpu().clone();
    // Stack arguments go below the caller's SP, as if pushed.
    let args = spec.stack.len() as u16;
    let sp0 = spec.sp.unwrap_or(cpu0.sp).wrapping_sub(args);
    let room = if sp0 == 0 { 0x10000u32 } else { sp0 as u32 };
    if room < 0x5B40 {
        return Err(if spec.sp.is_some() {
            format!("sp {sp0:04X}: the stack would grow into the screen or the ROM; give an address in free RAM (5B40 or above, or 0 for the top)")
        } else {
            format!("the machine's SP ({sp0:04X}) is not in free RAM: pass sp (for example the game's stack top)")
        });
    }
    let mut regs = spec.registers.clone();
    sort_registers(&mut regs);
    let mut c = m.cpu().clone();
    for (r, v) in &regs {
        r.set(&mut c, *v);
    }
    *m.cpu_mut() = c;
    for (at, bytes) in &spec.pokes {
        for (i, b) in bytes.iter().enumerate() {
            m.poke(at.wrapping_add(i as u16), *b);
        }
    }
    for (i, b) in spec.stack.iter().enumerate() {
        m.poke(sp0.wrapping_add(i as u16), *b);
    }
    // The return address: where the machine was, so a RET there with SP
    // back at sp0 is the end of the call.
    let ret = cpu0.pc;
    let slot = sp0.wrapping_sub(2);
    m.poke(slot, ret as u8);
    m.poke(slot.wrapping_add(1), (ret >> 8) as u8);
    if m.peek(slot) != ret as u8 || m.peek(slot.wrapping_add(1)) != (ret >> 8) as u8 {
        return Err(format!("the stack at {slot:04X} is not writable RAM: pass sp"));
    }
    let routine = spec.routine;
    {
        let c = m.cpu_mut();
        c.sp = slot;
        c.pc = routine;
        c.halted = false;
        c.ei_pending = false;
        c.iff1 = spec.interrupts;
        c.iff2 = spec.interrupts;
    }
    Ok(Entry { cpu0, args, sp0, ret, slot })
}

/// Pixel row (0-191) of a bitmap offset (0-6143).
pub fn bitmap_row(off: usize) -> usize {
    ((off >> 8) & 7) | ((off >> 2) & 0x38) | ((off >> 5) & 0xC0)
}

/// Bitmap offset (0-6143) of pixel row `y`, byte column `x`.
pub fn bitmap_offset(x: usize, y: usize) -> usize {
    ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | x
}

pub fn hex_bytes(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

/// Bytes written as hex: `"3C 42 FF"`, `"3C42FF"`, `"$3C,$42"`.
pub fn parse_hex(s: &str) -> Result<Vec<u8>, String> {
    let digits: String = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|t| t.trim_start_matches("0x").trim_start_matches('$').trim_start_matches('#'))
        .collect();
    if !digits.len().is_multiple_of(2) || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("hex {s:?}: expected pairs of hex digits"));
    }
    Ok((0..digits.len()).step_by(2).map(|i| u8::from_str_radix(&digits[i..i + 2], 16).unwrap_or(0)).collect())
}

/// Advance the machine to just after the start of the next frame (T-state
/// 64 or a little later: past the interrupt, in the top border), leaving
/// its CPU and memory exactly as they were. Tests start there, so their
/// T-state counts do not depend on where in the frame the last run
/// stopped, and short routines see no contention. The CPU spins on a
/// `JR $` placed just below SP (free stack space) with interrupts off;
/// `prelude` is extra code run before the spin (e.g. a paging OUT).
pub fn align_to_frame(m: &mut Machine, prelude: &[u8]) {
    let saved = m.cpu().clone();
    let code: Vec<u8> = prelude.iter().copied().chain([0x18, 0xFE]).collect();
    let at = saved.sp.wrapping_sub(code.len() as u16 + 2);
    if at < 0x5B00 || at as usize + code.len() > 0xFFFF {
        return;
    }
    let old: Vec<u8> = (0..code.len()).map(|i| m.peek(at + i as u16)).collect();
    for (i, b) in code.iter().enumerate() {
        m.poke(at + i as u16, *b);
    }
    if (0..code.len()).any(|i| m.peek(at + i as u16) != code[i]) {
        for (i, b) in old.iter().enumerate() {
            m.poke(at + i as u16, *b);
        }
        return;
    }
    {
        let c = m.cpu_mut();
        c.pc = at;
        c.iff1 = false;
        c.iff2 = false;
        c.halted = false;
        c.ei_pending = false;
    }
    let f0 = m.frame_count();
    let mut guard = 0u32;
    while m.frame_count() == f0 && guard < 200_000 {
        m.step_instruction();
        guard += 1;
    }
    while m.frame_tstate() < 64 && guard < 200_000 {
        m.step_instruction();
        guard += 1;
    }
    for (i, b) in old.iter().enumerate() {
        m.poke(at + i as u16, *b);
    }
    *m.cpu_mut() = saved;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_and_helpers() {
        let mut c = Z80::new();
        Reg::HL.set(&mut c, 0x1234);
        Reg::L.set(&mut c, 0xFF);
        assert_eq!(Reg::HL.get(&c), 0x12FF);
        assert_eq!(Reg::H.get(&c), 0x12);
        assert_eq!(Reg::parse("alt.hl"), Some(Reg::AltHL));
        assert_eq!(Reg::parse("DE'"), Some(Reg::AltDE));
        assert_eq!(Reg::A.value(-1), Ok(0xFF));
        assert!(Reg::A.value(300).unwrap_err().contains("does not fit in 8 bits"));
        let mut v = vec![(Reg::A, 1), (Reg::AltAF, 2), (Reg::AF, 3)];
        sort_registers(&mut v);
        assert_eq!(v.iter().map(|r| r.0).collect::<Vec<_>>(), [Reg::AF, Reg::A, Reg::AltAF]);
        assert_eq!(parse_hex("3C 42,ff").unwrap(), [0x3C, 0x42, 0xFF]);
        assert!(parse_hex("3C4").is_err());
        assert_eq!(flags_text(0x41), "Z C");
        assert_eq!(flags_text(0x28), "none");
        assert_eq!(bitmap_row(0x0100), 1);
        assert_eq!(bitmap_row(0x0020), 8);
        assert_eq!(bitmap_row(0x0800), 64);
        for y in 0..192 {
            assert_eq!(bitmap_row(bitmap_offset(3, y)), y);
        }
    }
}
