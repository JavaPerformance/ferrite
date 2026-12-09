//! "Why did it crash?" (docs/studio/S8.md): the crash walk-back.
//!
//! Deterministic code, with no model involved; the AI designer only puts
//! what it finds into words. The steps:
//!
//! 1. **Notice the crash** ([`Detector`]), after each frame: a reset (the
//!    ROM's start-up is running), a HALT with interrupts off, or the
//!    program counter in memory that is not code ([`CodeMap`]).
//! 2. **Take the last instructions from the history** (S4,
//!    [`zx_history::History`]): the history is replayed over a window
//!    before the crash, one instruction at a time ([`scan`]).
//! 3. **Find the bad control transfer:** the first step from code into
//!    memory that is not code (or to $0000) in the crash's last episode,
//!    and the instruction that made it: a RET, a JP (HL), a jump or call,
//!    an RST, an interrupt, or running off the end of the code.
//! 4. **Trace its target value back** through the stack and memory
//!    writes (the history's "who last wrote this byte"), the registers of
//!    the last instructions, and the 128K paging port.
//! 5. **Name the write's source line** from the build's debug info
//!    (`.fdbg`), with the variable it was meant for when the build knows
//!    it (`enemies[8]` of an `unsigned int[8]`).
//!
//! The result is a [`Report`]: the evidence, each piece with its moment
//! in the history (a frame and instruction to go to) and its source line
//! (to open in the Editor), the line it names, and a plain-words summary.

mod scan;
mod text;
mod walk;

use serde::Serialize;
use zx::{Machine, Model};
use zxc_debug::{Addr, DebugInfo};

pub use scan::{Step, trace_before};
pub use walk::walk_back;

/// What gave the crash away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignKind {
    /// The ROM's start-up code is running (a jump to $0000, RST 0, or a
    /// reset from outside).
    Reset,
    /// HALT with interrupts off: nothing will wake the CPU.
    DiHalt,
    /// The program counter is in memory that is not code (the screen,
    /// data, an empty bank, the ROM's empty space).
    NonCode,
}

impl SignKind {
    pub fn words(self) -> &'static str {
        match self {
            SignKind::Reset => "The machine reset",
            SignKind::DiHalt => "The machine stopped (HALT with interrupts off)",
            SignKind::NonCode => "Execution went into memory that is not code",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            SignKind::Reset => "reset",
            SignKind::DiHalt => "di-halt",
            SignKind::NonCode => "non-code",
        }
    }
}

/// A crash noticed after a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Sign {
    pub kind: SignKind,
    /// The program counter when it was noticed.
    pub pc: u16,
    /// The machine's frame counter then.
    pub machine_frame: u64,
}

/// Where the program's code is: the build's line table (every byte the
/// build put down as code), code in 128K banks (which bank must be paged
/// in at $C000), and the ROM. Without a build, only the screen, the ROM's
/// empty space and $0000 count as "not code".
///
/// A map is only right for the program it was made from: another tape
/// played while a project is open has its code elsewhere. With the
/// build's image ([`CodeMap::expect_image`]) the map can tell whether
/// that program is the one in memory ([`CodeMap::in_memory`]).
#[derive(Clone, Debug, Default)]
pub struct CodeMap {
    /// Code in main memory (and banked code seen flat), sorted, merged:
    /// `[start, end)`.
    flat: Vec<(u32, u32)>,
    /// Code in 128K RAM banks: (bank, `[start, end)` at $C000-$FFFF).
    banked: Vec<(u8, u32, u32)>,
    /// The build's code bytes (the image inside `flat`), to compare with
    /// memory.
    expect: Vec<(u16, Vec<u8>)>,
}

/// A gap in the line table counts as a `rept` block's copies when the rows
/// around it are at most this many lines apart in one file...
const REPT_LINES: u32 = 64;
/// ...and it is at most this long.
const REPT_BYTES: u32 = 4096;

