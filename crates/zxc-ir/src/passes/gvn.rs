//! Value numbering and memory forwarding:
//!
//! * constant chains reassociated: `(x + 4) - 5` is `x - 1`, `(p + 2) + 3`
//!   is `p + 5` (when the inner sum has no other use);
//! * conditions as branches: `(a:i1 as byte) & (b:i1 as byte) != 0` is
//!   `a & b`, and a branch on `a & b` (`a | b`) tests `a` and then, in a
//!   block of its own, `b` (the comparison computing `b` moves there), so
//!   neither is turned into a 0/1 byte (BASIC's `IF x >= 0 AND x < 9`);
//! * common subexpressions: a pure computation done again in a block its
//!   first one dominates uses the first result (constants and addresses
//!   compare by content);
//! * loads of a value just stored or loaded (in a block, or carried into
//!   a block with a single predecessor) use that value, unless a store
//!   that may overlap, a call, an intrinsic or inline assembler comes in
//!   between. Volatile accesses and absolute addresses (hardware, system
//!   variables) are never forwarded.
//!
//! A replaced value is equal to its replacement wherever the replacement
//! is used, so `dbg.value`s simply follow.

use std::collections::HashMap;

use crate::passes::cfg::Dom;
use crate::*;

/// Returns true if anything changed. `sizes`: bytes of every global by IR
/// name (an address outside a known global may alias anything).
pub fn run(f: &mut Function, sizes: &HashMap<String, u16>) -> bool {
    let mut changed = false;
    changed |= reassociate(f);
    changed |= bools(f);
    changed |= split_branches(f);
    changed |= cse(f);
    changed |= forward(f, sizes);
    changed
}

fn defs(f: &Function) -> HashMap<Value, Op> {
    let mut m = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(r) = i.res {
                m.insert(r, i.op.clone());
            }
        }
    }
    m
}

fn konst(d: &HashMap<Value, Op>, v: Value) -> Option<i64> {
    match d.get(&v) {
        Some(Op::Const(c)) => Some(*c),
        _ => None,
    }
}

/// Insert instructions before given positions: `(block, index, inst)`.
fn insert_all(f: &mut Function, mut ins: Vec<(usize, usize, Inst)>) {
    ins.sort_by_key(|x| (x.0, std::cmp::Reverse(x.1)));
    for (b, i, inst) in ins {
        f.blocks[b].insts.insert(i, inst);
    }
}

fn reassociate(f: &mut Function) -> bool {
    let d = defs(f);
    // Only through a value used once: otherwise both stay live, and a
    // chain (`p + 1`, `p + 2`, ... after unrolling) is cheaper step by step.
    let uses = f.use_counts(false);
    let mut ins = Vec::new();
    let mut repl: HashMap<Value, Value> = HashMap::new();
    let mut new_ops: Vec<(usize, usize, Op)> = Vec::new();
    let mut tys = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            let Some(r) = inst.res else { continue };
            // x + k as (x, k) with k signed by the operation.
            let split = |op: &Op| -> Option<(Value, i64, bool)> {
                match op {
                    Op::Bin(BinOp::Add, a, c) => {
                        konst(&d, *c).map(|k| (*a, k, false)).or_else(|| konst(&d, *a).map(|k| (*c, k, false)))
                    }
                    Op::Bin(BinOp::Sub, a, c) => konst(&d, *c).map(|k| (*a, k.wrapping_neg(), false)),
                    Op::PtrAdd(p, c) => konst(&d, *c).map(|k| (*p, Ty::I16.signed(k as u64), true)),
                    _ => None,
                }
            };
            let Some((a, k2, ptr)) = split(&inst.op) else { continue };
            let Some(inner) = d.get(&a).filter(|_| uses[a.0 as usize] == 1) else { continue };
            let Some((x, k1, iptr)) = split(inner) else { continue };
            if ptr != iptr || konst(&d, x).is_some() {
                continue;
            }
            let t = if ptr { Ty::I16 } else { f.ty(r) };
            let k = t.wrap(k1.wrapping_add(k2) as u64);
            if k == 0 {
                repl.insert(r, x);
                continue;
            }
            let cv = Value(f.vtypes.len() as u32 + ins.len() as u32);
            tys.push(t);
            ins.push((bi, ii, Inst { res: Some(cv), op: Op::Const(t.signed(k)), loc: inst.loc, scope: inst.scope }));
            new_ops.push((bi, ii, if ptr { Op::PtrAdd(x, cv) } else { Op::Bin(BinOp::Add, x, cv) }));
        }
    }
    let changed = !ins.is_empty() || !repl.is_empty();
    for t in tys {
        f.new_value(t);
    }
    for (b, i, op) in new_ops {
        f.blocks[b].insts[i].op = op;
    }
    insert_all(f, ins);
    if !repl.is_empty() {
        let resolve = |mut v: Value| {
            while let Some(&r) = repl.get(&v) {
                v = r;
            }
            v
        };
        f.replace_uses(&resolve);
    }
    changed
}

