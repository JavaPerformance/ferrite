//! Pointer induction variables (M7.1, `zxc --next`; DESIGN.md section 6,
//! loops): in a loop counted by `i` (a header parameter that starts at a
//! constant and steps by a constant), an element address `base + i * C`
//! (`ptradd base, mul (zext i), C`, a struct array walked by index) is
//! carried as a pointer of its own that steps by `step * C`; the multiply
//! and the addition leave the loop. `i` stays for the loop's test and
//! any other use.
//!
//! The pointer equals `base + zext(i) * C` at every header entry. For a
//! 16-bit `i` that holds by modular arithmetic. For a byte `i` zero-
//! extended it needs `i` never to wrap: the loop goes back only while
//! `i + step < K` (or `!= K`) for a constant K with `start < K` and
//! `K + step <= 256` (so every `i` in the loop is below K and the
//! increment cannot carry). `base` must be an address constant or a
//! value defined before the loop (it dominates the preheader).

use std::collections::HashMap;

use crate::passes::loops::Loops;
use crate::{BinOp, BlockId, CastOp, CmpOp, Function, Inst, Op, Term, Ty, Value};

/// Where each value is defined: (block, index of its instruction;
/// `usize::MAX` for a block parameter).
fn defs(f: &Function) -> Vec<Option<(BlockId, usize)>> {
    let mut d = vec![None; f.vtypes.len()];
    for (b, bl) in f.blocks.iter().enumerate() {
        for &p in &bl.params {
            d[p.0 as usize] = Some((BlockId(b as u32), usize::MAX));
        }
        for (i, inst) in bl.insts.iter().enumerate() {
            if let Some(r) = inst.res {
                d[r.0 as usize] = Some((BlockId(b as u32), i));
            }
        }
    }
    d
}

fn op_of<'a>(f: &'a Function, d: &[Option<(BlockId, usize)>], v: Value) -> Option<&'a Op> {
    match d[v.0 as usize] {
        Some((b, i)) if i != usize::MAX => Some(&f.block(b).insts[i].op),
        _ => None,
    }
}

fn konst(f: &Function, d: &[Option<(BlockId, usize)>], v: Value) -> Option<i64> {
    match op_of(f, d, v) {
        Some(Op::Const(c)) => Some(*c),
        _ => None,
    }
}

/// The base of a candidate: an address constant (copied to the
/// preheader) or a value already defined there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Base {
    Addr(String, i32),
    Val(Value),
}

/// Run on every loop; true if anything changed.
pub fn run(f: &mut Function) -> bool {
    let mut changed = false;
    // One loop at a time (the analysis is rebuilt after each change).
    for _ in 0..32 {
        if !once(f) {
            break;
        }
        changed = true;
    }
    changed
}

