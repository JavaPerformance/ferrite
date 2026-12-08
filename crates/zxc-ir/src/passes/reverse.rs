//! Counted loops reversed (M10a, `djnz`): a byte loop counter that only
//! counts the trips becomes a down-counter that ends at zero, so the
//! backend can keep it in B and close the loop with DJNZ (`dec b / jr nz`
//! at worst) instead of `inc r / ld a,r / cp K / jr c`.
//!
//! The loop (after `rotate`: tested at the bottom) has one latch and one
//! edge in from outside; a header parameter `i: i8` enters as a constant
//! `c0` and comes round as `next = i + 1`, and the latch goes back while
//! `next < K` (or `next != K`; or exits on `>=`/`==`) for a constant `K`.
//! The trip count is `T = K - c0` (for `<`, only when `c0 < K`, so `i`
//! never wraps; for `!=` any `c0`, `T = 0` meaning 256). The new
//! parameter `c` enters as `T`, comes round as `c - 1`, and the latch goes
//! back while `c - 1 != 0`. At every header entry `c = K - i` (mod 256),
//! so any other use of `i` is rematerialised as `K - c` (and of `next` as
//! `K - (c - 1)`) where it is used: the index re-based. Only where that is
//! cheap: such uses neither in the header nor in the latch (blocks that
//! run every trip) nor in an inner loop, in at most two blocks of the
//! loop; uses after the loop are free. Debug uses of `i` become undefined
//! (release builds).

use crate::passes::loops::Loops;
use crate::{BinOp, BlockId, CmpOp, DbgVal, Function, Inst, Op, Term, Ty, Value};

fn defs(f: &Function) -> Vec<Option<(BlockId, usize)>> {
    let mut d = vec![None; f.vtypes.len()];
    for (b, bl) in f.blocks.iter().enumerate() {
        for (i, inst) in bl.insts.iter().enumerate() {
            if let Some(r) = inst.res {
                d[r.0 as usize] = Some((BlockId(b as u32), i));
            }
        }
    }
    d
}

fn op_of<'a>(f: &'a Function, d: &[Option<(BlockId, usize)>], v: Value) -> Option<&'a Op> {
    d[v.0 as usize].map(|(b, i)| &f.block(b).insts[i].op)
}

fn konst(f: &Function, d: &[Option<(BlockId, usize)>], v: Value) -> Option<i64> {
    match op_of(f, d, v) {
        Some(Op::Const(c)) => Some(*c & 0xFF),
        _ => None,
    }
}

/// Run on every loop; true if anything changed.
pub fn run(f: &mut Function) -> bool {
    let mut changed = false;
    for _ in 0..32 {
        if !once(f) {
            break;
        }
        changed = true;
    }
    changed
}

/// Where `v` is used: (block, instruction index or `usize::MAX` for the
/// terminator, debug use).
fn uses_of(f: &Function, v: Value) -> Vec<(BlockId, usize, bool)> {
    let mut out = Vec::new();
    for (b, bl) in f.blocks.iter().enumerate() {
        for (k, i) in bl.insts.iter().enumerate() {
            if i.op.uses().contains(&v) {
                out.push((BlockId(b as u32), k, i.op.is_debug()));
            }
        }
        if bl.term.uses().contains(&v) {
            out.push((BlockId(b as u32), usize::MAX, false));
        }
    }
    out
}

