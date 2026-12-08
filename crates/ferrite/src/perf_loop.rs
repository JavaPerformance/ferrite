//! Find the game loop of a game without Kit telemetry (S1 phase 3,
//! docs/studio/PERF.md §2): where the main program waits for the next
//! frame, and so where each update starts.
//!
//! Two passes over a copy of the machine:
//! 1. the source-level profile (`PerfConfig::profile`) gives each
//!    address's T-states and executions: the candidates are HALTs that
//!    halted, and tight backward conditional jumps that spin (a poll of a
//!    frame counter, as the Kit's `fr_update` does);
//! 2. probes at each candidate's start and its exit (the instruction run
//!    when the wait is over): a frame wait is left right after an
//!    interrupt routine returns, nearly every time, at a steady rate. Work
//!    loops end anywhere.
//!
//! The best candidate becomes a [`Telemetry`] marked `detected`: the
//! tracker then times updates from its probes as it does the Kit's.

use std::collections::HashMap;

use crate::perf::Telemetry;

/// How the loop waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitKind {
    Halt,
    /// A loop polling memory (a frame counter).
    Poll,
}

/// A loop found.
#[derive(Clone, Debug, PartialEq)]
pub struct LoopGuess {
    pub kind: WaitKind,
    /// The wait's first instruction (the HALT, the poll loop's head) and
    /// where execution goes when it is over (an update starts).
    pub wait_at: u16,
    pub exit: u16,
    /// Frames per update (average), updates a second.
    pub frames_per_update: f32,
    pub per_s: f32,
    /// Cycles by length: 1..8 frames, 9+.
    pub hist: [u32; 9],
    /// Share of the exits right after an interrupt routine returned.
    pub after_int: f32,
    /// Share of the time spent waiting there.
    pub wait_share: f32,
    /// 0..1: after_int times the share of updates of the usual length (or
    /// one frame more).
    pub confidence: f32,
    /// Candidates looked at.
    pub candidates: usize,
}

impl LoopGuess {
    /// The probes the tracker times updates with.
    pub fn telemetry(&self) -> Telemetry {
        Telemetry { update_end: Some(self.wait_at), update_start: Some(self.exit), detected: true, ..Default::default() }
    }

    /// The usual cadence (frames).
    pub fn typical(&self) -> u32 {
        self.hist.iter().enumerate().max_by_key(|(i, n)| (**n, usize::MAX - i)).map_or(1, |(i, _)| i as u32 + 1)
    }

    pub fn text(&self, describe: impl Fn(u16) -> String) -> String {
        let how = match self.kind {
            WaitKind::Halt => format!("HALT at {}", describe(self.wait_at)),
            WaitKind::Poll => format!("a wait loop at {}", describe(self.wait_at)),
        };
        format!(
            "detected ({:.0} % confidence): {how}, updates start at {} · {:.1} updates/s, usually every {} frame{} · waiting {:.0} % of the time",
            self.confidence * 100.0,
            describe(self.exit),
            self.per_s,
            self.typical(),
            if self.typical() == 1 { "" } else { "s" },
            self.wait_share * 100.0
        )
    }
}

/// A wait candidate: kind, start, exit, the T-states spent in it.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    kind: WaitKind,
    at: u16,
    exit: u16,
    t: u64,
}

/// A backward jump at `a` (JR, JR cc, JP, JP cc) over at most 64 bytes:
/// (the loop's head, whether it is conditional, its length).
fn backward_jump(m: &zx::Machine, a: u16) -> Option<(u16, bool, u16)> {
    let op = m.peek(a);
    match op {
        0x18 | 0x20 | 0x28 | 0x30 | 0x38 => {
            let d = m.peek(a.wrapping_add(1)) as i8;
            (d < 0).then(|| (a.wrapping_add(2).wrapping_add(d as i16 as u16), op != 0x18, 2))
        }
        0xC3 | 0xC2 | 0xCA | 0xD2 | 0xDA | 0xE2 | 0xEA | 0xF2 | 0xFA => {
            let to = m.peek(a.wrapping_add(1)) as u16 | (m.peek(a.wrapping_add(2)) as u16) << 8;
            (to <= a && a - to <= 64).then_some((to, op != 0xC3, 3))
        }
        _ => None,
    }
}

