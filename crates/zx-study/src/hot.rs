//! S7d: hot loops. The profiler (S1's, `zx::PerfConfig::profile`) runs
//! during the study's replay: T-states per address and the call tree of
//! every frame, contention included. Per routine (a call tree entry) the
//! study keeps its calls, its inclusive T-states and the frames it ran
//! in; the routine's inner loop is its hottest backward jump.
//! "Why is this fast?" notes name the tricks seen in the routine.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::analyse::{Analysis, Class};

/// Accumulated over the study.
#[derive(Clone, Debug, Default)]
pub struct HotAcc {
    /// Per address: (T-states, executions).
    pub addr: HashMap<u16, (u64, u64)>,
    /// Per routine entry: (calls, inclusive T-states, frames it ran in).
    pub routines: HashMap<u16, (u64, u64, u64)>,
    pub frames: u64,
    pub t_total: u64,
    pub contention: u64,
}

impl HotAcc {
    pub fn add(&mut self, frames: &[zx::PerfFrame]) {
        for f in frames {
            self.frames += 1;
            self.t_total += (f.t_end.saturating_sub(f.t_start)) as u64;
            self.contention += f.contention as u64;
            for c in &f.profile {
                let e = self.addr.entry(c.pc).or_default();
                e.0 += c.t as u64;
                e.1 += c.count as u64;
            }
            // Inclusive time per node: children come after their parent.
            let n = f.calls.len();
            let mut incl: Vec<u64> = f.calls.iter().map(|c| c.self_t as u64).collect();
            for i in (1..n).rev() {
                let p = f.calls[i].parent as usize;
                if p < i {
                    incl[p] += incl[i];
                }
            }
            let mut seen: HashMap<u16, (u64, u64)> = HashMap::new();
            for i in 1..n {
                let c = &f.calls[i];
                // A routine inside itself (recursion) counts once.
                let mut p = c.parent as usize;
                let mut nested = false;
                while p != 0 && p < n {
                    if f.calls[p].entry == c.entry {
                        nested = true;
                        break;
                    }
                    p = f.calls[p].parent as usize;
                }
                if nested {
                    continue;
                }
                let e = seen.entry(c.entry).or_default();
                e.0 += c.calls as u64;
                e.1 += incl[i];
            }
            for (entry, (calls, t)) in seen {
                let e = self.routines.entry(entry).or_default();
                e.0 += calls;
                e.1 += t;
                e.2 += 1;
            }
        }
    }
}

/// One hot routine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HotRoutine {
    pub entry: u16,
    pub name: String,
    pub calls: u64,
    /// T-states per call, contention included.
    pub t_per_call: f64,
    /// Calls per frame (of the frames studied).
    pub per_frame: f64,
    /// Of all the T-states run, this routine's share (inclusive).
    pub share: f64,
    /// The inner loop: [start, end] addresses and its share of the
    /// routine's own time.
    pub inner: Option<(u16, u16, f64)>,
    /// "Why is this fast?" notes.
    pub why: Vec<String>,
}

/// The hot routines, most expensive first (at most `n`).
pub fn hot_routines(acc: &HotAcc, an: &Analysis, image: &[u8], name: &dyn Fn(u16) -> String, n: usize) -> Vec<HotRoutine> {
    let frames = acc.frames.max(1) as f64;
    let total = acc.t_total.max(1) as f64;
    // Routines that run at least once a second and do not wait for the
    // frame (a HALT inside is waiting, not work).
    let mut v: Vec<(&u16, &(u64, u64, u64))> = acc
        .routines
        .iter()
        .filter(|(e, r)| {
            let (lo, hi) = routine_range(an, **e);
            **e >= 0x4000 && r.0 as f64 * 50.0 >= frames && !an.insts.iter().any(|i| i.addr >= lo && i.addr <= hi && i.text == "HALT")
        })
        .collect();
    v.sort_by(|a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(b.0)));
    let mut out = Vec::new();
    for (&entry, &(calls, t, _)) in v.into_iter().take(n) {
        let (lo, hi) = routine_range(an, entry);
        // The inner loop: the backward jump inside the routine whose body
        // costs most.
        let mut inner = None;
        let mut own = 0u64;
        for a in lo..=hi {
            own += acc.addr.get(&a).map_or(0, |x| x.0);
        }
        let mut best = 0u64;
        for i in an.insts.iter().filter(|i| i.addr >= lo && i.addr <= hi) {
            if let Some(tg) = i.target()
                && tg >= lo
                && tg <= i.addr
                && i.op() != "CALL"
            {
                let body: u64 = (tg..=i.addr).map(|a| acc.addr.get(&a).map_or(0, |x| x.0)).sum();
                if body > best {
                    best = body;
                    inner = Some((tg, i.addr, if own > 0 { body as f64 / own as f64 } else { 0.0 }));
                }
            }
        }
        let why = why_fast(an, image, lo, hi, inner);
        out.push(HotRoutine {
            entry,
            name: name(entry),
            calls,
            t_per_call: if calls > 0 { t as f64 / calls as f64 } else { 0.0 },
            per_frame: calls as f64 / frames,
            share: t as f64 / total,
            inner,
            why,
        });
    }
    out
}