/// The ROM's `USR` routine (48 BASIC: the 48K ROM, and ROM 1 or 3 of the
/// 128K-class models): `CALL FIND-INT2 · LD HL,STACK-BC · PUSH HL ·
/// PUSH BC · RET`. Its RET at $34BB is how BASIC enters machine code.
const USR_AT: u16 = 0x34B3;
const USR_BYTES: [u8; 9] = [0xCD, 0x99, 0x1E, 0x21, 0x2B, 0x2D, 0xE5, 0xC5, 0xC9];
/// The address of the `USR` routine's RET.
pub const USR_RET: u16 = 0x34BB;

/// Is the instruction at `pc` the ROM's `USR` RET (into the machine code
/// `RANDOMIZE USR` called)? That is a legitimate entry, never a stack
/// imbalance.
pub fn is_usr_ret(m: &Machine, pc: u16) -> bool {
    pc == USR_RET && USR_BYTES.iter().enumerate().all(|(i, &b)| m.peek(USR_AT + i as u16) == b)
}

impl CodeMap {
    /// No build: only the screen, the ROM's empty space and $0000.
    pub fn none() -> CodeMap {
        CodeMap::default()
    }

    /// The code of a build: every line-table row (compiler-generated code
    /// included), and the code the line table leaves out (see
    /// [`CodeMap::unlisted`]).
    pub fn from_debug(d: &DebugInfo) -> CodeMap {
        let mut m = CodeMap::default();
        let mut prev: Option<&zxc_debug::LineRow> = None;
        for r in d.lines.iter().filter(|r| r.start.page == 0 && r.len > 0) {
            let (s, e) = (r.start.addr as u32, (r.start.addr as u32 + r.len as u32).min(0x10000));
            if let Some(p) = prev {
                let pe = p.start.addr as u32 + p.len as u32;
                if s > pe
                    && let Some(from) = CodeMap::unlisted(d, p, r, pe, s)
                {
                    m.flat.push((from, s));
                }
            }
            m.flat.push((s, e));
            prev = Some(r);
        }
        m.merge();
        m
    }

    /// Where code in the gap `[pe, s)` between the rows `p` and `r`
    /// starts, when the build loads the gap (it is inside one of its
    /// chunks) and it is code the line table leaves out:
    /// * a `rept` block: the assembler gives one copy of the body rows
    ///   and the others none, so they lie between rows of one file a few
    ///   lines apart (`rept`, the body, `endr`);
    /// * routines the compiler adds without rows (the 128K banked-call
    ///   stubs and `__zxc_` helpers): from the gap's first code symbol.
    fn unlisted(d: &DebugInfo, p: &zxc_debug::LineRow, r: &zxc_debug::LineRow, pe: u32, s: u32) -> Option<u32> {
        let loaded = d.chunks.iter().any(|c| c.start.page == 0 && c.start.addr as u32 <= pe && s <= c.start.addr as u32 + c.len);
        if !loaded {
            return None;
        }
        if p.file == r.file && p.line > 0 && r.line > p.line && r.line - p.line <= REPT_LINES && s - pe <= REPT_BYTES {
            return Some(pe);
        }
        d.symbols
            .iter()
            .filter(|y| y.kind == zxc_debug::SymKind::Code && y.addr.page == 0 && (pe..s).contains(&(y.addr.addr as u32)))
            .map(|y| y.addr.addr as u32)
            .min()
    }

    /// Add a run of code in main memory (a tape's boot code, say).
    pub fn add(&mut self, start: u16, len: u16) {
        if len > 0 {
            self.flat.push((start as u32, (start as u32 + len as u32).min(0x10000)));
            self.merge();
        }
    }