/// The `i1` a byte or word is an extension of.
fn ext_of_bool(f: &Function, d: &HashMap<Value, Op>, v: Value) -> Option<Value> {
    match d.get(&v) {
        Some(Op::Cast(CastOp::Zext | CastOp::Sext, b)) if f.ty(*b) == Ty::I1 => Some(*b),
        _ => None,
    }
}

fn bools(f: &mut Function) -> bool {
    let d = defs(f);
    let mut repl: HashMap<Value, Value> = HashMap::new();
    let mut ins = Vec::new();
    let mut new_ops: Vec<(usize, usize, Op)> = Vec::new();
    let mut fresh = f.vtypes.len() as u32;
    let mut new_tys = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            let Some(r) = inst.res else { continue };
            match &inst.op {
                // (bool as int) != 0 is the bool; == 0 its inverse.
                Op::Cmp(op @ (CmpOp::Ne | CmpOp::Eq), a, z) if konst(&d, *z) == Some(0) => {
                    let Some(x) = ext_of_bool(f, &d, *a) else { continue };
                    if *op == CmpOp::Ne {
                        repl.insert(r, x);
                    } else if let Some(Op::Cmp(o, p, q)) = d.get(&x) {
                        new_ops.push((bi, ii, Op::Cmp(o.inverse(), *p, *q)));
                    }
                }
                // (a as int) & (b as int) is (a & b) as int.
                Op::Bin(o @ (BinOp::And | BinOp::Or | BinOp::Xor), a, c) => {
                    let (Some(x), Some(y)) = (ext_of_bool(f, &d, *a), ext_of_bool(f, &d, *c)) else { continue };
                    // Both the same extension (the result is then that
                    // extension of the `i1` operation).
                    let same = std::mem::discriminant(&d[a]) == std::mem::discriminant(&d[c]);
                    if !same {
                        continue;
                    }
                    let kind = match &d[a] {
                        Op::Cast(k, _) => *k,
                        _ => unreachable!(),
                    };
                    let nv = Value(fresh);
                    fresh += 1;
                    new_tys.push(Ty::I1);
                    ins.push((bi, ii, Inst { res: Some(nv), op: Op::Bin(*o, x, y), loc: inst.loc, scope: inst.scope }));
                    new_ops.push((bi, ii, Op::Cast(kind, nv)));
                }
                _ => {}
            }
        }
    }
    let changed = !repl.is_empty() || !new_ops.is_empty();
    for t in new_tys {
        f.new_value(t);
    }
    for (b, i, op) in new_ops {
        f.blocks[b].insts[i].op = op;
    }
    insert_all(f, ins);
    if !repl.is_empty() {
        let resolve = |mut v: Value| {
            while let Some(&r) = repl.get(&v) {
                v = r;
            }
            v
        };
        f.replace_uses(&resolve);
    }
    changed
}

