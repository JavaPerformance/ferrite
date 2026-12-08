//! S7e: the cheat finder. Memory is compared across the session for
//! values that change on events:
//!
//! * **falling on deaths** (lives): a small number (0-9, or an ASCII
//!   digit) that only ever drops by one, a few times, each time with a
//!   death: a death the user marked ("I just died", the history's death
//!   marker), or a recognisable screen change around it;
//! * **counting down with time** (timers): drops by one at a steady rate;
//! * **rising with score**: rises in steps, seldom falls.
//!
//! A lives candidate is proved by replay: the instruction that made the
//! first drop is found (a write watch on that frame), a POKE that
//! removes the drop is made from its code (`DEC (HL)` → `NOP`, or the
//! `DEC A`/`SUB 1` before the store), and the whole session is played
//! again with the POKE applied: the counter must never fall. Proved
//! POKEs are exported as a `.pok` file.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use zx_history::MarkKind;

use crate::analyse::{Analysis, Class};
use crate::collect::{self, Collected};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Event {
    Death,
    Time,
    Score,
}

impl Event {
    pub fn id(self) -> &'static str {
        match self {
            Event::Death => "death",
            Event::Time => "time",
            Event::Score => "score",
        }
    }

    pub fn from_id(s: &str) -> Option<Event> {
        match s {
            "death" | "deaths" | "lives" => Some(Event::Death),
            "time" | "timer" => Some(Event::Time),
            "score" => Some(Event::Score),
            _ => None,
        }
    }

    pub fn what(self) -> &'static str {
        match self {
            Event::Death => "falls on deaths (lives?)",
            Event::Time => "counts down with time (a timer?)",
            Event::Score => "rises with score",
        }
    }
}

/// One byte of a POKE: address, new value, the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PokeByte {
    pub addr: u16,
    pub value: u8,
    pub original: u8,
}

/// A candidate counter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub addr: u16,
    pub event: Event,
    pub score: f64,
    pub start: u8,
    /// The values it took, in order (at most 16).
    pub values: Vec<u8>,
    pub drops: u32,
    pub rises: u32,
    /// Drops that came with a death (marked, or a screen change).
    pub at_events: u32,
    /// Study frames of its changes (at most 32).
    pub frames: Vec<u32>,
    pub evidence: String,
    /// The instruction that made the first drop: (address, text).
    pub writer: Option<(u16, String)>,
    pub poke: Vec<PokeByte>,
    /// The replay's verdict.
    pub proof: Option<String>,
    pub proved: bool,
}

/// Frames of deaths the session marks (the history's death markers and
/// "I just died" notes).
pub fn marked_deaths(c: &Collected) -> Vec<u32> {
    c.marks
        .iter()
        .filter(|m| {
            m.kind == MarkKind::Death
                || (m.kind == MarkKind::Note && {
                    let l = m.label.to_ascii_lowercase();
                    l.contains("died") || l.contains("death") || l.contains("lost a life")
                })
        })
        .map(|m| m.frame as u32)
        .collect()
}

fn median(v: &[u32]) -> u32 {
    let mut s = v.to_vec();
    s.sort_unstable();
    s.get(s.len() / 2).copied().unwrap_or(0)
}

/// A recognisable screen change around study frame `f`: the screen
/// changed much more in the two seconds after than it usually does.
fn screen_event(c: &Collected, f: u32, base: u32) -> bool {
    let lo = f.saturating_sub(5) as usize;
    let hi = ((f + 100) as usize).min(c.screen_delta.len());
    if lo >= hi {
        return false;
    }
    let peak = c.screen_delta[lo..hi].iter().copied().max().unwrap_or(0);
    let sum: u64 = c.screen_delta[lo..hi].iter().map(|&x| x as u64).sum();
    peak >= (base * 4).max(600) || sum >= (base as u64 * (hi - lo) as u64 * 3).max(20_000)
}

