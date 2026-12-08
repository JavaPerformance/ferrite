//! Sinking within a statement: a pure computation moves down to just
//! before its first use in its statement, or to the statement's end when
//! only later statements use it. Its `dbg.value`s move with it, so a
//! variable's binding changes no later than the end of the statement that
//! changes it (statement starts see the same values as before).
//!
//! A value computed late holds a register for less time: in `*p = *g++`
//! the load through `g` comes before `g + 1`, which the backend can then
//! compute in place. A value only moves while its operands stay live
//! anyway (used later or live out of the block; one operand that dies may
//! come along when the result is as wide), so no register is held longer,
//! except a comparison feeding the block's branch, which moves to the
//! branch (the flags are tested directly). Nothing moves between that
//! comparison and the branch, past a call (that would make the operands
//! live across it instead of the result), inline assembler, or a
//! `dbg.value` of a variable the moved value is bound to.

use crate::*;

/// Returns true if anything moved.
pub fn run(f: &mut Function) -> bool {
    let live_out = live_out(f);
    let remat: Vec<bool> = {
        let mut v = vec![false; f.vtypes.len()];
        for b in &f.blocks {
            for i in &b.insts {
                if let Some(r) = i.res
                    && matches!(i.op, Op::Const(_) | Op::Addr(..) | Op::SlotAddr(_))
                {
                    v[r.0 as usize] = true;
                }
            }
        }
        v
    };
    let mut changed = false;
    let vt = f.vtypes.clone();
    for (bi, b) in f.blocks.iter_mut().enumerate() {
        changed |= sink_block(b, &live_out[bi], &remat, &vt);
    }
    changed
}

/// Values live out of each block (used by a successor or later).
pub(crate) fn live_out(f: &Function) -> Vec<Vec<bool>> {
    let n = f.vtypes.len();
    let nb = f.blocks.len();
    // Per block: values used before being defined (params count as
    // defined), and defined.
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
    let mut live_in = used.clone();
    let mut out = vec![vec![false; n]; nb];
    loop {
        let mut changed = false;
        for bi in (0..nb).rev() {
            let mut o = vec![false; n];
            for s in f.blocks[bi].term.successors() {
                for (k, x) in live_in[s.0 as usize].iter().enumerate() {
                    o[k] |= *x;
                }
            }
            let inn: Vec<bool> = (0..n).map(|k| used[bi][k] || (o[k] && !def[bi][k])).collect();
            if inn != live_in[bi] || o != out[bi] {
                changed = true;
                live_in[bi] = inn;
                out[bi] = o;
            }
        }
        if !changed {
            break;
        }
    }
    out
}

fn movable(op: &Op) -> bool {
    matches!(op, Op::Bin(..) | Op::Un(..) | Op::Cmp(..) | Op::Cast(..) | Op::PtrAdd(..) | Op::Select(..))
}

fn ty_bytes(vt: &[Ty], v: Value) -> u16 {
    vt[v.0 as usize].bytes()
}

fn sink_block(b: &mut Block, live_out: &[bool], remat: &[bool], vt: &[Ty]) -> bool {
    let mut changed = false;
    // From the last instruction up, so a value sinks below the values it
    // feeds before they are considered.
    let mut i = b.insts.len();
    while i > 0 {
        i -= 1;
        let Some(r) = b.insts[i].res else { continue };
        if !movable(&b.insts[i].op) {
            continue;
        }
        // How far the operands stay live anyway: past their last use in
        // the block, or to the end when they are live out.
        let term_uses = b.term.uses();
        // A comparison moves to its branch whatever its operands cost: the
        // branch then tests the flags instead of a 0/1 byte. Otherwise the
        // operands that die here would live longer: one of them may, when
        // the result is at least as wide (a register is freed as soon as
        // one is taken), two may not.
        let to_branch = matches!(b.insts[i].op, Op::Cmp(..)) && matches!(&b.term, Term::CondBr(c, ..) if *c == r);
        let dying: Vec<(Value, usize)> = b.insts[i]
            .op
            .uses()
            .into_iter()
            .filter(|o| !remat[o.0 as usize] && !live_out[o.0 as usize] && !term_uses.contains(o))
            .map(|o| {
                let last = (i + 1..b.insts.len())
                    .rev()
                    .find(|&k| !b.insts[k].op.is_debug() && b.insts[k].op.uses().contains(&o));
                (o, last.map_or(i + 1, |k| k + 1))
            })
            .collect();
        let mut limit = usize::MAX;
        if !to_branch {
            let mut ext: Vec<(Value, usize)> = dying.clone();
            ext.sort_by_key(|x| x.1);
            // The first operand to die may be carried along; the others
            // bound the move.
            let free = ext.first().is_some_and(|&(o, _)| ty_bytes(vt, r) >= ty_bytes(vt, o)) as usize;
            if let Some(&(_, at)) = ext.get(free) {
                limit = at;
            }
            if free == 0
                && let Some(&(_, at)) = ext.first()
            {
                limit = limit.min(at);
            }
        }
        // The statement's end and the first use within it.
        let mut vars: Vec<VarId> = Vec::new();
        let mut attached: Vec<usize> = Vec::new();
        let mut to = i + 1;
        let mut k = i + 1;
        while k < b.insts.len() {
            let inst = &b.insts[k];
            match &inst.op {
                Op::Stmt | Op::Call(..) | Op::Intrinsic(..) | Op::Asm(_) => break,
                Op::DbgValue(var, DbgVal::Value(v)) if *v == r => {
                    vars.push(*var);
                    attached.push(k);
                }
                Op::DbgValue(var, _) | Op::DbgDeclare(var, _) if vars.contains(var) => break,
                op if op.uses().contains(&r) => break,
                op if !op.is_debug() => {
                    if k + 1 > limit {
                        break;
                    }
                    to = k + 1
                }
                _ => {}
            }
            k += 1;
        }
        // Nothing goes between the branch's comparison and the branch.
        if let Term::CondBr(c, ..) = &b.term
            && let Some(at) = b.insts.iter().position(|x| x.res == Some(*c))
            && at > i
        {
            to = to.min(at);
        }
        // `to`: after the last non-debug instruction the value may pass.
        if to <= i + 1 || b.insts[i + 1..to].iter().all(|x| x.op.is_debug()) {
            continue;
        }
        let mut moved = vec![b.insts[i].clone()];
        for &a in &attached {
            if a < to {
                moved.push(b.insts[a].clone());
            }
        }
        let keep: Vec<usize> = attached.iter().copied().filter(|&a| a < to).collect();
        let mut rest: Vec<Inst> = Vec::with_capacity(b.insts.len());
        let mut at = None;
        for (k, inst) in b.insts.drain(..).enumerate() {
            if k == i || keep.contains(&k) {
                continue;
            }
            rest.push(inst);
            if k + 1 == to {
                at = Some(rest.len());
            }
        }
        let at = at.unwrap_or(rest.len());
        rest.splice(at..at, moved);
        b.insts = rest;
        changed = true;
    }
    changed
}
