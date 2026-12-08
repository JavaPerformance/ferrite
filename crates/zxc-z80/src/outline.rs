//! M11: procedural abstraction ("outlining") of compiled code, opt-in
//! (`[compile] compact`, `ZXC_NEXT_EXTRA=outline`).
//!
//! Runs on the finished code of every function (after instruction
//! selection, the peepholes, tail calls and IPRA): an instruction sequence
//! that occurs at least twice in the chosen functions becomes a shared
//! subroutine `__zxc_olN` and each occurrence a `call __zxc_olN` (or a
//! `jp` when the sequence ends with the function's `ret`). The Spectrum
//! ROM owns the RST vectors, so the sites use plain CALLs (3 bytes, 27 T
//! with the stub's RET).
//!
//! A sequence is straight-line code without labels, jumps, calls, stack
//! operations or anything that reads or moves SP (the call pushes a return
//! address), without inline assembler and without debug events other
//! than variable locations (moved to the site). It may span source
//! statements: the site keeps the first instruction's line, flags and
//! CFA. Register and flag effects are those of the sequence, so IPRA's
//! sets and every caller's assumptions stay true. `(ix+d)` and `(iy+d)`
//! work in a stub as at the site (IX and IY are not changed by the call).
//!
//! Stubs are shared only between functions of one placement group (main
//! memory or one 128K bank): they are placed just before the group's
//! first function (lines before a function's start belong to it for
//! banking), outside every function's range, with line 0 (compiler code)
//! and an SP-based CFA (the return address on top).
//!
//! Selection is greedy: the sequence saving the most bytes first (`k`
//! sites of `n` bytes: `k n - 3 k - n - 1`, without the `+ 1` for a
//! `ret` tail), until none saves anything.

use crate::minst::{Mn, Op, R16};
use crate::{AsmLine, Cfa, Event, Item, MInst};
use std::collections::HashMap;

/// What the outliner may touch.
#[derive(Clone, Debug, Default)]
pub struct Select {
    /// Per function (module order): its code may be outlined.
    pub eligible: Vec<bool>,
    /// Per function: its placement group (stubs are shared within one).
    pub group: Vec<String>,
    /// Symbols that must not appear in a stub (compiled functions: banking
    /// renames their labels per placement).
    pub avoid: std::collections::HashSet<String>,
    /// Do not let a sequence cross a statement boundary (every source
    /// statement keeps its own breakpoint address).
    pub keep_statements: bool,
    /// Per code line: may be outlined (a profile's hot lines may not);
    /// empty: every line of an eligible function.
    pub line_ok: Vec<bool>,
}

/// What it did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub stubs: usize,
    pub sites: usize,
    /// Bytes saved (sites' bytes removed minus the calls and the stubs).
    pub saved: i32,
}

/// The longest sequence considered (instructions).
const MAX_LEN: usize = 24;

fn is_sp(o: &Op) -> bool {
    matches!(o, Op::RR(R16::SP) | Op::Ind(R16::SP))
}

/// Can `i` be part of a stub (`last`: as its final instruction)?
fn movable(i: &MInst, last: bool, avoid: &std::collections::HashSet<String>) -> bool {
    match i.mn {
        Mn::Push | Mn::Pop | Mn::Call | Mn::Jp | Mn::Jr | Mn::Djnz | Mn::Halt | Mn::Di | Mn::Ei => return false,
        Mn::Ret => return last && i.ops.is_empty(),
        _ => {}
    }
    !i.ops.iter().any(|o| {
        is_sp(o)
            || matches!(o, Op::Label(_))
            || matches!(o, Op::Imm(m) | Op::Mem(m) if m.sym.as_ref().is_some_and(|s| avoid.contains(s) || s.starts_with('.')))
    })
}

fn bytes(i: &MInst) -> i32 {
    i.cost().bytes as i32
}

/// One straight-line run of movable instructions: (line index, interned
/// instruction id).
struct Run {
    group: usize,
    lines: Vec<usize>,
    ids: Vec<u32>,
    used: Vec<bool>,
}