/// Search the session.
pub fn find(c: &Collected, an: &Analysis) -> Vec<Candidate> {
    let marks = marked_deaths(c);
    let base = median(&c.screen_delta);
    let mut out: Vec<Candidate> = Vec::new();
    for a in 0x5B00usize..0x10000 {
        if matches!(an.class[a], Class::Code) {
            continue;
        }
        let t = &c.tracks[a - 0x4000];
        if t.busy || t.changes.is_empty() {
            continue;
        }
        let mut prev = t.start;
        let mut drops = Vec::new();
        let mut drop1 = 0u32;
        let mut rises = 0u32;
        // Rises by one (an extra life, or a flag set again) and by more
        // (a new game sets the lives back).
        let mut extra = 0u32;
        let mut other = 0u32;
        let mut values = vec![t.start];
        for &(f, v) in &t.changes {
            if v < prev {
                drops.push(f);
                if v + 1 == prev {
                    drop1 += 1;
                } else {
                    other += 1;
                }
            } else {
                rises += 1;
                if v == prev + 1 {
                    extra += 1;
                }
            }
            if values.len() < 16 {
                values.push(v);
            }
            prev = v;
        }
        let small = |v: u8| v <= 9 || v.is_ascii_digit();
        let all_small = small(t.start) && t.changes.iter().all(|&(_, v)| small(v));
        let frames: Vec<u32> = t.changes.iter().map(|x| x.0).take(32).collect();
        // Lives: drops by one, seconds apart (a countdown animation drops
        // every few frames), down to zero and set again by a new game.
        let marked = drops.iter().filter(|&&f| marks.iter().any(|&m| m.abs_diff(f) <= 150)).count() as u32;
        let mut gaps: Vec<u32> = Vec::new();
        let mut last_change: Option<u32> = None;
        for &(f, _) in &t.changes {
            if let Some(l) = last_change
                && drops.contains(&f)
            {
                gaps.push(f - l);
            }
            last_change = Some(f);
        }
        let slow_gap = (c.hz as u32).max(1);
        let slow = gaps.iter().filter(|&&g| g >= slow_gap).count() as u32;
        let fast = gaps.len() as u32 - slow;
        if all_small && (drop1 >= 2 || marked >= 1) && other == 0 && drop1 <= 16 && extra <= 2 && extra * 2 < drop1.max(1) && rises <= drop1 && fast <= slow / 4 {
            let screen = drops.iter().filter(|&&f| screen_event(c, f, base)).count() as u32;
            // Game overs: the counter at zero, later set again.
            let overs = t.changes.windows(2).filter(|w| w[0].1 == 0 && w[1].1 > 1).count() as u32;
            let at_events = marked.max(screen);
            let score = marked as f64 * 100.0 + screen as f64 * 10.0 + slow as f64 * 5.0 + overs as f64 * 10.0 + drop1 as f64 - extra as f64 * 5.0;
            let evidence = format!(
                "{} drops by one, {} of them seconds apart ({} with a marked death, {} with a screen change), {} game overs; values {}",
                drop1,
                slow,
                marked,
                screen,
                overs,
                values.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")
            );
            out.push(Candidate {
                addr: a as u16,
                event: Event::Death,
                score,
                start: t.start,
                values: values.clone(),
                drops: drop1,
                rises,
                at_events,
                frames: frames.clone(),
                evidence,
                writer: None,
                poke: Vec::new(),
                proof: None,
                proved: false,
            });
        }
        // Timers: steady drops by one.
        if drop1 >= 5 && other <= 1 && rises <= drop1 / 4 + 2 {
            let gaps: Vec<f64> = drops.windows(2).map(|w| (w[1] - w[0]) as f64).filter(|&g| g < 2000.0).collect();
            if gaps.len() >= 4 {
                let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
                let var = gaps.iter().map(|g| (g - mean) * (g - mean)).sum::<f64>() / gaps.len() as f64;
                let cv = var.sqrt() / mean.max(1.0);
                if mean >= 5.0 && cv < 0.25 {
                    out.push(Candidate {
                        addr: a as u16,
                        event: Event::Time,
                        score: drop1 as f64 * (1.0 - cv),
                        start: t.start,
                        values: values.clone(),
                        drops: drop1,
                        rises,
                        at_events: 0,
                        frames: frames.clone(),
                        evidence: format!("drops by one every {:.0} frames ({:.1} s), {} times", mean, mean / c.hz, drop1),
                        writer: None,
                        poke: Vec::new(),
                        proof: None,
                        proved: false,
                    });
                }
            }
        }
        // Score: rises in steps.
        if rises >= 3 && drops.len() <= 2 && !matches!(an.class[a], Class::Smc) {
            out.push(Candidate {
                addr: a as u16,
                event: Event::Score,
                score: rises as f64,
                start: t.start,
                values: values.clone(),
                drops: drops.len() as u32,
                rises,
                at_events: 0,
                frames,
                evidence: format!("rises {} times, falls {} times", rises, drops.len()),
                writer: None,
                poke: Vec::new(),
                proof: None,
                proved: false,
            });
        }
    }
    out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then(a.addr.cmp(&b.addr)));
    // At most 8 per event.
    let mut kept = Vec::new();
    for e in [Event::Death, Event::Time, Event::Score] {
        kept.extend(out.iter().filter(|x| x.event == e).take(8).cloned());
    }
    kept
}

