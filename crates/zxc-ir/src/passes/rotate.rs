//! Loop rotation: a loop whose header only tests (`for`, `while`) gets a
//! copy of the test at the end of every latch, so each iteration ends in
//! one conditional jump back to the body instead of a jump to the test
//! and a conditional jump out. The original header is left as the test
//! before the first iteration (folded away when it is known to pass).
//!
//! Values of the header used in the loop body become parameters of the
//! body's first block; values used after the loop become parameters of
//! the exit block. The copies keep the header's locations (its line is
//! still stepped on every iteration).

use std::collections::HashMap;

use crate::passes::loops::Loops;
use crate::*;

/// Largest header (instructions, debug ones excluded) copied.
const MAX_HEADER: usize = 8;

/// Rotate every loop that qualifies. Returns true if anything changed.
pub fn run(f: &mut Function) -> bool {
    let mut done: Vec<BlockId> = Vec::new();
    let mut any = false;
    for _ in 0..f.blocks.len().min(64) {
        let lp = Loops::new(f);
        let Some((h, latches, blocks)) = lp
            .loops
            .iter()
            .rev()
            .filter(|l| !done.contains(&l.header))
            .find(|l| rotatable(f, l))
            .map(|l| (l.header, l.latches.clone(), l.blocks.clone()))
        else {
            break;
        };
        done.push(h);
        rotate(f, h, &latches, &blocks);
        any = true;
    }
    any
}

fn preds(f: &Function, b: BlockId) -> usize {
    f.blocks.iter().map(|x| x.term.targets().iter().filter(|t| t.block == b).count()).sum()
}

fn rotatable(f: &Function, l: &crate::passes::loops::Loop) -> bool {
    let h = &f.blocks[l.header.0 as usize];
    let Term::CondBr(_, a, b) = &h.term else { return false };
    let (t, e) = match (l.contains(a.block), l.contains(b.block)) {
        (true, false) => (a.block, b.block),
        (false, true) => (b.block, a.block),
        _ => return false,
    };
    if t == l.header || preds(f, t) != 1 || e == l.header {
        return false;
    }
    // The header is a cheap test.
    let mut n = 0;
    for i in &h.insts {
        match &i.op {
            Op::DbgValue(..) | Op::DbgDeclare(..) | Op::Stmt => {}
            Op::Call(..) | Op::Store(..) | Op::Intrinsic(..) | Op::Asm(_) | Op::Load(_, true) => return false,
            _ => n += 1,
        }
    }
    if n > MAX_HEADER {
        return false;
    }
    // Every latch jumps back unconditionally; only the header leaves.
    for &bb in &l.blocks {
        let term = &f.blocks[bb.0 as usize].term;
        if bb == l.header {
            continue;
        }
        if matches!(term, Term::Ret(_) | Term::Unreachable) || term.targets().iter().any(|x| !l.contains(x.block)) {
            return false;
        }
    }
    // Values of the header used after the loop: only through the exit
    // block, entered from the header alone.
    let hv = header_values(f, l.header);
    let used_after = f
        .blocks
        .iter()
        .enumerate()
        .filter(|(bi, _)| !l.contains(BlockId(*bi as u32)))
        .any(|(_, b)| block_uses(b).iter().any(|u| hv.contains(u)));
    !used_after || preds(f, e) == 1
}

fn header_values(f: &Function, h: BlockId) -> Vec<Value> {
    let b = &f.blocks[h.0 as usize];
    b.params.iter().copied().chain(b.insts.iter().filter_map(|i| i.res)).collect()
}

fn block_uses(b: &Block) -> Vec<Value> {
    let mut v: Vec<Value> = b.insts.iter().flat_map(|i| i.op.uses()).collect();
    v.extend(b.term.uses());
    v
}

fn map_block(b: &mut Block, m: &dyn Fn(Value) -> Value) {
    for i in &mut b.insts {
        i.op.map_uses(&mut |v| m(v));
    }
    b.term.map_uses(&mut |v| m(v));
}

