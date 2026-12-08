//! Loop idioms: a rotated loop (one block branching to itself) that only
//! stores a loop-invariant byte through a pointer stepping by one becomes
//! `memset` (LDIR); one that only copies bytes between two such pointers
//! becomes `memcpy` (a forward LDIR, which is exactly the loop's byte by
//! byte copy, overlapping or not).
//!
//! Pointers: a block parameter advanced by `ptradd p, 1`, or `ptradd base,
//! i` with `i` a counter advanced by 1. Trip counts:
//!
//! * `while (n--)`: a counter `q` advanced by -1 while `q != 0` runs
//!   `q0 + 1` times; when the loop was entered after `n != 0` with
//!   `q0 = n - 1`, that is `n`; otherwise `q0` bytes plus a last one by
//!   hand (exact even for 65536).
//! * `for (i = i0; i < n; i++)`: `n - i0` times, when the loop is entered
//!   only after `i0 < n` (the rotated loop's guard), signed or unsigned;
//!   with constants also `<=`.
//!
//! Nothing computed in the loop may be used after it. The loop's
//! `dbg.value`s go; its variables are "undef" after the call (optimised
//! out); its first statement stays.

use std::collections::HashMap;

use crate::*;

pub fn run(f: &mut Function) -> bool {
    let mut any = false;
    for b in 0..f.blocks.len() {
        if let Some(plan) = analyse(f, BlockId(b as u32)) {
            apply(f, BlockId(b as u32), plan);
            any = true;
        }
    }
    any
}

#[derive(Debug)]
enum Ptr {
    /// Parameter `i` of the block, advanced by one.
    Param(usize),
    /// `ptradd base, counter`.
    Indexed(Value),
}

#[derive(Debug)]
enum Count {
    /// Exactly this value (defined before the loop).
    Exact(Value),
    /// A constant.
    Const(i64),
    /// `q0 + 1`: parameter `i` holds `q0`.
    PlusOne(usize),
    /// `n - i0`: (`n`, parameter index of `i`).
    Diff(Value, usize),
}

#[derive(Debug)]
struct Plan {
    dst: Ptr,
    /// `Ok(v)`: memset with `v`; `Err(src)`: memcpy from `src`.
    what: Result<Value, Ptr>,
    count: Count,
    /// The counter parameter (for `Indexed` pointers).
    counter: Option<usize>,
    exit: Target,
}