/// The instruction that wrote `addr` in session frame `frame` (0-based:
/// the frame run after `frame` frames), with a drop: (PC, the machine
/// then, for its bytes).
fn writer_of(session: &[u8], frame: u64, addr: u16) -> Result<Option<(u16, Vec<u8>)>, String> {
    let (_, mut m, mut h) = collect::open(session)?;
    let mut audio = Vec::new();
    for _ in 0..frame {
        if !collect::step(&mut m, &mut h, &mut audio) {
            return Ok(None);
        }
    }
    let Some(phys) = m.physical_address(addr) else { return Ok(None) };
    m.set_write_watch(&[phys]);
    collect::step(&mut m, &mut h, &mut audio);
    let hits = m.take_write_hits();
    m.set_write_watch(&[]);
    let hit = hits.iter().find(|h| h.new < h.old && h.addr == addr).or_else(|| hits.iter().find(|h| h.new < h.old));
    Ok(hit.map(|h| (h.pc, collect::snapshot(&m))))
}

/// POKEs that could remove the drop made by the instruction at `pc`,
/// most likely first.
fn options(an: &Analysis, mem: &[u8], pc: u16) -> Vec<(Vec<PokeByte>, String)> {
    let peek = |a: u16| mem[a as usize];
    let (text, len) = z80::disassemble(peek, pc);
    let nop = |at: u16, n: u16| -> Vec<PokeByte> { (0..n).map(|i| PokeByte { addr: at + i, value: 0, original: peek(at + i) }).collect() };
    let mut out = Vec::new();
    // Only an instruction that updates a counter: a DEC or a store.
    if !(text.starts_with("DEC (") || text.starts_with("LD (")) {
        return out;
    }
    if text.starts_with("DEC (") {
        out.push((nop(pc, len), format!("{text} at ${pc:04X} → NOP")));
        return out;
    }
    if text.starts_with("LD (") {
        let reg = text.rsplit(',').next().unwrap_or("A").to_string();
        // The instructions before it in the same run.
        if let Some(&k) = an.at.get(&pc) {
            let mut j = k;
            let mut n = 0;
            while j > 0 && n < 6 {
                let p = &an.insts[j - 1];
                if p.end() != an.insts[j].addr as u32 {
                    break;
                }
                j -= 1;
                n += 1;
                let (pt, plen) = z80::disassemble(peek, p.addr);
                if pt == format!("DEC {reg}") {
                    out.push((nop(p.addr, plen), format!("{pt} at ${:04X} → NOP", p.addr)));
                } else if reg == "A" && (pt == "SUB $01" || pt == "ADD A,$FF") {
                    out.push((vec![PokeByte { addr: p.addr + 1, value: 0, original: peek(p.addr + 1) }], format!("{pt} at ${:04X} → by 0", p.addr)));
                }
                if pt.starts_with("LD ") && pt.split(',').next() == Some(&format!("LD {reg}")) {
                    break;
                }
            }
        }
    }
    out.push((nop(pc, len), format!("{text} at ${pc:04X} → NOP")));
    out
}