fn once(f: &mut Function) -> bool {
    let loops = Loops::new(f);
    let preds = f.predecessors();
    let d = defs(f);
    for (li, l) in loops.loops.iter().enumerate().rev() {
        let h = l.header;
        if l.latches.len() != 1 || h.0 == 0 {
            continue;
        }
        let latch = l.latches[0];
        let outside: Vec<BlockId> = preds[h.0 as usize].iter().copied().filter(|p| !l.contains(*p)).collect();
        if outside.len() != 1 {
            continue;
        }
        let pre = outside[0];
        let once_to = |b: BlockId| f.block(b).term.targets().iter().filter(|t| t.block == h).count() == 1;
        if pre == latch || !once_to(pre) || !once_to(latch) {
            continue;
        }
        let Term::CondBr(cond, a, b) = &f.block(latch).term else { continue };
        let back_true = a.block == h;
        if back_true == (b.block == h) {
            continue;
        }
        let cond = *cond;
        let latch_t = if back_true { a.clone() } else { b.clone() };
        let pre_t = f.block(pre).term.targets().into_iter().find(|t| t.block == h).unwrap().clone();
        let params = f.block(h).params.clone();
        for (k, &iv) in params.iter().enumerate() {
            if f.ty(iv) != Ty::I8 {
                continue;
            }
            let Some(c0) = konst(f, &d, pre_t.args[k]) else { continue };
            let next = latch_t.args[k];
            let step1 = match op_of(f, &d, next) {
                Some(Op::Bin(BinOp::Add, x, y)) if *x == iv => konst(f, &d, *y) == Some(1),
                Some(Op::Bin(BinOp::Add, y, x)) if *x == iv => konst(f, &d, *y) == Some(1),
                _ => false,
            };
            if !step1 || d[next.0 as usize].map(|x| x.0) != Some(latch) {
                continue;
            }
            // The latch test, as "go back while next < K" or "!= K".
            let test = match op_of(f, &d, cond) {
                Some(Op::Cmp(o, x, y)) if *x == next => konst(f, &d, *y).map(|kk| (*o, kk)),
                Some(Op::Cmp(o, y, x)) if *x == next => konst(f, &d, *y).map(|kk| (o.swapped(), kk)),
                _ => None,
            };
            let Some((o, kk)) = test else { continue };
            let ok = match (o, back_true) {
                (CmpOp::Ult, true) | (CmpOp::Uge, false) => c0 < kk,
                (CmpOp::Ne, true) | (CmpOp::Eq, false) => true,
                _ => false,
            };
            if !ok || d[cond.0 as usize].map(|x| x.0) != Some(latch) {
                continue;
            }
            // The condition is the latch's branch only.
            let cu = uses_of(f, cond);
            if cu.len() != 1 || cu[0] != (latch, usize::MAX, false) {
                continue;
            }
            // `next` beyond the test and the back edge: rematerialised.
            let cond_at = d[cond.0 as usize].unwrap().1;
            let next_def = d[next.0 as usize].unwrap().1;
            let nu = uses_of(f, next);
            let latch_arg_uses = f.block(latch).term.targets().iter().map(|t| t.args.iter().filter(|x| **x == next).count()).sum::<usize>();
            let next_other = latch_arg_uses > 1 || nu.iter().any(|u| !u.2 && !(u.0 == latch && (u.1 == usize::MAX || u.1 == cond_at)));
            // `i` beyond `next`: rematerialised in each block using it.
            let iu = uses_of(f, iv);
            let i_blocks: Vec<BlockId> = {
                let mut v: Vec<BlockId> = iu.iter().filter(|u| !u.2 && !(u.0 == latch && u.1 == next_def)).map(|u| u.0).collect();
                v.sort();
                v.dedup();
                v
            };
            // (not in an inner loop either: that runs more often still)
            let inner = |b: BlockId| l.contains(b) && loops.innermost(b) != Some(li);
            if i_blocks.iter().any(|b| *b == h || *b == latch || inner(*b)) || i_blocks.iter().filter(|b| l.contains(**b)).count() > 2 {
                continue;
            }
            rewrite(f, &Plan { h, latch, pre, k, iv, next, cond, back_true, c0, kk, next_other, i_blocks });
            return true;
        }
    }
    false
}

struct Plan {
    h: BlockId,
    latch: BlockId,
    pre: BlockId,
    k: usize,
    iv: Value,
    next: Value,
    cond: Value,
    back_true: bool,
    c0: i64,
    kk: i64,
    next_other: bool,
    i_blocks: Vec<BlockId>,
}

fn inst(op: Op, res: Value, loc: crate::Loc, scope: u32) -> Inst {
    Inst { res: Some(res), op, loc, scope }
}