fn split_branches(f: &mut Function) -> bool {
    let mut changed = false;
    let mut bi = 0;
    while bi < f.blocks.len() {
        let Term::CondBr(c, t, e) = f.blocks[bi].term.clone() else {
            bi += 1;
            continue;
        };
        let Some(ci) = f.blocks[bi].insts.iter().position(|i| i.res == Some(c)) else {
            bi += 1;
            continue;
        };
        let Op::Bin(op @ (BinOp::And | BinOp::Or), a, b) = f.blocks[bi].insts[ci].op else {
            bi += 1;
            continue;
        };
        if t.block == e.block || f.ty(c) != Ty::I1 {
            bi += 1;
            continue;
        }
        // What computes `b` and nothing else moves to the new block.
        let uses = f.use_counts(true);
        let block = &f.blocks[bi];
        let mut mv = vec![false; block.insts.len()];
        let mut work = vec![b];
        let only_here =
            |v: Value, block: &Block| -> bool { uses[v.0 as usize] == 1 && !block.term.uses().contains(&v) };
        if uses[c.0 as usize] == 1 {
            while let Some(v) = work.pop() {
                let Some(k) = block.insts.iter().position(|i| i.res == Some(v)) else { continue };
                let op = &block.insts[k].op;
                let pure = matches!(
                    op,
                    Op::Bin(..) | Op::Un(..) | Op::Cmp(..) | Op::Cast(..) | Op::Select(..) | Op::PtrAdd(..)
                );
                if mv[k] || !pure || !only_here(v, block) {
                    continue;
                }
                mv[k] = true;
                work.extend(op.uses());
            }
        }
        let nb = f.add_block();
        let old = std::mem::take(&mut f.blocks[bi].insts);
        let mut keep = Vec::new();
        let mut moved = Vec::new();
        for (k, i) in old.into_iter().enumerate() {
            if mv[k] {
                moved.push(i);
            } else {
                keep.push(i);
            }
        }
        let loc = f.blocks[bi].term_loc;
        let scope = f.blocks[bi].term_scope;
        f.blocks[bi].insts = keep;
        f.blocks[bi].term = match op {
            BinOp::And => Term::CondBr(a, Target::new(nb, vec![]), e.clone()),
            _ => Term::CondBr(a, t.clone(), Target::new(nb, vec![])),
        };
        let n = f.block_mut(nb);
        n.insts = moved;
        n.term = Term::CondBr(b, t, e);
        n.term_loc = loc;
        n.term_scope = scope;
        changed = true;
        // The same block again: `a` may itself be a conjunction.
    }
    changed
}

/// An operand as a value-numbering key: constants and addresses by
/// content.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum K {
    V(u32),
    C(Ty, i64),
    A(String, i32),
}

type Key = (String, Ty, Vec<K>);

/// A table entry a block added, and what it hid.
type Undo = (Key, Option<(Value, BlockId)>);

/// The structural key of a pure computation, operands through `key`.
fn op_key(f: &Function, r: Value, op: &Op, key: &dyn Fn(Value) -> K) -> Option<Key> {
    let (name, mut ks) = match op {
        Op::Bin(o, a, c) => (format!("b{}", o.name()), vec![key(*a), key(*c)]),
        Op::Un(o, a) => (format!("u{o:?}"), vec![key(*a)]),
        Op::Cmp(o, a, c) => (format!("c{}", o.name()), vec![key(*a), key(*c)]),
        Op::Cast(o, a) => (format!("x{}", o.name()), vec![key(*a)]),
        Op::PtrAdd(a, c) => ("p".to_string(), vec![key(*a), key(*c)]),
        Op::Select(c, a, e) => ("s".to_string(), vec![key(*c), key(*a), key(*e)]),
        _ => return None,
    };
    if let Op::Bin(o, ..) = op
        && o.commutative()
    {
        ks.sort();
    }
    Some((name, f.ty(r), ks))
}

/// Worth keeping live from one block to another rather than computing
/// again: a runtime call or a shift loop.
fn expensive(d: &HashMap<Value, Op>, op: &Op) -> bool {
    match op {
        Op::Bin(BinOp::Mul | BinOp::UDiv | BinOp::SDiv | BinOp::URem | BinOp::SRem, ..) => true,
        Op::Bin(BinOp::Shl | BinOp::LShr | BinOp::AShr, _, c) => konst(d, *c).is_none(),
        _ => false,
    }
}

/// Costly enough to share even when its operands were computed again
/// (equal values, not the same ones: a zero-extension done in each
/// block): a multiplication by a variable or by 16 or more, a division,
/// a variable shift, a 16-bit shift left by 4 or more (`i * 32`, a table
/// of records), and an element's address from such an index. Keeping
/// the result live (a spill and a reload, 32 T at worst) beats four or
/// more `add hl,hl` and their set-up.
fn costly(f: &Function, d: &HashMap<Value, Op>, r: Value, op: &Op) -> bool {
    match op {
        Op::Bin(BinOp::Mul, _, c) => konst(d, *c).is_none_or(|n| n.unsigned_abs() >= 16),
        Op::Bin(BinOp::UDiv | BinOp::SDiv | BinOp::URem | BinOp::SRem, ..) => true,
        Op::Bin(BinOp::Shl, _, c) => konst(d, *c).is_none_or(|n| n >= 4 && f.ty(r).bytes() == 2),
        Op::Bin(BinOp::LShr | BinOp::AShr, _, c) => konst(d, *c).is_none(),
        Op::PtrAdd(_, x) => d.get(x).is_some_and(|op| !matches!(op, Op::PtrAdd(..)) && costly(f, d, *x, op)),
        _ => false,
    }
}