fn once(f: &mut Function) -> bool {
    let loops = Loops::new(f);
    let preds = f.predecessors();
    let d = defs(f);
    for l in loops.loops.iter().rev() {
        let h = l.header;
        if l.latches.len() != 1 {
            continue;
        }
        let latch = l.latches[0];
        // A call in the loop: the pointer would live in memory across it
        // (measured: Saltglass's move_enemies, 3 machines, calls in the
        // body, 2% slower with it).
        if l.blocks.iter().any(|&b| f.block(b).insts.iter().any(|i| matches!(i.op, Op::Call(..)))) {
            continue;
        }
        let outside: Vec<BlockId> = preds[h.0 as usize].iter().copied().filter(|p| !l.contains(*p)).collect();
        if outside.len() != 1 {
            continue;
        }
        let pre = outside[0];
        // Each edge into the header exactly once.
        let once_to = |b: BlockId| f.block(b).term.targets().iter().filter(|t| t.block == h).count() == 1;
        if !once_to(pre) || !once_to(latch) || pre == latch {
            continue;
        }
        let pre_t = f.block(pre).term.targets().into_iter().find(|t| t.block == h).unwrap().clone();
        let (cond, back_true, latch_t) = match &f.block(latch).term {
            Term::CondBr(c, a, _) if a.block == h => (Some(*c), true, a.clone()),
            Term::CondBr(c, _, b) if b.block == h => (Some(*c), false, b.clone()),
            Term::Br(t) => (None, true, t.clone()),
            _ => continue,
        };
        let params = f.block(h).params.clone();
        for (k, &iv) in params.iter().enumerate() {
            let ty = f.ty(iv);
            if ty != Ty::I8 && ty != Ty::I16 {
                continue;
            }
            let Some(c0) = konst(f, &d, pre_t.args[k]) else { continue };
            let next = latch_t.args[k];
            let step = match op_of(f, &d, next) {
                Some(Op::Bin(BinOp::Add, a, b)) if *a == iv => konst(f, &d, *b),
                Some(Op::Bin(BinOp::Add, a, b)) if *b == iv => konst(f, &d, *a),
                _ => None,
            };
            let Some(step) = step else { continue };
            let bits = if ty == Ty::I8 { 8 } else { 16 };
            let step = step & ((1 << bits) - 1);
            let c0 = c0 & ((1 << bits) - 1);
            if step == 0 {
                continue;
            }
            // A byte counter: it must not wrap (see the module comment).
            let bounded = ty == Ty::I16 || {
                let k = cond.and_then(|c| match op_of(f, &d, c) {
                    Some(Op::Cmp(CmpOp::Ult, a, b)) if *a == next && back_true => konst(f, &d, *b),
                    Some(Op::Cmp(CmpOp::Ne, a, b)) if *a == next && back_true && step == 1 => konst(f, &d, *b),
                    Some(Op::Cmp(CmpOp::Uge, a, b)) if *a == next && !back_true => konst(f, &d, *b),
                    Some(Op::Cmp(CmpOp::Eq, a, b)) if *a == next && !back_true && step == 1 => konst(f, &d, *b),
                    _ => None,
                });
                k.is_some_and(|k| {
                    let k = k & 0xFF;
                    k > 0 && c0 < k && k + step <= 256
                })
            };
            if !bounded {
                continue;
            }
            // Candidates in the loop: ptradd base, (mul|shl) (zext iv), C;
            // ptradd base, zext iv (C = 1). For a 16-bit iv, iv itself.
            let index_of = |v: Value| -> bool {
                if ty == Ty::I16 {
                    v == iv
                } else {
                    matches!(op_of(f, &d, v), Some(Op::Cast(CastOp::Zext, x)) if *x == iv)
                }
            };
            let mut groups: HashMap<(Base, i64), Vec<Value>> = HashMap::new();
            let mut order: Vec<(Base, i64)> = Vec::new();
            for &b in &l.blocks {
                for inst in &f.block(b).insts {
                    let (Some(r), Op::PtrAdd(base, off)) = (inst.res, &inst.op) else { continue };
                    let scale = match op_of(f, &d, *off) {
                        Some(Op::Bin(BinOp::Mul, x, c)) if index_of(*x) => konst(f, &d, *c),
                        Some(Op::Bin(BinOp::Mul, c, x)) if index_of(*x) => konst(f, &d, *c),
                        Some(Op::Bin(BinOp::Shl, x, c)) if index_of(*x) => konst(f, &d, *c).filter(|s| (0..16).contains(s)).map(|s| 1 << s),
                        _ if index_of(*off) => Some(1),
                        _ => None,
                    };
                    let Some(scale) = scale else { continue };
                    let scale = scale & 0xFFFF;
                    // Byte arrays (scale 1, 2): the index's own add is as
                    // cheap as the pointer's; not worth a register pair.
                    if scale < 3 {
                        continue;
                    }
                    let bkey = match op_of(f, &d, *base) {
                        Some(Op::Addr(s, o)) => Base::Addr(s.clone(), *o),
                        _ => match d[base.0 as usize] {
                            Some((db, _)) if !l.contains(db) && loops.dominates(db, pre) => Base::Val(*base),
                            _ => continue,
                        },
                    };
                    let key = (bkey, scale);
                    if !groups.contains_key(&key) {
                        order.push(key.clone());
                    }
                    groups.entry(key).or_default().push(r);
                }
            }
            if order.is_empty() {
                continue;
            }
            for key in order {
                let uses = groups.remove(&key).unwrap();
                let (base, scale) = key;
                let pv = f.new_value(Ty::Ptr);
                f.block_mut(h).params.push(pv);
                // Preheader: base + c0 * scale.
                let loc = f.block(pre).term_loc;
                let scope = f.block(pre).term_scope;
                let mut ins = Vec::new();
                let b0 = match &base {
                    Base::Addr(s, o) => {
                        let v = f.new_value(Ty::Ptr);
                        ins.push(Inst { res: Some(v), op: Op::Addr(s.clone(), *o), loc, scope });
                        v
                    }
                    Base::Val(v) => *v,
                };
                let c = f.new_value(Ty::I16);
                ins.push(Inst { res: Some(c), op: Op::Const((c0 * scale) & 0xFFFF), loc, scope });
                let p0 = f.new_value(Ty::Ptr);
                ins.push(Inst { res: Some(p0), op: Op::PtrAdd(b0, c), loc, scope });
                f.block_mut(pre).insts.extend(ins);
                add_arg(f, pre, h, p0);
                // Latch: pv + step * scale.
                let loc = f.block(latch).term_loc;
                let scope = f.block(latch).term_scope;
                let s = f.new_value(Ty::I16);
                let pn = f.new_value(Ty::Ptr);
                let bl = f.block_mut(latch);
                bl.insts.push(Inst { res: Some(s), op: Op::Const((step * scale) & 0xFFFF), loc, scope });
                bl.insts.push(Inst { res: Some(pn), op: Op::PtrAdd(pv, s), loc, scope });
                add_arg(f, latch, h, pn);
                // Every element address is the pointer.
                for u in uses {
                    replace(f, u, pv);
                }
            }
            return true;
        }
    }
    false
}

/// Append `v` to the arguments of `from`'s edge to `to`.
fn add_arg(f: &mut Function, from: BlockId, to: BlockId, v: Value) {
    let t = &mut f.block_mut(from).term;
    match t {
        Term::Br(x) => x.args.push(v),
        Term::CondBr(_, a, b) => {
            if a.block == to {
                a.args.push(v);
            } else {
                b.args.push(v);
            }
        }
        Term::Switch(_, cases, def) => {
            for (_, x) in cases.iter_mut() {
                if x.block == to {
                    x.args.push(v);
                }
            }
            if def.block == to {
                def.args.push(v);
            }
        }
        _ => {}
    }
}

/// Uses of `old` read `new`; `old`'s definition becomes a dead constant
/// (simplify drops it; the next round does not find it again).
fn replace(f: &mut Function, old: Value, new: Value) {
    for bl in &mut f.blocks {
        for inst in &mut bl.insts {
            inst.op.map_uses(&mut |v| if v == old { new } else { v });
            if inst.res == Some(old) {
                inst.op = Op::Const(0);
            }
        }
        bl.term.map_uses(&mut |v| if v == old { new } else { v });
    }
}
