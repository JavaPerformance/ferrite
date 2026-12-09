//! Replaying the history one instruction at a time: the last
//! instructions before a moment, and the search for the step into
//! memory that is not code.
//!
//! The history is seeked to a frame start (which applies the inputs
//! recorded there) and then stepped instruction by instruction. Inputs
//! recorded in the middle of a frame (only debugger steps make those) are
//! not applied on the way; the positions are the history's own.

use std::collections::VecDeque;

use zx::Machine;
use zx_history::{History, Pos};

use crate::{CodeMap, bank_at_c000, is_bad, is_usr_ret};

/// The machine before one instruction ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub pos: Pos,
    pub pc: u16,
    pub sp: u16,
    pub af: u16,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    pub ix: u16,
    pub iy: u16,
    /// The bytes at PC.
    pub op: [u8; 4],
    /// The word on top of the stack.
    pub top: u16,
    /// RAM bank at $C000 (128K-class machines).
    pub bank: Option<u8>,
    pub iff1: bool,
    pub halted: bool,
}

impl Step {
    pub fn of(m: &Machine, pos: Pos) -> Step {
        let c = m.cpu();
        let pc = c.pc;
        let sp = c.sp;
        Step {
            pos,
            pc,
            sp,
            af: c.af,
            bc: c.bc,
            de: c.de,
            hl: c.hl,
            ix: c.ix,
            iy: c.iy,
            op: [m.peek(pc), m.peek(pc.wrapping_add(1)), m.peek(pc.wrapping_add(2)), m.peek(pc.wrapping_add(3))],
            top: m.peek(sp) as u16 | (m.peek(sp.wrapping_add(1)) as u16) << 8,
            bank: bank_at_c000(m),
            iff1: c.iff1,
            halted: c.halted,
        }
    }

    pub fn a(&self) -> u8 {
        (self.af >> 8) as u8
    }
}

/// Step the machine one instruction, keeping the history position.
fn step(m: &mut Machine, pos: &mut Pos, frame_start_ic: &mut u64) {
    let fc = m.frame_count();
    m.step_instruction();
    if m.frame_count() != fc {
        *pos = Pos::frame(pos.frame + 1);
        *frame_start_ic = m.instruction_count();
    } else {
        pos.sub = m.instruction_count() - *frame_start_ic;
    }
}

/// The `n` instructions before `to` (oldest first), from the frame
/// before it on. The machine is left at `to` (off the history's track:
/// seek afterwards).
pub fn trace_before(h: &mut History, m: &mut Machine, to: Pos, n: usize) -> Result<Vec<Step>, String> {
    let from = if to.sub as usize >= n { Pos::new(to.frame, to.sub - n as u64) } else { Pos::frame(to.frame.saturating_sub(1)) };
    let from = from.max(h.start());
    let mut pos = h.seek(m, from)?;
    let mut fsi = m.instruction_count() - pos.sub;
    let mut ring: VecDeque<Step> = VecDeque::with_capacity(n + 1);
    let mut guard = 0u64;
    while pos < to {
        ring.push_back(Step::of(m, pos));
        if ring.len() > n {
            ring.pop_front();
        }
        step(m, &mut pos, &mut fsi);
        guard += 1;
        if guard > 2_000_000 {
            return Err("the trace does not reach its end".into());
        }
    }
    Ok(ring.into())
}

/// The first step into bad memory of the crash's episode.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    /// The steps before it, oldest first (the last one made the transfer).
    pub before: Vec<Step>,
    /// The first step in bad memory.
    pub at: Step,
    /// Steps into bad memory in the episode.
    pub count: usize,
}

/// Instructions in good memory after which a step into bad memory starts
/// a new episode (the machine had recovered).
const EPISODE_GAP: u64 = 100_000;

/// Steps kept before an entry.
pub(crate) const KEEP: usize = 64;

/// Search back from `to` for the step into bad memory that began the
/// crash: windows of growing size are replayed, and in each the entries
/// into bad memory are grouped into episodes; the first entry of the last
/// episode is the answer once the window starts well before it.
pub(crate) fn find_entry(h: &mut History, m: &mut Machine, map: &CodeMap, to: Pos) -> Result<Option<Entry>, String> {
    let start = h.start();
    let mut best = None;
    for window in [3u64, 50, 500, 3000] {
        let from = Pos::frame(to.frame.saturating_sub(window)).max(start);
        let (entry, clear) = scan_window(h, m, map, from, to)?;
        let reached_start = from <= start;
        if entry.is_some() && (clear || reached_start) {
            return Ok(entry);
        }
        if entry.is_some() {
            best = entry;
        }
        if reached_start {
            break;
        }
    }
    Ok(best)
}

/// One window: the last episode's first entry, and whether good memory
/// ran long enough before it inside the window (the episode did not
/// begin before the window).
fn scan_window(h: &mut History, m: &mut Machine, map: &CodeMap, from: Pos, to: Pos) -> Result<(Option<Entry>, bool), String> {
    let mut pos = h.seek(m, from)?;
    let mut fsi = m.instruction_count() - pos.sub;
    let ic0 = m.instruction_count();
    let mut ring: VecDeque<Step> = VecDeque::with_capacity(KEEP + 1);
    let mut prev_bad: Option<bool> = None;
    let mut last_bad_ic: Option<u64> = None;
    let mut entry: Option<Entry> = None;
    let mut clear = false;
    let mut guard = 0u64;
    // In machine code that BASIC's `USR` entered (the ROM's PUSH BC ·
    // RET at $34BA): a tape's boot code, say. Until it reaches the
    // build's code, RAM the build does not know is not a crash there.
    let mut usr = false;
    let mut after_usr = false;
    while pos < to {
        let s = Step::of(m, pos);
        let ic = m.instruction_count();
        // A halted CPU's PC is past its HALT.
        let mut bad = !s.halted && is_bad(map, s.pc, &s.op, s.bank);
        usr |= std::mem::take(&mut after_usr);
        if usr {
            if s.pc >= 0x4000 && map.is_code(s.pc, s.bank) == Some(true) {
                usr = false;
            } else if bad && s.pc >= 0x5B00 {
                bad = false;
            }
        }
        after_usr = s.op[0] == 0xC9 && is_usr_ret(m, s.pc);
        if bad && prev_bad == Some(false) {
            let since = ic - last_bad_ic.unwrap_or(ic0);
            if entry.is_none() || since > EPISODE_GAP {
                clear = since > EPISODE_GAP;
                entry = Some(Entry { before: ring.iter().copied().collect(), at: s, count: 1 });
            } else if let Some(e) = entry.as_mut() {
                e.count += 1;
            }
        }
        if bad {
            last_bad_ic = Some(ic);
        }
        prev_bad = Some(bad);
        ring.push_back(s);
        if ring.len() > KEEP {
            ring.pop_front();
        }
        step(m, &mut pos, &mut fsi);
        guard += 1;
        if guard > 400_000_000 {
            return Err("the search does not reach its end".into());
        }
    }
    Ok((entry, clear))
}

/// The last moment before `to` when RAM bank `bank` was not the one at
/// $C000: the instruction there paged it in. None if it was paged in for
/// the whole recording.
pub(crate) fn paged_in_at(h: &mut History, m: &mut Machine, to: Pos, bank: u8) -> Result<Option<Pos>, String> {
    let mut pred = |m: &Machine| bank_at_c000(m) != Some(bank);
    h.scan_back(m, to, &mut pred)
}