/// Outline repeated sequences in `code` (the backend's `Output::code`).
pub fn run(code: &mut Vec<AsmLine>, sel: &Select) -> Stats {
    // Function of each line, and each function's first line.
    let mut func_of: Vec<Option<usize>> = vec![None; code.len()];
    let mut first_line: HashMap<usize, usize> = HashMap::new();
    let mut cur = None;
    for (k, l) in code.iter().enumerate() {
        for e in &l.events {
            if let Event::FuncStart(f) = e {
                cur = Some(*f);
                first_line.entry(*f).or_insert(k);
            }
        }
        func_of[k] = cur;
        if l.events.iter().any(|e| matches!(e, Event::FuncEnd(_))) {
            cur = None;
        }
    }
    let mut groups: Vec<String> = Vec::new();
    let gid = |g: &str, groups: &mut Vec<String>| match groups.iter().position(|x| x == g) {
        Some(i) => i,
        None => {
            groups.push(g.to_string());
            groups.len() - 1
        }
    };
    // Interned instructions.
    let mut ids: HashMap<MInst, u32> = HashMap::new();
    let mut insts: Vec<MInst> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut open: Option<Run> = None;
    let close = |open: &mut Option<Run>, runs: &mut Vec<Run>| {
        if let Some(r) = open.take()
            && r.lines.len() >= 2
        {
            runs.push(r);
        }
    };
    for (k, l) in code.iter().enumerate() {
        let Some(f) = func_of[k].filter(|&f| sel.eligible.get(f).copied().unwrap_or(false)) else {
            close(&mut open, &mut runs);
            continue;
        };
        if matches!(l.item, Item::Comment(_)) && l.events.is_empty() {
            continue;
        }
        let other_events = l.events.iter().any(|e| !matches!(e, Event::Var { .. }));
        let Item::Inst(i) = &l.item else {
            close(&mut open, &mut runs);
            continue;
        };
        if other_events || !sel.line_ok.get(k).copied().unwrap_or(true) || !(movable(i, false, &sel.avoid) || movable(i, true, &sel.avoid)) {
            close(&mut open, &mut runs);
            continue;
        }
        let g = gid(sel.group.get(f).map_or("", |s| s.as_str()), &mut groups);
        if sel.keep_statements && l.flags & zxc_debug::flags::STMT != 0 {
            close(&mut open, &mut runs);
        }
        if open.as_ref().is_some_and(|r| r.group != g || func_of[*r.lines.last().unwrap()] != Some(f)) {
            close(&mut open, &mut runs);
        }
        let id = *ids.entry(i.clone()).or_insert_with(|| {
            insts.push(i.clone());
            insts.len() as u32 - 1
        });
        let r = open.get_or_insert_with(|| Run { group: g, lines: Vec::new(), ids: Vec::new(), used: Vec::new() });
        r.lines.push(k);
        r.ids.push(id);
        r.used.push(false);
        if !movable(i, false, &sel.avoid) {
            // (a final `ret`)
            close(&mut open, &mut runs);
        }
    }
    close(&mut open, &mut runs);
    let size: Vec<i32> = insts.iter().map(bytes).collect();
    let mid_ok: Vec<bool> = insts.iter().map(|i| movable(i, false, &sel.avoid)).collect();

    // Greedy selection.
    struct Pick {
        group: usize,
        seq: Vec<u32>,
        sites: Vec<(usize, usize)>,
        tail: bool,
    }
    let mut picks: Vec<Pick> = Vec::new();
    let mut stats = Stats::default();
    loop {
        let mut occ: HashMap<(usize, &[u32]), Vec<(usize, usize)>> = HashMap::new();
        for (ri, r) in runs.iter().enumerate() {
            let n = r.ids.len();
            for s in 0..n {
                for len in 2..=MAX_LEN.min(n - s) {
                    let e = s + len - 1;
                    if r.used[e] {
                        break;
                    }
                    if r.used[s] {
                        break;
                    }
                    // (only the last may be a `ret`)
                    if !mid_ok[r.ids[e - 1] as usize] {
                        break;
                    }
                    occ.entry((r.group, &r.ids[s..=e])).or_default().push((ri, s));
                }
            }
        }
        let mut best: Option<(i32, usize, (usize, usize), usize, &[u32], Vec<(usize, usize)>)> = None;
        for ((g, seq), list) in &occ {
            let len = seq.len();
            let mut sites = Vec::new();
            let mut last: HashMap<usize, usize> = HashMap::new();
            let mut list = list.clone();
            list.sort();
            for (ri, s) in list {
                if last.get(&ri).is_none_or(|&e| e <= s) {
                    sites.push((ri, s));
                    last.insert(ri, s + len);
                }
            }
            let k = sites.len() as i32;
            if k < 2 {
                continue;
            }
            let n: i32 = seq.iter().map(|&i| size[i as usize]).sum();
            let tail = !mid_ok[*seq.last().unwrap() as usize];
            let save = k * n - 3 * k - n - if tail { 0 } else { 1 };
            if save <= 0 {
                continue;
            }
            let key = (save, len, std::cmp::Reverse(sites[0]));
            let better = match &best {
                None => true,
                Some((bs, bl, bf, _, _, _)) => key > (*bs, *bl, std::cmp::Reverse(*bf)),
            };
            if better {
                best = Some((save, len, sites[0], *g, seq, sites));
            }
        }
        let Some((save, len, _, g, seq, sites)) = best else { break };
        let seq = seq.to_vec();
        for &(ri, s) in &sites {
            for u in &mut runs[ri].used[s..s + len] {
                *u = true;
            }
        }
        stats.saved += save;
        stats.sites += sites.len();
        stats.stubs += 1;
        let tail = !mid_ok[*seq.last().unwrap() as usize];
        picks.push(Pick { group: g, seq, sites, tail });
    }
    if picks.is_empty() {
        return stats;
    }

    // Rewrite the sites.
    let mut remove = vec![false; code.len()];
    for (n, p) in picks.iter().enumerate() {
        let label = format!("__zxc_ol{n}");
        for &(ri, s) in &p.sites {
            let lines = &runs[ri].lines[s..s + p.seq.len()];
            let mut vars: Vec<Event> = Vec::new();
            for &k in &lines[1..] {
                vars.extend(code[k].events.drain(..));
                remove[k] = true;
            }
            let at = &mut code[lines[0]];
            at.item = Item::Inst(MInst {
                mn: if p.tail { Mn::Jp } else { Mn::Call },
                ops: vec![Op::Label(label.clone())],
            });
            at.events.extend(vars);
            if !p.tail {
                at.events.push(Event::Call { callee: label.clone() });
            }
        }
    }
    // The stubs, before each group's first function.
    let mut before: HashMap<usize, Vec<AsmLine>> = HashMap::new();
    for (n, p) in picks.iter().enumerate() {
        let (ri, s) = p.sites[0];
        let f = func_of[runs[ri].lines[s]].unwrap();
        // the group's first function in code order
        let first = (0..sel.group.len())
            .filter(|&k| sel.group[k] == groups[p.group] && first_line.contains_key(&k))
            .min_by_key(|k| first_line[k])
            .unwrap_or(f);
        let cfa = Some(Cfa { reg: zxc_debug::FrameReg::Sp, off: 0, ix_saved: None });
        let v = before.entry(first_line[&first]).or_default();
        if v.is_empty() {
            v.push(AsmLine::raw(Item::Comment("compact code (M11 outlined sequences)".into())));
        }
        v.push(AsmLine::raw(Item::Label(format!("__zxc_ol{n}"))));
        for &i in &p.seq {
            v.push(AsmLine { cfa, ..AsmLine::raw(Item::Inst(insts[i as usize].clone())) });
        }
        if !p.tail {
            v.push(AsmLine { cfa, ..AsmLine::raw(Item::Inst(MInst { mn: Mn::Ret, ops: Vec::new() })) });
        }
    }
    let old = std::mem::take(code);
    for (k, l) in old.into_iter().enumerate() {
        if let Some(v) = before.remove(&k) {
            code.extend(v);
        }
        if !remove[k] {
            code.push(l);
        }
    }
    stats
}