/// The routine's code: from its entry to the first RET or JP back out,
/// at most 512 bytes.
pub fn routine_range(an: &Analysis, entry: u16) -> (u16, u16) {
    let Some(&k) = an.at.get(&entry) else { return (entry, entry) };
    let mut hi = entry;
    let mut far = entry as u32;
    let mut prev_end = entry as u32;
    for i in &an.insts[k..] {
        // Past 512 bytes, or a gap (data) after the last branch target.
        if i.addr as u32 > entry as u32 + 512 || (i.addr as u32 != prev_end && i.addr as u32 > far) {
            break;
        }
        prev_end = i.end();
        hi = i.addr;
        if let Some(t) = i.target()
            && t > entry
            && (t as u32) < entry as u32 + 512
        {
            far = far.max(t as u32);
        }
        if i.text.starts_with("RET") && i.text.len() <= 4 && i.addr as u32 >= far {
            break;
        }
        if (i.text.starts_with("JP $") || i.text == "JP (HL)") && i.addr as u32 >= far {
            break;
        }
    }
    (entry, hi)
}

/// Known tricks in a routine.
fn why_fast(an: &Analysis, image: &[u8], lo: u16, hi: u16, inner: Option<(u16, u16, f64)>) -> Vec<String> {
    let insts: Vec<&crate::analyse::Inst> = an.insts.iter().filter(|i| i.addr >= lo && i.addr <= hi).collect();
    let mut why = Vec::new();
    if insts.iter().any(|i| i.text.starts_with("LD SP,")) && insts.iter().filter(|i| i.op() == "POP" || i.op() == "PUSH").count() >= 4 {
        why.push("the stack as a fast pointer: LD SP then POP/PUSH moves two bytes in 10-11 T-states".into());
    }
    if insts.iter().any(|i| an.class[i.addr as usize] == Class::Smc) {
        why.push("self-modifying code: values patched into instructions save loads and registers".into());
    }
    // Unrolled: the same instruction many times in a row.
    let mut run = 1;
    let mut best = 1;
    for w in insts.windows(2) {
        if w[0].text == w[1].text {
            run += 1;
            best = best.max(run);
        } else {
            run = 1;
        }
    }
    if best >= 4 {
        why.push(format!("an unrolled loop: the same instruction {best} times in a row, no loop counter"));
    }
    if insts.iter().any(|i| i.text == "LDIR" || i.text == "LDDR") {
        why.push("block copies with LDIR/LDDR (21 T-states a byte; unrolled LDIs take 16)".into());
    }
    if insts.iter().filter(|i| i.text == "LDI").count() >= 4 {
        why.push("unrolled LDI: 16 T-states a byte against LDIR's 21".into());
    }
    // A look-up table: a table address loaded and then (HL)/(DE) read
    // with L or E computed.
    let lut = insts.windows(3).any(|w| {
        (w[0].text.starts_with("LD H,$") && w[1].text.starts_with("LD L,") && w[2].text.starts_with("LD ") && w[2].text.ends_with(",(HL)"))
            || (w[0].text.starts_with("LD L,") && w[1].text.starts_with("LD H,$") && w[2].text.starts_with("LD ") && w[2].text.ends_with(",(HL)"))
    });
    if lut {
        why.push("a page-aligned look-up table: H holds the table's page, L the index (no multiply)".into());
    }
    if let Some((a, b, s)) = inner {
        let _ = image;
        why.push(format!("the inner loop ${a:04X}-${b:04X} takes {:.0}% of the routine's own time", s * 100.0));
    }
    why
}