fn rotate(f: &mut Function, h: BlockId, latches: &[BlockId], blocks: &[BlockId]) {
    let hi = h.0 as usize;
    let inside = |b: usize| blocks.binary_search(&BlockId(b as u32)).is_ok();
    let Term::CondBr(_, a, _) = &f.blocks[hi].term else { return };
    let t_first = inside(a.block.0 as usize);
    let (t, e) = {
        let Term::CondBr(_, a, b) = &f.blocks[hi].term else { return };
        if t_first { (a.block, b.block) } else { (b.block, a.block) }
    };
    let e_single = preds(f, e) == 1;
    let hv = header_values(f, h);
    let mut in_loop: Vec<Value> = Vec::new();
    let mut after: Vec<Value> = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        if bi == hi {
            continue;
        }
        let list = if inside(bi) { &mut in_loop } else { &mut after };
        for u in block_uses(b) {
            if hv.contains(&u) && !list.contains(&u) {
                list.push(u);
            }
        }
    }
    // The body's and the exit's new parameters.
    let tp: HashMap<Value, Value> = in_loop.iter().map(|&v| (v, f.new_value(f.ty(v)))).collect();
    let ep: HashMap<Value, Value> = after.iter().map(|&v| (v, f.new_value(f.ty(v)))).collect();
    for &v in &in_loop {
        f.blocks[t.0 as usize].params.push(tp[&v]);
    }
    for &v in &after {
        f.blocks[e.0 as usize].params.push(ep[&v]);
    }
    {
        let Term::CondBr(_, a, b) = &mut f.blocks[hi].term else { return };
        let (ta, ea) = if t_first { (a, b) } else { (b, a) };
        ta.args.extend(in_loop.iter().copied());
        ea.args.extend(after.iter().copied());
    }
    for bi in 0..f.blocks.len() {
        if bi == hi {
            continue;
        }
        let m: &HashMap<Value, Value> = if inside(bi) { &tp } else { &ep };
        if m.is_empty() {
            continue;
        }
        map_block(&mut f.blocks[bi], &|v| m.get(&v).copied().unwrap_or(v));
    }
    // A copy of the header at the end of every latch (in a new block
    // when the latch branches elsewhere too).
    let header = f.blocks[hi].clone();
    for &l in latches {
        let li = l.0 as usize;
        let (dst, args) = match f.blocks[li].term.clone() {
            Term::Br(tgt) => (li, tgt.args),
            _ => {
                let n = f.add_block();
                for p in &header.params {
                    let v = f.new_value(f.ty(*p));
                    f.blocks[n.0 as usize].params.push(v);
                }
                for tg in f.blocks[li].term.targets_mut() {
                    if tg.block == h {
                        tg.block = n;
                    }
                }
                f.blocks[n.0 as usize].term_loc = header.term_loc;
                f.blocks[n.0 as usize].term_scope = header.term_scope;
                (n.0 as usize, f.blocks[n.0 as usize].params.clone())
            }
        };
        let mut m: HashMap<Value, Value> = header.params.iter().copied().zip(args.iter().copied()).collect();
        for i in &header.insts {
            let mut op = i.op.clone();
            op.map_uses(&mut |v| m.get(&v).copied().unwrap_or(v));
            let res = i.res.map(|r| {
                let n = f.new_value(f.ty(r));
                m.insert(r, n);
                n
            });
            f.blocks[dst].insts.push(Inst { res, op, loc: i.loc, scope: i.scope });
        }
        let mut term = header.term.clone();
        term.map_uses(&mut |v| m.get(&v).copied().unwrap_or(v));
        f.blocks[dst].term = term;
        f.blocks[dst].term_loc = header.term_loc;
        f.blocks[dst].term_scope = header.term_scope;
    }
    // The variables the header described, described again where the body
    // and the exit start (both are now entered from two places).
    let mut last: Vec<(VarId, DbgVal, Loc, u32)> = Vec::new();
    for i in &header.insts {
        if let Op::DbgValue(var, val) = i.op {
            last.retain(|(v, ..)| *v != var);
            last.push((var, val, i.loc, i.scope));
        }
    }
    for (blk, map, ok) in [(t, &tp, true), (e, &ep, e_single)] {
        if !ok {
            continue;
        }
        let mut add = Vec::new();
        for &(var, val, loc, scope) in &last {
            let val = match val {
                DbgVal::Value(v) if hv.contains(&v) => match map.get(&v) {
                    Some(n) => DbgVal::Value(*n),
                    None => continue,
                },
                x => x,
            };
            add.push(Inst { res: None, op: Op::DbgValue(var, val), loc, scope });
        }
        f.blocks[blk.0 as usize].insts.splice(0..0, add);
    }
}