/// Play the session again with `poke` applied when the study starts:
/// the counter's values at every frame end from there.
pub fn replay_with(session: &[u8], start: u64, poke: &[PokeByte], addr: u16, frames: u64) -> Result<Vec<u8>, String> {
    let (_, mut m, mut h) = collect::open(session)?;
    let mut audio = Vec::new();
    for _ in 0..start {
        if !collect::step(&mut m, &mut h, &mut audio) {
            break;
        }
    }
    for p in poke {
        m.poke(p.addr, p.value);
    }
    let mut v = Vec::with_capacity(frames as usize);
    for _ in 0..frames {
        if !collect::step(&mut m, &mut h, &mut audio) {
            break;
        }
        v.push(m.peek(addr));
    }
    Ok(v)
}

/// Prove the best lives candidates by replay (stops at the first proved).
pub fn prove(c: &Collected, an: &Analysis, session: &[u8], cands: &mut [Candidate], tries: usize) {
    for cand in cands.iter_mut().filter(|x| x.event == Event::Death).take(tries) {
        // The first drop: its frame and the value before it.
        let t = &c.tracks[cand.addr as usize - 0x4000];
        let mut prev = t.start;
        let mut first_drop = None;
        for &(f, v) in &t.changes {
            if v < prev {
                first_drop = Some((f, prev));
                break;
            }
            prev = v;
        }
        let Some((first, before)) = first_drop else { continue };
        let (pc, mem) = match writer_of(session, c.start + first as u64, cand.addr) {
            Ok(Some(x)) => x,
            Ok(None) => {
                cand.proof = Some("the write that made the first drop was not found".into());
                continue;
            }
            Err(e) => {
                cand.proof = Some(e);
                continue;
            }
        };
        let (wt, _) = z80::disassemble(|a| mem[a as usize], pc);
        cand.writer = Some((pc, wt));
        let fell_to = t.changes.iter().map(|x| x.1).min().unwrap_or(t.start);
        let mut last = None;
        for (poke, how) in options(an, &mem, pc) {
            match replay_with(session, c.start, &poke, cand.addr, c.frames) {
                Ok(vals) => {
                    let after: Vec<u8> = vals.iter().skip(first as usize).copied().collect();
                    let min = after.iter().copied().min().unwrap_or(before);
                    let never_fell = vals.windows(2).skip(first.saturating_sub(1) as usize).all(|w| w[1] >= w[0]);
                    if min >= before && never_fell {
                        cand.poke = poke;
                        cand.proved = true;
                        cand.proof = Some(format!(
                            "{how}: replayed with the POKE, ${:04X} stays at {} after the {} drop{} (without it, it fell to {})",
                            cand.addr,
                            before,
                            cand.drops,
                            if cand.drops == 1 { "" } else { "s" },
                            fell_to
                        ));
                        break;
                    }
                    last = Some(format!("{how}: replayed, but ${:04X} still fell to {min}", cand.addr));
                }
                Err(e) => last = Some(e),
            }
        }
        if cand.proved {
            break;
        }
        cand.proof = last;
    }
}

/// The proved POKEs as a `.pok` file (`N` trainer name, `M`/`Z` lines
/// "bank address value original", bank 8 = not paged, `Y` at the end).
pub fn pok_file(cands: &[Candidate]) -> String {
    let mut s = String::new();
    for c in cands.iter().filter(|c| c.proved && !c.poke.is_empty()) {
        let _ = writeln!(s, "NInfinite lives (${:04X})", c.addr);
        for (i, p) in c.poke.iter().enumerate() {
            let tag = if i + 1 == c.poke.len() { 'Z' } else { 'M' };
            let _ = writeln!(s, "{tag} {:>2} {:>5} {:>3} {:>3}", 8, p.addr, p.value, p.original);
        }
    }
    s.push_str("Y\n");
    s
}