    /// Keep the build's code bytes from its memory image (`(address,
    /// bytes)` chunks), so [`CodeMap::in_memory`] can compare them with
    /// the machine. Only bytes inside the map's code are kept: data
    /// changes as the program runs.
    pub fn expect_image(&mut self, image: &[(u16, Vec<u8>)]) {
        self.expect.clear();
        for (a, bytes) in image {
            let (cs, ce) = (*a as u32, *a as u32 + bytes.len() as u32);
            for &(s, e) in &self.flat {
                let (s, e) = (s.max(cs).max(0x4000), e.min(ce));
                if s < e {
                    self.expect.push((s as u16, bytes[(s - cs) as usize..(e - cs) as usize].to_vec()));
                }
            }
        }
    }

    /// Does the map have the build's code bytes to compare with memory?
    pub fn has_image(&self) -> bool {
        !self.expect.is_empty()
    }

    /// Is the build's code in memory, as the build put it down? None: the
    /// map has no image to compare. Some bytes may differ: code that
    /// patches itself, tables (`db` lines are in the line table) and a
    /// front end's code reused as buffers (about 1 in 10 after minutes of
    /// Low Orbit), so 3 in 4 must be equal. Another program, even another
    /// build of the same game, matches far less (about half at most, in
    /// the games' tapes). Code at $C000-$FFFF is read from RAM bank 0, where
    /// a program loaded from tape has it, whichever bank is paged in.
    pub fn in_memory(&self, m: &Machine) -> Option<bool> {
        let (same, all) = self.code_in_memory(m)?;
        Some(all > 0 && same * 4 >= all * 3)
    }

    /// (Bytes equal, bytes compared) of the build's code against memory.
    pub fn code_in_memory(&self, m: &Machine) -> Option<(usize, usize)> {
        if self.expect.is_empty() {
            return None;
        }
        let bank0 = m.ram_bank(0);
        let (mut same, mut all) = (0usize, 0usize);
        for (a, bytes) in &self.expect {
            for (i, &b) in bytes.iter().enumerate() {
                let at = a.wrapping_add(i as u16);
                let x = if at >= 0xC000 { bank0.get((at - 0xC000) as usize).copied().unwrap_or(0) } else { m.peek(at) };
                same += (x == b) as usize;
                all += 1;
            }
        }
        Some((same, all))
    }

    /// Add code that lives in RAM bank `bank` at `start` ($C000-$FFFF).
    pub fn add_banked(&mut self, bank: u8, start: u16, len: u16) {
        self.banked.push((bank & 7, start as u32, start as u32 + len as u32));
        self.banked.sort();
    }

    fn merge(&mut self) {
        self.flat.sort();
        let mut out: Vec<(u32, u32)> = Vec::new();
        for &(s, e) in &self.flat {
            match out.last_mut() {
                Some((_, le)) if s <= *le => *le = (*le).max(e),
                _ => out.push((s, e)),
            }
        }
        self.flat = out;
    }

    /// Does the map know where the program's code is?
    pub fn known(&self) -> bool {
        !self.flat.is_empty() || !self.banked.is_empty()
    }

    /// The banks that hold code at `addr` (empty: none, or not banked).
    pub fn banks_at(&self, addr: u16) -> Vec<u8> {
        let a = addr as u32;
        let mut v: Vec<u8> = self.banked.iter().filter(|(_, s, e)| (*s..*e).contains(&a)).map(|(b, _, _)| *b).collect();
        v.dedup();
        v
    }

    /// Is `addr` code, with RAM bank `bank` paged in at $C000 (`None`: a
    /// 48K)? `None`: not known (no build, or memory the build does not
    /// describe that may hold system code).
    pub fn is_code(&self, addr: u16, bank: Option<u8>) -> Option<bool> {
        let a = addr as u32;
        if addr < 0x4000 {
            return Some(true);
        }
        if addr >= 0xC000
            && let Some(b) = bank
        {
            let banks = self.banks_at(addr);
            if !banks.is_empty() {
                return Some(banks.contains(&b));
            }
            if self.banked.iter().any(|(_, s, e)| (*s..*e).contains(&a)) {
                return Some(false);
            }
        }
        if (0x4000..0x5B00).contains(&addr) {
            // The screen and its attributes.
            return Some(false);
        }
        if !self.known() {
            return None;
        }
        let i = self.flat.partition_point(|&(s, _)| s <= a);
        if i > 0 && a < self.flat[i - 1].1 {
            return Some(true);
        }
        if (0x5B00..0x5C00).contains(&addr) {
            // The 128K ROM's paging routines live here; the 48K printer
            // buffer: not the build's, not known.
            return None;
        }
        Some(false)
    }
}