fn rewrite(f: &mut Function, p: &Plan) {
    let trips = (p.kk - p.c0) & 0xFF;
    // The new counter: T on entry.
    let c = f.new_value(Ty::I8);
    f.block_mut(p.h).params[p.k] = c;
    let (loc, scope) = (f.block(p.pre).term_loc, f.block(p.pre).term_scope);
    let t0 = f.new_value(Ty::I8);
    f.block_mut(p.pre).insts.push(inst(Op::Const(trips as u8 as i8 as i64), t0, loc, scope));
    for t in f.block_mut(p.pre).term.targets_mut() {
        if t.block == p.h {
            t.args[p.k] = t0;
        }
    }
    // The latch: c' = c - 1, back while c' != 0 (at the end, or where
    // `next` was when the latch uses it).
    let (loc, scope) = (f.block(p.latch).term_loc, f.block(p.latch).term_scope);
    let (m1, cn, zero, nc) = (f.new_value(Ty::I8), f.new_value(Ty::I8), f.new_value(Ty::I8), f.new_value(Ty::I1));
    let next_at = f.block(p.latch).insts.iter().position(|i| i.res == Some(p.next)).unwrap();
    let mut down = vec![inst(Op::Const(-1), m1, loc, scope), inst(Op::Bin(BinOp::Add, c, m1), cn, loc, scope)];
    if p.next_other {
        // next = K - c'
        let kv = f.new_value(Ty::I8);
        down.push(inst(Op::Const(p.kk as u8 as i8 as i64), kv, loc, scope));
        let nl = &mut f.block_mut(p.latch).insts[next_at];
        nl.op = Op::Bin(BinOp::Sub, kv, cn);
        let bl = f.block_mut(p.latch);
        for (j, x) in down.into_iter().enumerate() {
            bl.insts.insert(next_at + j, x);
        }
    } else {
        let bl = f.block_mut(p.latch);
        bl.insts[next_at].op = Op::Const(0);
        bl.insts.extend(down);
    }
    {
        let bl = f.block_mut(p.latch);
        bl.insts.push(inst(Op::Const(0), zero, loc, scope));
        bl.insts.push(inst(Op::Cmp(CmpOp::Ne, cn, zero), nc, loc, scope));
        if let Some(ci) = bl.insts.iter().position(|i| i.res == Some(p.cond)) {
            bl.insts[ci].op = Op::Const(0);
        }
        let Term::CondBr(cv, a, b) = &mut bl.term else { unreachable!() };
        *cv = nc;
        if !p.back_true {
            std::mem::swap(a, b);
        }
        for t in bl.term.targets_mut() {
            if t.block == p.h {
                t.args[p.k] = cn;
            }
        }
    }
    // Debug uses of `next` when it is gone: undefined.
    if !p.next_other {
        undef_dbg(f, p.next);
    }
    // `i` where still used: K - c at the top of each such block.
    for &b in &p.i_blocks {
        let (loc, scope) = f.block(b).insts.first().map_or((f.block(b).term_loc, f.block(b).term_scope), |i| (i.loc, i.scope));
        let (kv, r) = (f.new_value(Ty::I8), f.new_value(Ty::I8));
        let bl = f.block_mut(b);
        for i in bl.insts.iter_mut().filter(|i| !i.op.is_debug()) {
            i.op.map_uses(&mut |v| if v == p.iv { r } else { v });
        }
        bl.term.map_uses(&mut |v| if v == p.iv { r } else { v });
        bl.insts.insert(0, inst(Op::Const(p.kk as u8 as i8 as i64), kv, loc, scope));
        bl.insts.insert(1, inst(Op::Bin(BinOp::Sub, kv, c), r, loc, scope));
    }
    undef_dbg(f, p.iv);
}

fn undef_dbg(f: &mut Function, v: Value) {
    for bl in &mut f.blocks {
        for i in &mut bl.insts {
            if let Op::DbgValue(_, x @ DbgVal::Value(_)) = &mut i.op
                && *x == DbgVal::Value(v)
            {
                *x = DbgVal::Undef;
            }
        }
    }
}
