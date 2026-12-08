//! Live-range splitting around busy inner loops: a value that an inner
//! loop carries through without using it, when more bytes are live in
//! that loop than the registers hold, is written to a frame slot before
//! the loop and read back after it. The original value then ends before
//! the loop and the copy starts after it, so the register allocator can
//! keep it in a register in the outer loop while the inner loop has the
//! registers to itself (the sieve's `i`: in a register for every
//! candidate, in memory only while a prime's multiples are crossed off).
//! The inner loop must be entered on some iterations of the outer one
//! only (a write and a read on every iteration cost more than they save).
//!
//! The copy read back replaces the value wherever it reaches (new block
//! parameters where the two meet), so `dbg.value`s follow it. Only an
//! inner loop entered from one block, left to one block that nothing
//! else but that entry block reaches, qualifies.

use std::collections::HashMap;

use crate::passes::cfg::Dom;
use crate::passes::loops::Loops;
use crate::*;

/// Bytes the inner loop may keep live before values are split off (BC,
/// DE, HL).
const REG_BYTES: u32 = 6;

/// Returns true if anything changed.
pub fn run(f: &mut Function) -> bool {
    let mut any = false;
    for _ in 0..8 {
        if !split_one(f) {
            break;
        }
        any = true;
    }
    any
}