/// The RAM bank paged in at $C000 on a 128K-class machine (None on a 48K).
pub fn bank_at_c000(m: &Machine) -> Option<u8> {
    if matches!(m.model(), Model::Spectrum16k | Model::Spectrum48k) {
        return None;
    }
    let base = m.physical_address(0x8000)? as i64; // bank 2
    let c = m.physical_address(0xC000)? as i64;
    let b = (c - base) / 0x4000 + 2;
    (0..8).contains(&b).then_some(b as u8)
}

/// Is the step at `pc` (with these opcode bytes and bank) somewhere a
/// program does not go?
pub(crate) fn is_bad(map: &CodeMap, pc: u16, op: &[u8; 4], bank: Option<u8>) -> bool {
    if pc == 0 {
        return true;
    }
    if (0x386E..0x3D00).contains(&pc) && op.iter().all(|&b| b == 0xFF) {
        // The 48K ROM's empty space.
        return true;
    }
    map.is_code(pc, bank) == Some(false) && !is_hook(map, pc, op, bank)
}

/// Code a program writes into RAM as it runs, outside its build's code: a
/// RET, or a JP into the build's code. The Game Kit's IM 2 vector
/// (`JP kit_isr` at $BFBF) and its ISR and idle hooks are such.
fn is_hook(map: &CodeMap, pc: u16, op: &[u8; 4], bank: Option<u8>) -> bool {
    if (0x4000..0x5B00).contains(&pc) {
        return false;
    }
    match op[0] {
        0xC9 => true,
        0xC3 => {
            let to = u16::from_le_bytes([op[1], op[2]]);
            to >= 0x4000 && map.is_code(to, bank) == Some(true)
        }
        _ => false,
    }
}

/// Notices crashes after each frame, cheaply: a reset in progress (the
/// program counter inside the ROM's start-up RAM test with interrupts
/// off, learnt once per model from a power-on), DI+HALT, or the program
/// counter in memory that is not code. A sign is reported once, until
/// [`Detector::rearm`].
#[derive(Clone, Debug)]
pub struct Detector {
    /// Program counter ranges of the ROM's start-up with interrupts off.
    boot: Vec<(u16, u16)>,
    fired: bool,
}

impl Detector {
    pub fn new(model: Model) -> Detector {
        let mut boot = boot_ranges(model);
        if !matches!(model, Model::Spectrum16k | Model::Spectrum48k) {
            // A jump to $0000 with the 48K BASIC ROM paged runs its start-up.
            boot.extend(boot_ranges(Model::Spectrum48k));
        }
        boot.sort();
        Detector { boot, fired: false }
    }

    /// Look at the machine after a frame.
    pub fn check(&mut self, m: &Machine, map: &CodeMap) -> Option<Sign> {
        if self.fired {
            return None;
        }
        let kind = self.sign_of(m, map)?;
        self.fired = true;
        Some(Sign { kind, pc: m.cpu().pc, machine_frame: m.frame_count() })
    }

    /// What the machine shows now, if anything (does not fire).
    pub fn sign_of(&self, m: &Machine, map: &CodeMap) -> Option<SignKind> {
        let c = m.cpu();
        let pc = c.pc;
        if c.halted && !c.iff1 {
            return Some(SignKind::DiHalt);
        }
        if !c.iff1 && self.boot.iter().any(|&(lo, hi)| (lo..=hi).contains(&pc)) {
            return Some(SignKind::Reset);
        }
        let op = [m.peek(pc), m.peek(pc.wrapping_add(1)), m.peek(pc.wrapping_add(2)), m.peek(pc.wrapping_add(3))];
        if pc != 0 && !c.halted && is_bad(map, pc, &op, bank_at_c000(m)) {
            return Some(SignKind::NonCode);
        }
        None
    }