fn operand_key(d: &HashMap<Value, Op>, f: &Function, v: Value) -> K {
    match d.get(&v) {
        Some(Op::Const(c)) => K::C(f.ty(v), *c),
        Some(Op::Addr(n, o)) => K::A(n.clone(), *o),
        _ => K::V(v.0),
    }
}

fn cse(f: &mut Function) -> bool {
    let d = defs(f);
    // Structural numbers: an expensive computation matches an earlier one
    // whose operands are equal values, even when those were computed
    // again (a zero-extension done in each block).
    let vn = numbers(f, &d);
    let dom = Dom::new(f);
    let children = dom.children();
    let mut repl: HashMap<Value, Value> = HashMap::new();
    let mut table: HashMap<Key, (Value, BlockId)> = HashMap::new();
    // Depth-first over the dominator tree with a scoped table. A cheap
    // computation is shared within its block only (keeping it live into
    // other blocks costs a register or a spill).
    let mut stack: Vec<(BlockId, bool)> = vec![(BlockId(0), false)];
    let mut undo: Vec<Vec<Undo>> = Vec::new();
    while let Some((b, done)) = stack.pop() {
        if done {
            for (k, prev) in undo.pop().unwrap().into_iter().rev() {
                match prev {
                    Some(p) => table.insert(k, p),
                    None => table.remove(&k),
                };
            }
            continue;
        }
        let mut added = Vec::new();
        for inst in &f.blocks[b.0 as usize].insts {
            let Some(r) = inst.res else { continue };
            let resolve = |mut v: Value| {
                while let Some(&x) = repl.get(&v) {
                    v = x;
                }
                v
            };
            let Some(k) = op_key(f, r, &inst.op, &|v| operand_key(&d, f, resolve(v))) else { continue };
            match table.get(&k) {
                Some(&(v, vb)) if vb == b || expensive(&d, &inst.op) => {
                    repl.insert(r, v);
                    continue;
                }
                prev => {
                    let prev = prev.copied();
                    table.insert(k.clone(), (r, b));
                    added.push((k, prev));
                }
            }
            if costly(f, &d, r, &inst.op) {
                let vk = |v: Value| match operand_key(&d, f, resolve(v)) {
                    K::V(x) => K::V(vn[x as usize].0),
                    k => k,
                };
                let Some(k2) = op_key(f, r, &inst.op, &vk) else { continue };
                // (Keys of structural numbers, apart from the others.)
                let k2 = (format!("vn {}", k2.0), k2.1, k2.2);
                match table.get(&k2) {
                    Some(&(v, _)) => {
                        repl.insert(r, v);
                    }
                    prev => {
                        let prev = prev.copied();
                        table.insert(k2.clone(), (r, b));
                        added.push((k2, prev));
                    }
                }
            }
        }
        undo.push(added);
        stack.push((b, true));
        for &c in children[b.0 as usize].iter().rev() {
            stack.push((c, false));
        }
    }
    if repl.is_empty() {
        return false;
    }
    let resolve = |mut v: Value| {
        while let Some(&r) = repl.get(&v) {
            v = r;
        }
        v
    };
    f.replace_uses(&resolve);
    // The duplicates are dead now (DCE removes them).
    true
}

/// Structural value numbers: equal numbers, equal values (wherever both
/// are defined).
fn numbers(f: &Function, d: &HashMap<Value, Op>) -> Vec<Value> {
    let mut vn: Vec<Value> = (0..f.vtypes.len() as u32).map(Value).collect();
    let mut table: HashMap<Key, Value> = HashMap::new();
    for b in f.rpo() {
        for inst in &f.blocks[b.0 as usize].insts {
            let Some(r) = inst.res else { continue };
            let key = |v: Value| match operand_key(d, f, v) {
                K::V(x) => K::V(vn[x as usize].0),
                k => k,
            };
            let Some(k) = op_key(f, r, &inst.op, &key) else { continue };
            match table.get(&k) {
                Some(&v) => vn[r.0 as usize] = v,
                None => {
                    table.insert(k, r);
                }
            }
        }
    }
    vn
}