fn analyse(f: &Function, b: BlockId) -> Option<Plan> {
    let blk = f.block(b);
    let Term::CondBr(c, t1, t2) = &blk.term else { return None };
    let (back, exit, cont_on_true) = if t1.block == b && t2.block != b {
        (t1, t2, true)
    } else if t2.block == b && t1.block != b {
        (t2, t1, false)
    } else {
        return None;
    };
    // The block's own values.
    let mine: Vec<Value> = blk.params.iter().copied().chain(blk.insts.iter().filter_map(|i| i.res)).collect();
    if exit.args.iter().any(|a| mine.contains(a)) {
        return None;
    }
    for (bi, other) in f.blocks.iter().enumerate() {
        if bi == b.0 as usize {
            continue;
        }
        let uses = other.insts.iter().filter(|i| !i.op.is_debug()).flat_map(|i| i.op.uses()).chain(other.term.uses());
        if uses.into_iter().any(|u| mine.contains(&u)) {
            return None;
        }
    }
    let def: HashMap<Value, &Op> = blk.insts.iter().filter_map(|i| i.res.map(|r| (r, &i.op))).collect();
    // Loop-invariant: defined before the loop, or a constant or address
    // the rewritten block keeps.
    let outside = |v: Value| !mine.contains(&v) || matches!(def.get(&v), Some(Op::Const(_) | Op::Addr(..)));
    let konst = |v: Value| match def.get(&v) {
        Some(Op::Const(k)) => Some(*k),
        _ => f.const_of(v).filter(|_| outside(v)),
    };
    let pidx = |v: Value| blk.params.iter().position(|p| *p == v);
    // Every parameter: a pointer advanced by one, a counter (+1 or -1).
    let mut step: Vec<i64> = Vec::new();
    for (i, p) in blk.params.iter().enumerate() {
        let next = back.args[i];
        let s = match def.get(&next) {
            Some(Op::PtrAdd(x, k)) if x == p && konst(*k) == Some(1) => 1,
            Some(Op::Bin(BinOp::Add, x, k)) if x == p && f.ty(*p) == Ty::I16 => match konst(*k).map(|k| Ty::I16.signed(Ty::I16.wrap(k as u64))) {
                Some(1) => 1,
                Some(-1) => -1,
                _ => return None,
            },
            _ => return None,
        };
        step.push(s);
    }
    // The stores and loads.
    let mut store: Option<(Value, Value)> = None;
    let mut load: Option<(Value, Value)> = None;
    for i in &blk.insts {
        match &i.op {
            Op::Store(p, v, false) if f.ty(*v) == Ty::I8 && store.is_none() => store = Some((*p, *v)),
            Op::Load(p, false) if f.ty(i.res.unwrap()) == Ty::I8 && load.is_none() => load = Some((i.res.unwrap(), *p)),
            Op::Const(_) | Op::PtrAdd(..) | Op::Bin(BinOp::Add, ..) | Op::Cmp(..) | Op::DbgValue(..) | Op::Stmt | Op::Addr(..) => {}
            _ => return None,
        }
    }
    let (sp, sv) = store?;
    // Pointers.
    let ptr = |v: Value, counter: &mut Option<usize>| -> Option<Ptr> {
        if let Some(i) = pidx(v)
            && step[i] == 1
            && f.ty(v) == Ty::Ptr
        {
            return Some(Ptr::Param(i));
        }
        if let Some(Op::PtrAdd(base, idx)) = def.get(&v)
            && outside(*base)
            && let Some(i) = pidx(*idx)
            && step[i] == 1
            && f.ty(*idx) == Ty::I16
            && counter.is_none_or(|c| c == i)
        {
            *counter = Some(i);
            return Some(Ptr::Indexed(*base));
        }
        None
    };
    let mut counter = None;
    let dst = ptr(sp, &mut counter)?;
    let what = match load {
        None if outside(sv) => Ok(sv),
        Some((x, lp)) if x == sv => {
            // The loaded byte is only stored.
            let n_uses = blk.insts.iter().filter(|i| !i.op.is_debug()).flat_map(|i| i.op.uses()).chain(blk.term.uses()).filter(|u| *u == x).count();
            if n_uses != 1 {
                return None;
            }
            Err(ptr(lp, &mut counter)?)
        }
        _ => return None,
    };
    // The exit test.
    let Some(Op::Cmp(op, x, y)) = def.get(c) else { return None };
    let (op, x, y) = (*op, *x, *y);
    let preds: Vec<(usize, &Target)> = f
        .blocks
        .iter()
        .enumerate()
        .filter(|(bi, _)| *bi != b.0 as usize)
        .flat_map(|(bi, x)| x.term.targets().into_iter().filter(|t| t.block == b).map(move |t| (bi, t)))
        .collect();
    let [(pre, entry)] = preds.as_slice() else { return None };
    let pre_blk = &f.blocks[*pre];
    let count = match (cont_on_true, op) {
        // while (q != 0), q stepping -1, tested before the step.
        (true, CmpOp::Ne) if pidx(x).is_some_and(|i| step[i] == -1) && konst(y) == Some(0) => {
            let qi = pidx(x).unwrap();
            let q0 = entry.args[qi];
            // Entered after n != 0 with q0 = n - 1?
            let guarded = pre_blk.insts.iter().find(|i| i.res == Some(q0)).and_then(|i| match &i.op {
                Op::Bin(BinOp::Add, n, k) if f.const_of(*k).map(|k| Ty::I16.wrap(k as u64)) == Some(0xFFFF) => Some(*n),
                _ => None,
            });
            match (guarded, &pre_blk.term) {
                (Some(n), Term::CondBr(pc, pt, _)) if pt.block == b && is_cmp(pre_blk, *pc, CmpOp::Ne, n, 0) => Count::Exact(n),
                _ => Count::PlusOne(qi),
            }
        }
        // for (i = i0; i' < n; ...), i' = i + 1.
        (true, CmpOp::Ult | CmpOp::Slt | CmpOp::Ule) => {
            let Some(Op::Bin(BinOp::Add, iv, _)) = def.get(&x) else { return None };
            let ii = pidx(*iv)?;
            if step[ii] != 1 || back.args[ii] != x || !outside(y) {
                return None;
            }
            let i0 = entry.args[ii];
            match (f.const_of(i0), f.const_of(y)) {
                (Some(a), Some(n)) => {
                    let (a, n) = if op == CmpOp::Slt {
                        (Ty::I16.signed(Ty::I16.wrap(a as u64)), Ty::I16.signed(Ty::I16.wrap(n as u64)))
                    } else {
                        (Ty::I16.wrap(a as u64) as i64, Ty::I16.wrap(n as u64) as i64)
                    };
                    let n = if op == CmpOp::Ule { n + 1 } else { n };
                    if a >= n || n - a > 0xFFFF {
                        return None;
                    }
                    Count::Const(n - a)
                }
                _ if op != CmpOp::Ule => {
                    // The guard: i0 < n on the way in.
                    match &pre_blk.term {
                        Term::CondBr(pc, pt, _) if pt.block == b && is_cmp_vals(pre_blk, *pc, op, i0, y) => Count::Diff(y, ii),
                        // (`0 < n` unsigned is `n != 0` after simplify.)
                        Term::CondBr(pc, pt, _)
                            if pt.block == b && op == CmpOp::Ult && f.const_of(i0) == Some(0) && is_cmp_vals(pre_blk, *pc, CmpOp::Ne, y, i0) =>
                        {
                            Count::Diff(y, ii)
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    // The counter of indexed pointers starts where the count says.
    Some(Plan { dst, what, count, counter, exit: exit.clone() })
}

fn is_cmp(b: &Block, c: Value, op: CmpOp, x: Value, k: i64) -> bool {
    b.insts.iter().any(|i| {
        i.res == Some(c) && matches!(&i.op, Op::Cmp(o, a, y) if *o == op && *a == x && b.insts.iter().any(|j| j.res == Some(*y) && j.op == Op::Const(k)))
    })
}

fn is_cmp_vals(b: &Block, c: Value, op: CmpOp, x: Value, y: Value) -> bool {
    b.insts.iter().any(|i| i.res == Some(c) && i.op == Op::Cmp(op, x, y))
}

fn apply(f: &mut Function, b: BlockId, plan: Plan) {
    let bi = b.0 as usize;
    let params = f.blocks[bi].params.clone();
    let old = std::mem::take(&mut f.blocks[bi].insts);
    let (loc, scope) = old.iter().find(|i| !i.op.is_debug()).map(|i| (i.loc, i.scope)).unwrap_or((f.blocks[bi].term_loc, f.blocks[bi].term_scope));
    let mut insts: Vec<Inst> = Vec::new();
    // The first statement marker stays (a breakpoint on the loop), and
    // the constants and addresses (unused ones go later).
    if let Some(s) = old.iter().find(|i| i.op == Op::Stmt) {
        insts.push(s.clone());
    }
    insts.extend(old.iter().filter(|i| matches!(i.op, Op::Const(_) | Op::Addr(..))).cloned());
    let mut vars: Vec<VarId> = Vec::new();
    for i in &old {
        if let Op::DbgValue(v, _) = i.op
            && !vars.contains(&v)
        {
            vars.push(v);
        }
    }
    let mut mk = |f: &mut Function, insts: &mut Vec<Inst>, t: Ty, op: Op| {
        let v = f.new_value(t);
        insts.push(Inst { res: Some(v), op, loc, scope });
        v
    };
    let ptr = |f: &mut Function, insts: &mut Vec<Inst>, p: &Ptr, mk: &mut MakeValue| -> Value {
        match p {
            Ptr::Param(i) => params[*i],
            Ptr::Indexed(base) => mk(f, insts, Ty::Ptr, Op::PtrAdd(*base, params[plan.counter.unwrap()])),
        }
    };
    let d = ptr(f, &mut insts, &plan.dst, &mut mk);
    let s = match &plan.what {
        Ok(v) => *v,
        Err(sp) => ptr(f, &mut insts, sp, &mut mk),
    };
    let n = match plan.count {
        Count::Exact(n) => n,
        Count::Const(k) => mk(f, &mut insts, Ty::I16, Op::Const(k)),
        Count::PlusOne(i) => params[i],
        Count::Diff(n, i) => mk(f, &mut insts, Ty::I16, Op::Bin(BinOp::Sub, n, params[i])),
    };
    let intr = if plan.what.is_ok() { Intr::MemSet } else { Intr::MemCpy };
    insts.push(Inst { res: None, op: Op::Intrinsic(intr, vec![d, s, n]), loc, scope });
    if matches!(plan.count, Count::PlusOne(_)) {
        // The last byte by hand: q0 + 1 bytes in all.
        let dl = mk(f, &mut insts, Ty::Ptr, Op::PtrAdd(d, n));
        let byte = match &plan.what {
            Ok(v) => *v,
            Err(_) => {
                let sl = mk(f, &mut insts, Ty::Ptr, Op::PtrAdd(s, n));
                mk(f, &mut insts, Ty::I8, Op::Load(sl, false))
            }
        };
        insts.push(Inst { res: None, op: Op::Store(dl, byte, false), loc, scope });
    }
    for v in vars {
        insts.push(Inst { res: None, op: Op::DbgValue(v, DbgVal::Undef), loc, scope });
    }
    f.blocks[bi].insts = insts;
    f.blocks[bi].term = Term::Br(plan.exit);
}

/// Appends an instruction defining a new value.
type MakeValue<'a> = dyn FnMut(&mut Function, &mut Vec<Inst>, Ty, Op) -> Value + 'a;