    /// Report the next crash (after a reset, a load or an answer).
    pub fn rearm(&mut self) {
        self.fired = false;
    }

    pub fn fired(&self) -> bool {
        self.fired
    }
}

/// Where the ROM's start-up runs with interrupts off, from a power-on:
/// the frame-end program counters, grouped into ranges.
fn boot_ranges(model: Model) -> Vec<(u16, u16)> {
    let mut m = Machine::new(model);
    let mut pcs: Vec<u16> = Vec::new();
    for _ in 0..200 {
        m.run_frame();
        let c = m.cpu();
        if !c.iff1 && c.pc < 0x4000 {
            pcs.push(c.pc);
        }
    }
    let mut audio = Vec::new();
    m.take_audio(&mut audio);
    pcs.sort();
    pcs.dedup();
    let mut out: Vec<(u16, u16)> = Vec::new();
    for pc in pcs {
        match out.last_mut() {
            Some((_, hi)) if pc <= *hi + 16 => *hi = pc,
            _ => out.push((pc, pc)),
        }
    }
    out
}

/// A source line of the build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceRef {
    /// Project-relative path.
    pub file: String,
    pub line: u32,
    /// The function or routine around it.
    pub function: Option<String>,
    /// The line's text, when the caller could read the file.
    pub text: Option<String>,
}

impl SourceRef {
    pub fn at(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }
}

/// The source line of `pc` in the build (None: not the build's code, or
/// compiler-generated).
pub fn source_of(d: &DebugInfo, pc: u16, read: &dyn Fn(&str) -> Option<String>) -> Option<SourceRef> {
    let r = d.line_at(Addr::flat(pc)).filter(|r| r.line > 0)?;
    let f = d.files.get(r.file as usize)?;
    let file = f.path.clone();
    let asm = f.lang == zxc_debug::Lang::Asm;
    let text = read(&file).and_then(|t| {
        t.lines().nth(r.line as usize - 1).map(|l| {
            // An asm line without its comment.
            let l = if asm { l.split(';').next().unwrap_or(l) } else { l };
            l.trim().to_string()
        })
    });
    Some(SourceRef { file, line: r.line, function: d.function_at(Addr::flat(pc)).map(|f| f.name.clone()), text })
}

/// One piece of evidence: what happened, when (a moment in the history,
/// to go to) and where (a source line, to open).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub what: String,
    /// History frame and instruction of the moment (time travel).
    pub frame: u64,
    pub sub: u64,
    /// The instruction it is about.
    pub pc: Option<u16>,
    pub source: Option<SourceRef>,
}

/// The control transfer that went wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransferKind {
    /// RET, RET cc, RETI, RETN: the target came from the stack.
    Ret,
    /// JP (HL), JP (IX), JP (IY): the target came from a register.
    JumpRegister,
    /// JP, JR, DJNZ with the target in the instruction.
    Jump,
    Call,
    Rst,
    /// An interrupt (IM 2 takes the target from its table).
    Interrupt,
    /// Not a transfer: execution ran on past the end of the code.
    FallThrough,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Transfer {
    pub kind: TransferKind,
    /// The instruction and where it is.
    pub pc: u16,
    pub instruction: String,
    /// Where it went.
    pub target: u16,
    pub frame: u64,
    pub sub: u64,
    pub source: Option<SourceRef>,
    /// The stack pointer before it.
    pub sp: u16,
    /// RAM bank at $C000 when it ran (128K).
    pub bank: Option<u8>,
}