#[derive(Clone, PartialEq, Debug)]
enum Base {
    Sym(String),
    Slot(SlotId),
    Val(Value),
}

/// A known memory cell: base, offset, type, the value it holds.
#[derive(Clone, Debug)]
struct Cell {
    base: Base,
    off: i32,
    ty: Ty,
    val: Value,
}

fn addr_of(d: &HashMap<Value, Op>, vn: &[Value], p: Value) -> Option<(Base, i32)> {
    match d.get(&p) {
        Some(Op::Addr(n, o)) => Some((Base::Sym(n.clone()), *o)),
        Some(Op::SlotAddr(s)) => Some((Base::Slot(*s), 0)),
        Some(Op::PtrAdd(q, c)) if konst(d, *c).is_some() => {
            let (b, o) = addr_of(d, vn, *q)?;
            Some((b, o.wrapping_add(Ty::I16.signed(konst(d, *c).unwrap() as u64) as i32)))
        }
        // An absolute address: hardware or system variables.
        Some(Op::Const(_)) | Some(Op::Cast(CastOp::IntToPtr, _)) => None,
        _ => Some((Base::Val(vn[p.0 as usize]), 0)),
    }
}

fn may_alias(x: &(Base, i32, u16), y: &(Base, i32, u16), sizes: &HashMap<String, u16>) -> bool {
    let overlap = x.1 < y.1 + y.2 as i32 && y.1 < x.1 + x.2 as i32;
    let inside = |b: &Base, o: i32, w: u16| match b {
        Base::Sym(n) => sizes.get(n).is_some_and(|&s| o >= 0 && o + w as i32 <= s as i32),
        Base::Slot(_) => true,
        Base::Val(_) => false,
    };
    match (&x.0, &y.0) {
        (a, b) if a == b => overlap,
        (Base::Val(_), _) | (_, Base::Val(_)) => true,
        _ => !(inside(&x.0, x.1, x.2) && inside(&y.0, y.1, y.2)),
    }
}

fn forward(f: &mut Function, sizes: &HashMap<String, u16>) -> bool {
    let d = defs(f);
    let vn = numbers(f, &d);
    let preds = f.predecessors();
    let rpo = f.rpo();
    let mut out: Vec<Option<Vec<Cell>>> = vec![None; f.blocks.len()];
    let mut repl: HashMap<Value, Value> = HashMap::new();
    let resolve = |repl: &HashMap<Value, Value>, mut v: Value| {
        while let Some(&r) = repl.get(&v) {
            v = r;
        }
        v
    };
    for b in rpo {
        let bi = b.0 as usize;
        let mut cells: Vec<Cell> = match preds[bi].as_slice() {
            [p] if *p != b => out[p.0 as usize].clone().unwrap_or_default(),
            _ => Vec::new(),
        };
        for inst in &f.blocks[bi].insts {
            match &inst.op {
                Op::Load(p, false) => {
                    let r = inst.res.unwrap();
                    let t = f.ty(r);
                    let Some((base, off)) = addr_of(&d, &vn, *p) else { continue };
                    if let Some(c) = cells.iter().find(|c| c.base == base && c.off == off && c.ty == t) {
                        repl.insert(r, resolve(&repl, c.val));
                    } else {
                        cells.push(Cell { base, off, ty: t, val: r });
                    }
                }
                Op::Store(p, x, vol) => {
                    let t = f.ty(*x);
                    let w = t.bytes();
                    match addr_of(&d, &vn, *p) {
                        Some((base, off)) => {
                            let me = (base.clone(), off, w);
                            cells.retain(|c| !may_alias(&(c.base.clone(), c.off, c.ty.bytes()), &me, sizes));
                            if !vol {
                                cells.push(Cell { base, off, ty: t, val: resolve(&repl, *x) });
                            }
                        }
                        // An absolute address may be anything.
                        None => cells.clear(),
                    }
                }
                Op::Call(..) | Op::Intrinsic(..) | Op::Asm(_) => cells.clear(),
                _ => {}
            }
        }
        out[bi] = Some(cells);
    }
    if repl.is_empty() {
        return false;
    }
    f.replace_uses(&|v| resolve(&repl, v));
    true
}