/// A conditional forward jump at `x`: its target.
fn forward_exit(m: &zx::Machine, x: u16) -> Option<u16> {
    match m.peek(x) {
        0x20 | 0x28 | 0x30 | 0x38 => {
            let d = m.peek(x.wrapping_add(1)) as i8;
            (d >= 0).then(|| x.wrapping_add(2).wrapping_add(d as u16))
        }
        0xC2 | 0xCA | 0xD2 | 0xDA | 0xE2 | 0xEA | 0xF2 | 0xFA => {
            Some(m.peek(x.wrapping_add(1)) as u16 | (m.peek(x.wrapping_add(2)) as u16) << 8)
        }
        _ => None,
    }
}

/// Exits within this many T-states of an interrupt routine's return count
/// as "right after it" (a poll loop notices within an iteration or two).
const AFTER_INT_T: u64 = 400;

/// Look for the loop on `m` (a copy: it runs `2 * frames` frames on it,
/// with no input). The machine's recording is off afterwards.
pub fn find_loop(m: &mut zx::Machine, frames: u32) -> Result<LoopGuess, String> {
    let frames = frames.max(50);
    // Pass 1: the profile.
    m.set_perf(Some(zx::PerfConfig { profile: true, ..Default::default() }));
    let mut t: HashMap<u16, (u64, u64)> = HashMap::new();
    let mut audio = Vec::new();
    let mut run = |m: &mut zx::Machine, n: u32, each: &mut dyn FnMut(zx::PerfFrame)| {
        m.set_frame_skip(true);
        for _ in 0..n {
            while m.run_frame().breakpoint {}
            audio.clear();
            m.take_audio(&mut audio);
            for f in m.take_perf_frames() {
                each(f);
            }
        }
        m.set_frame_skip(false);
    };
    let mut total = 0u64;
    run(m, frames, &mut |f| {
        total += f.total as u64;
        for c in &f.profile {
            let e = t.entry(c.pc).or_default();
            e.0 += c.t as u64;
            e.1 += c.count as u64;
        }
    });
    let mut cands: Vec<Candidate> = Vec::new();
    for (&a, &(ta, n)) in &t {
        if n == 0 {
            continue;
        }
        if m.peek(a) == 0x76 {
            cands.push(Candidate { kind: WaitKind::Halt, at: a, exit: a.wrapping_add(1), t: ta });
        } else if n >= frames as u64
            && let Some((head, cond, len)) = backward_jump(m, a)
        {
            // A loop that spins: its exits are the fall-through of a
            // conditional jump back, and the conditional jumps out of it
            // (instructions that ran in it: the profile has them).
            let body: u64 = (head..=a).filter_map(|x| t.get(&x)).map(|v| v.0).sum();
            let mut exits = Vec::new();
            if cond {
                exits.push(a.wrapping_add(len));
            }
            for x in head..a {
                if t.get(&x).is_some_and(|v| v.1 > 0)
                    && let Some(to) = forward_exit(m, x)
                    && (to > a || to < head)
                {
                    exits.push(to);
                }
            }
            for exit in exits {
                cands.push(Candidate { kind: WaitKind::Poll, at: head, exit, t: body });
            }
        }
    }
    cands.sort_by(|x, y| y.t.cmp(&x.t).then(x.at.cmp(&y.at)).then(x.exit.cmp(&y.exit)));
    cands.dedup_by_key(|c| (c.at, c.exit));
    cands.truncate(10);
    if cands.is_empty() {
        m.set_perf(None);
        return Err("No wait found: no HALT ran and no loop spun (the game may run in its interrupt routine)".into());
    }
    // Pass 2: probes at each candidate's start and exit.
    let mut probes: Vec<u16> = cands.iter().flat_map(|c| [c.at, c.exit]).collect();
    probes.sort_unstable();
    probes.dedup();
    m.set_perf(Some(zx::PerfConfig { probes, ..Default::default() }));
    // Per candidate: exits (abs T), those right after an interrupt, the
    // wait (first arrival at its start .. its exit).
    #[derive(Default, Clone)]
    struct Seen {
        exits: Vec<u64>,
        after: u32,
        arrived: Option<u64>,
        wait: u64,
    }
    let mut seen = vec![Seen::default(); cands.len()];
    let mut last_int_end: Option<u64> = None;
    let mut total2 = 0u64;
    run(m, frames, &mut |f| {
        let base = f.frame * f.total as u64;
        total2 += f.total as u64;
        for e in &f.events {
            let abs = base + e.t as u64;
            match e.kind {
                zx::PerfKind::IntEnd => last_int_end = Some(abs),
                zx::PerfKind::Probe => {
                    for (c, s) in cands.iter().zip(seen.iter_mut()) {
                        if e.a == c.exit {
                            s.exits.push(abs);
                            if last_int_end.is_some_and(|i| abs >= i && abs - i <= AFTER_INT_T) {
                                s.after += 1;
                            }
                            if let Some(a0) = s.arrived.take() {
                                s.wait += abs - a0;
                            }
                        }
                        if e.a == c.at && s.arrived.is_none() {
                            s.arrived = Some(abs);
                        }
                    }
                }
                _ => {}
            }
        }
    });
    m.set_perf(None);
    let frame_t = m.model().frame_tstates() as u64;
    let hz = m.model().frame_hz() as f32;
    let mut best: Option<LoopGuess> = None;
    for (c, s) in cands.iter().zip(&seen) {
        // At least 2 updates a second, and most right after an interrupt.
        if (s.exits.len() as u32) * 25 < frames || s.exits.len() < 3 {
            continue;
        }
        let after = s.after as f32 / s.exits.len() as f32;
        if after < 0.75 {
            continue;
        }
        let mut hist = [0u32; 9];
        for w in s.exits.windows(2) {
            let f = ((w[1] - w[0]) as f64 / frame_t as f64).round().max(1.0) as usize;
            hist[(f - 1).min(8)] += 1;
        }
        let cycles = hist.iter().sum::<u32>().max(1);
        let g = LoopGuess {
            kind: c.kind,
            wait_at: c.at,
            exit: c.exit,
            frames_per_update: frames as f32 / s.exits.len() as f32,
            per_s: s.exits.len() as f32 * hz / frames as f32,
            hist,
            after_int: after,
            wait_share: s.wait as f32 / total2.max(1) as f32,
            confidence: 0.0,
            candidates: cands.len(),
        };
        let typ = g.typical() as usize;
        let steady = (hist[typ - 1] + hist.get(typ).copied().unwrap_or(0)) as f32 / cycles as f32;
        let g = LoopGuess { confidence: (after * steady).clamp(0.0, 1.0), ..g };
        // The outermost wait (fewest exits) wins; then the most waiting.
        let better = match &best {
            None => true,
            Some(b) => (g.per_s < b.per_s * 0.9) || ((g.per_s - b.per_s).abs() <= b.per_s * 0.1 && g.wait_share > b.wait_share),
        };
        if better {
            best = Some(g);
        }
    }
    let _ = total;
    best.ok_or_else(|| {
        "No frame wait found: the waits seen did not end right after the interrupt (the game may run in its interrupt routine)"
            .to_string()
    })
}

/// A copy of `m` to experiment on: its state in a new machine of the same
/// model and options (the tape is not copied).
pub fn copy_machine(m: &zx::Machine) -> Result<zx::Machine, String> {
    let mut c = zx::Machine::new(m.model());
    c.set_options(m.options().clone());
    c.load_state(&m.save_state())?;
    c.set_input_regs(&m.input_regs());
    Ok(c)
}