/// What the walk-back concluded the cause was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CauseKind {
    /// A store overwrote a return address on the stack.
    ReturnAddressOverwritten,
    /// A RET returned to a value a PUSH put on the stack (more pushes
    /// than pops).
    StackImbalance,
    /// A jump or call into banked code with the wrong RAM bank paged.
    WrongBank,
    /// A JP (HL)-style jump to a register value set badly.
    BadRegister,
    /// A jump or call whose target in the instruction is not code.
    BadTarget,
    /// The jump's operand bytes were changed at run time.
    CodeOverwritten,
    /// Execution ran past the end of the code (a missing RET or JP).
    RanOffTheEnd,
    /// The program halted itself with interrupts off.
    StoppedItself,
    /// An interrupt went to a bad address (IM 2 table).
    BadInterrupt,
    /// Not found in the recorded history.
    Unknown,
}

/// A variable the write was meant for (C and BASIC builds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Near {
    pub name: String,
    /// Its type, as the debug info spells it (`unsigned int[8]`).
    pub ty: String,
    pub addr: u16,
    pub size: u32,
    /// Bytes past its end the write landed (0: the first byte after it).
    pub past_end: u32,
    /// For arrays: the element index written and the element count.
    pub index: Option<(u32, u32)>,
}

/// The walk-back's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    /// What was noticed.
    pub sign: SignKind,
    /// When the history noticed it (the walk started here).
    pub noticed_frame: u64,
    pub noticed_sub: u64,
    /// The bad control transfer (None: not found in the history).
    pub transfer: Option<Transfer>,
    pub cause: CauseKind,
    /// The source line the evidence points to: the write that put the bad
    /// value there (or the instruction at fault).
    pub culprit: Option<SourceRef>,
    /// Its instruction and moment.
    pub culprit_pc: Option<u16>,
    pub culprit_frame: Option<u64>,
    pub culprit_sub: Option<u64>,
    /// The variable the culprit's write was meant for.
    pub near: Option<Near>,
    /// Oldest first.
    pub evidence: Vec<Evidence>,
    /// The last instructions before the crash, oldest first: address,
    /// disassembly, SP and the word on top of the stack, source line.
    pub last: Vec<TraceLine>,
    /// Plain words, deterministic (the AI may say it better).
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TraceLine {
    pub frame: u64,
    pub sub: u64,
    pub pc: u16,
    pub instruction: String,
    pub sp: u16,
    pub top: u16,
    pub bank: Option<u8>,
    pub source: Option<String>,
}

impl Report {
    /// The report as Markdown (the play report and the tools use it).
    pub fn markdown(&self) -> String {
        text::markdown(self)
    }

    /// A compact text for a model: the summary, the evidence with its
    /// moments and lines, the last instructions.
    pub fn for_model(&self) -> String {
        text::for_model(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_map_knows_banks_the_screen_and_the_build() {
        let mut m = CodeMap::none();
        assert_eq!(m.is_code(0x4000, None), Some(false), "the screen is never code");
        assert_eq!(m.is_code(0x8000, None), None, "no build: not known");
        m.add(0x8000, 0x100);
        m.add(0x8080, 0x100);
        m.merge();
        m.add_banked(1, 0xC000, 0x20);
        assert_eq!(m.is_code(0x8000, None), Some(true));
        assert_eq!(m.is_code(0x817F, None), Some(true));
        assert_eq!(m.is_code(0x8180, None), Some(false));
        assert_eq!(m.is_code(0xC010, Some(1)), Some(true));
        assert_eq!(m.is_code(0xC010, Some(3)), Some(false), "the wrong bank");
        assert_eq!(m.is_code(0x0038, None), Some(true), "the ROM");
        assert!(is_bad(&m, 0, &[0xF3, 0, 0, 0], None), "$0000 is a reset");
        assert!(is_bad(&m, 0x3900, &[0xFF; 4], None), "the ROM's empty space");
    }

    #[test]
    fn a_power_on_shows_the_reset_ranges() {
        let d = Detector::new(Model::Spectrum48k);
        assert!(!d.boot.is_empty());
        assert!(d.boot.iter().all(|&(lo, hi)| lo <= hi && hi < 0x4000));
    }
}