/// Values live into each block.
fn live_in(f: &Function) -> Vec<Vec<bool>> {
    let n = f.vtypes.len();
    let nb = f.blocks.len();
    let mut used = vec![vec![false; n]; nb];
    let mut def = vec![vec![false; n]; nb];
    for (bi, b) in f.blocks.iter().enumerate() {
        for p in &b.params {
            def[bi][p.0 as usize] = true;
        }
        for i in &b.insts {
            for u in i.op.uses() {
                if !def[bi][u.0 as usize] {
                    used[bi][u.0 as usize] = true;
                }
            }
            if let Some(r) = i.res {
                def[bi][r.0 as usize] = true;
            }
        }
        for u in b.term.uses() {
            if !def[bi][u.0 as usize] {
                used[bi][u.0 as usize] = true;
            }
        }
    }
    let mut live = used.clone();
    loop {
        let mut changed = false;
        for bi in (0..nb).rev() {
            let mut out = vec![false; n];
            for s in f.blocks[bi].term.successors() {
                for (k, x) in live[s.0 as usize].iter().enumerate() {
                    out[k] |= *x;
                }
            }
            for k in 0..n {
                let x = used[bi][k] || (out[k] && !def[bi][k]);
                if x && !live[bi][k] {
                    live[bi][k] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    live
}

fn split_one(f: &mut Function) -> bool {
    let lp = Loops::new(f);
    let live = live_in(f);
    let preds = f.predecessors();
    let mut remat = vec![false; f.vtypes.len()];
    let mut def_block: HashMap<Value, BlockId> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for p in &b.params {
            def_block.insert(*p, BlockId(bi as u32));
        }
        for i in &b.insts {
            if let Some(r) = i.res {
                def_block.insert(r, BlockId(bi as u32));
                if matches!(i.op, Op::Const(_) | Op::Addr(..) | Op::SlotAddr(_)) {
                    remat[r.0 as usize] = true;
                }
            }
        }
    }
    for l in lp.loops.iter().filter(|l| l.parent.is_some()) {
        let h = l.header;
        let outside: Vec<BlockId> = preds[h.0 as usize].iter().copied().filter(|p| !l.contains(*p)).collect();
        let [s] = outside[..] else { continue };
        // One exit block, reached from the loop and the entry block only.
        let mut exits: Vec<BlockId> = Vec::new();
        for &b in &l.blocks {
            for t in f.blocks[b.0 as usize].term.successors() {
                if !l.contains(t) && !exits.contains(&t) {
                    exits.push(t);
                }
            }
        }
        let [e] = exits[..] else { continue };
        if !preds[e.0 as usize].iter().all(|p| *p == s || l.contains(*p))
            || !preds[s.0 as usize].iter().all(|p| !l.contains(*p))
        {
            continue;
        }
        // Bytes live in the loop, and the values only carried through.
        let mut used_in = vec![false; f.vtypes.len()];
        let mut bytes = 0u32;
        for &b in &l.blocks {
            let blk = &f.blocks[b.0 as usize];
            for i in &blk.insts {
                for u in i.op.uses() {
                    used_in[u.0 as usize] = true;
                }
            }
            for u in blk.term.uses() {
                used_in[u.0 as usize] = true;
            }
        }
        let wide = |v: usize| matches!(f.vtypes[v], Ty::I8 | Ty::I16 | Ty::Ptr | Ty::I1);
        let mut through = Vec::new();
        for (v, &x) in live[h.0 as usize].iter().enumerate() {
            if !x || remat[v] || !wide(v) {
                continue;
            }
            bytes += f.vtypes[v].bytes() as u32;
            // (An `i1` has no memory form.)
            let carried = !used_in[v] && f.vtypes[v] != Ty::I1;
            if carried && !l.contains(def_block[&Value(v as u32)]) && live[e.0 as usize][v] {
                through.push(Value(v as u32));
            }
        }
        for p in &f.blocks[h.0 as usize].params {
            bytes += f.ty(*p).bytes() as u32;
        }
        if bytes <= REG_BYTES || through.is_empty() {
            continue;
        }
        // The outer loop must use them (else nothing gains), and enter
        // the inner loop only on some iterations (a write and a read on
        // every one cost more than they save).
        let outer = &lp.loops[l.parent.unwrap()];
        let dom = Dom::new(f);
        if outer.latches.iter().any(|lt| dom.dominates(s, *lt)) {
            continue;
        }
        // Nor when the outer loop has more live than the registers hold
        // anyway (the value would not get one there either).
        let oh = outer.header;
        let outer_bytes: u32 = live[oh.0 as usize]
            .iter()
            .enumerate()
            .filter(|(v, x)| **x && !remat[*v] && wide(*v))
            .map(|(v, _)| f.vtypes[v].bytes() as u32)
            .sum::<u32>()
            + f.blocks[oh.0 as usize].params.iter().map(|p| f.ty(*p).bytes() as u32).sum::<u32>();
        if outer_bytes > REG_BYTES {
            continue;
        }
        let used_outer = |v: Value| {
            outer.blocks.iter().filter(|b| !l.contains(**b)).any(|b| {
                let blk = &f.blocks[b.0 as usize];
                blk.insts.iter().any(|i| !i.op.is_debug() && i.op.uses().contains(&v)) || blk.term.uses().contains(&v)
            })
        };
        through.retain(|v| used_outer(*v));
        if through.is_empty() {
            continue;
        }
        for v in through {
            split(f, v, s, e, def_block[&v]);
        }
        return true;
    }
    false
}

/// Write `v` to a new slot at the end of `s`, read it back at the start
/// of `e`, and give every use the copy reaching it.
fn split(f: &mut Function, v: Value, s: BlockId, e: BlockId, d: BlockId) {
    let t = f.ty(v);
    let slot = f.add_slot(t.bytes(), 1, "");
    // The store: after the last use of `v` in `s` (before the branch's
    // comparison when it is last).
    let sb = &f.blocks[s.0 as usize];
    let mut at = sb
        .insts
        .iter()
        .rposition(|i| i.res == Some(v) || (!i.op.is_debug() && i.op.uses().contains(&v)))
        .map_or(0, |k| k + 1);
    if let Term::CondBr(c, ..) = &sb.term
        && let Some(k) = sb.insts.iter().position(|i| i.res == Some(*c))
        && k >= at
    {
        at = k;
    }
    let (loc, scope) = (sb.term_loc, sb.term_scope);
    let a1 = f.new_value(Ty::Ptr);
    let sb = &mut f.blocks[s.0 as usize];
    sb.insts.insert(at, Inst { res: Some(a1), op: Op::SlotAddr(slot), loc, scope });
    sb.insts.insert(at + 1, Inst { res: None, op: Op::Store(a1, v, false), loc, scope });
    // The load at the start of `e`.
    let eb = &f.blocks[e.0 as usize];
    let (loc, scope) = eb.insts.first().map_or((eb.term_loc, eb.term_scope), |i| (i.loc, i.scope));
    let a2 = f.new_value(Ty::Ptr);
    let w = f.new_value(t);
    let eb = &mut f.blocks[e.0 as usize];
    eb.insts.insert(0, Inst { res: Some(a2), op: Op::SlotAddr(slot), loc, scope });
    eb.insts.insert(1, Inst { res: Some(w), op: Op::Load(a2, false), loc, scope });
    // Where the two meet: parameters (pruned by liveness).
    let dom = Dom::new(f);
    let df = dom.frontiers(f);
    let live = live_in(f);
    let mut phi: Vec<BlockId> = Vec::new();
    let mut work = vec![e];
    while let Some(b) = work.pop() {
        for &j in &df[b.0 as usize] {
            if j == d || phi.contains(&j) || !live[j.0 as usize][v.0 as usize] || !dom.dominates(d, j) {
                continue;
            }
            phi.push(j);
            work.push(j);
        }
    }
    let mut param: HashMap<BlockId, Value> = HashMap::new();
    for &j in &phi {
        let p = f.new_value(t);
        f.blocks[j.0 as usize].params.push(p);
        param.insert(j, p);
    }
    // The definition reaching the end of block `b`.
    let reach = |b: BlockId| -> Value {
        let mut x = b;
        loop {
            if x == e {
                return w;
            }
            if let Some(p) = param.get(&x) {
                return *p;
            }
            if x == d {
                return v;
            }
            match dom.idom(x) {
                Some(y) => x = y,
                None => return v,
            }
        }
    };
    let preds = f.predecessors();
    // Arguments for the new parameters.
    for &j in &phi {
        for &pb in &preds[j.0 as usize] {
            let val = reach(pb);
            for tg in f.blocks[pb.0 as usize].term.targets_mut() {
                if tg.block == j {
                    tg.args.push(val);
                }
            }
        }
    }
    // Uses: in `e` after the load, in blocks reached through `e` or a
    // parameter. The store keeps `v`.
    let nb = f.blocks.len();
    for bi in 0..nb {
        let b = BlockId(bi as u32);
        let r = reach(b);
        if r == v {
            continue;
        }
        let blk = &mut f.blocks[bi];
        let start = if b == e { 2 } else { 0 };
        for i in &mut blk.insts[start..] {
            i.op.map_uses(&mut |x| if x == v { r } else { x });
        }
        // Arguments to the new parameters are already right; others too
        // take the reaching copy.
        let nphi: Vec<BlockId> = phi.clone();
        for tg in blk.term.targets_mut() {
            let n = tg.args.len() - usize::from(nphi.contains(&tg.block));
            for a in &mut tg.args[..n] {
                if *a == v {
                    *a = r;
                }
            }
        }
        if let Term::CondBr(c, ..) | Term::Switch(c, ..) | Term::Ret(Some(c)) = &mut blk.term
            && *c == v
        {
            *c = r;
        }
    }
}
