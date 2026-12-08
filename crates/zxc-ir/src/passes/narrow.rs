//! Narrowing: C computes in `int`; the Z80 is happiest with bytes.
//!
//! * Comparisons of extended values compare the narrow values:
//!   `zext(x) < 8` becomes the byte comparison `x <u 8`.
//! * A sign-bit test `(x & 0x8000) != 0` becomes `x < 0`.
//! * A truncated sum, difference, product, bitwise operation or left shift
//!   is computed in the narrow type (only the low bits are demanded):
//!   `trunc(zext(a) + 1)` becomes `a + 1` in bytes.
//! * `trunc(zext(x))` is `x` (or a narrower extension or truncation).
//! * Extensions sink below bitwise operations and right shifts:
//!   `zext(a) & zext(b)` is `zext(a & b)`, `zext(a) >> 3` is
//!   `zext(a >> 3)`.
//! * A signed comparison of values known to be non-negative (extended
//!   bytes, masks, small sums) is unsigned, and a byte comparison when
//!   both fit in a byte.
//!
//! Rewritten instructions keep their result values and locations, so the
//! debug information follows them; operands made dead by the rewrite are
//! removed by `simplify` (their `dbg.value`s become "undef").

use std::collections::HashMap;

use crate::*;

/// The unsigned comparison with the same meaning for non-negative values.
fn unsigned(op: CmpOp) -> CmpOp {
    match op {
        CmpOp::Slt => CmpOp::Ult,
        CmpOp::Sle => CmpOp::Ule,
        CmpOp::Sgt => CmpOp::Ugt,
        CmpOp::Sge => CmpOp::Uge,
        o => o,
    }
}

fn signed_range(t: Ty) -> (i64, i64) {
    let b = t.bits();
    (-(1i64 << (b - 1)), (1i64 << (b - 1)) - 1)
}

/// Run to a fixed point. Returns true if anything changed.
pub fn run(f: &mut Function) -> bool {
    let mut any = false;
    for _ in 0..8 {
        if !pass(f) {
            break;
        }
        // Rewritten wide instructions are dead now: their uses must not
        // stop the next round.
        crate::passes::simplify::dce(f);
        any = true;
    }
    any
}

/// An upper bound of `v` as an unsigned number of its type, when one is
/// known from how it is computed (`None`: any value).
fn ubound(f: &Function, def: &HashMap<Value, Op>, v: Value, depth: u32) -> Option<u64> {
    let t = f.ty(v);
    if !t.is_int() || depth > 8 {
        return None;
    }
    let ub = |x: Value| ubound(f, def, x, depth + 1);
    let max = t.mask();
    let r = match def.get(&v)? {
        Op::Const(c) => t.wrap(*c as u64),
        Op::Cast(CastOp::Zext, x) => ub(*x).unwrap_or(f.ty(*x).mask()),
        Op::Bin(BinOp::And, a, b) => match (ub(*a), ub(*b)) {
            (Some(x), Some(y)) => x.min(y),
            (Some(x), None) | (None, Some(x)) => x,
            _ => return None,
        },
        Op::Bin(BinOp::LShr, a, b) => {
            let s = match def.get(b) {
                Some(Op::Const(c)) => *c as u64,
                _ => 0,
            };
            if s >= t.bits() as u64 {
                0
            } else {
                ub(*a).unwrap_or(max) >> s
            }
        }
        Op::Bin(BinOp::URem, _, b) => ub(*b)?.saturating_sub(1),
        Op::Bin(BinOp::UDiv, a, _) => ub(*a)?,
        Op::Bin(BinOp::Add, a, b) => ub(*a)?.checked_add(ub(*b)?)?,
        Op::Bin(BinOp::Mul, a, b) => ub(*a)?.checked_mul(ub(*b)?)?,
        Op::Bin(BinOp::Shl, a, b) => {
            let Some(Op::Const(s)) = def.get(b) else { return None };
            let s = *s as u64;
            if s >= 16 {
                return None;
            }
            ub(*a)?.checked_shl(s as u32)?
        }
        Op::Bin(BinOp::Or | BinOp::Xor, a, b) => {
            let m = ub(*a)?.max(ub(*b)?);
            if m == 0 { 0 } else { u64::MAX >> m.leading_zeros() }
        }
        Op::Select(_, a, b) => ub(*a)?.max(ub(*b)?),
        _ => return None,
    };
    (r <= max).then_some(r)
}

fn pass(f: &mut Function) -> bool {
    let mut def: HashMap<Value, Op> = HashMap::new();
    let mut uses: HashMap<Value, u32> = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(r) = i.res {
                def.insert(r, i.op.clone());
            }
            if !matches!(i.op, Op::DbgValue(..)) {
                for u in i.op.uses() {
                    *uses.entry(u).or_default() += 1;
                }
            }
        }
        for u in b.term.uses() {
            *uses.entry(u).or_default() += 1;
        }
    }
    let mut changed = false;
    let mut repl: HashMap<Value, Value> = HashMap::new();
    for bi in 0..f.blocks.len() {
        let mut k = 0;
        while k < f.blocks[bi].insts.len() {
            let inst = &f.blocks[bi].insts[k];
            let (Some(r), loc, scope) = (inst.res, inst.loc, inst.scope) else {
                k += 1;
                continue;
            };
            let konst = |v: Value| match def.get(&v) {
                Some(Op::Const(c)) => Some(*c),
                _ => None,
            };
            let ext = |v: Value| match def.get(&v) {
                Some(Op::Cast(op @ (CastOp::Zext | CastOp::Sext), x)) => Some((*op, *x)),
                _ => None,
            };
            // New instructions go before this one.
            let mut new: Vec<Inst> = Vec::new();
            let mut mk = |f: &mut Function, t: Ty, op: Op| {
                let v = f.new_value(t);
                new.push(Inst { res: Some(v), op, loc, scope });
                v
            };
            let rewritten: Option<Op> = match inst.op.clone() {
                Op::Cmp(op, a, b) => {
                    // Constants on the right.
                    let (op, a, b) = if konst(a).is_some() && konst(b).is_none() { (op.swapped(), b, a) } else { (op, a, b) };
                    let wide = f.ty(a);
                    match (ext(a), ext(b), konst(b)) {
                        (Some((ea, x)), Some((eb, y)), _) if ea == eb && f.ty(x) == f.ty(y) && f.ty(x) != Ty::I1 => {
                            // Zero extension keeps the unsigned order (and
                            // makes signed order unsigned); sign extension
                            // keeps both.
                            let op = if ea == CastOp::Zext { unsigned(op) } else { op };
                            Some(Op::Cmp(op, x, y))
                        }
                        (Some((CastOp::Zext, x)), None, Some(c)) if f.ty(x) != Ty::I1 => {
                            let n = f.ty(x);
                            let c = if op.is_signed() { wide.signed(wide.wrap(c as u64)) } else { wide.wrap(c as u64) as i64 };
                            if (0..=n.mask() as i64).contains(&c) {
                                let k = mk(f, n, Op::Const(c));
                                Some(Op::Cmp(unsigned(op), x, k))
                            } else {
                                None
                            }
                        }
                        (Some((CastOp::Sext, x)), None, Some(c)) if f.ty(x) != Ty::I1 => {
                            let n = f.ty(x);
                            let c = wide.signed(wide.wrap(c as u64));
                            let (lo, hi) = signed_range(n);
                            if (lo..=hi).contains(&c) {
                                let k = mk(f, n, Op::Const(c));
                                Some(Op::Cmp(op, x, k))
                            } else {
                                None
                            }
                        }
                        (None, None, Some(0))
                            if matches!(op, CmpOp::Eq | CmpOp::Ne)
                                && matches!(def.get(&a), Some(Op::Bin(BinOp::And, _, m))
                                    if konst(*m).is_some_and(|m| wide.wrap(m as u64) == 1 << (wide.bits() - 1))) =>
                        {
                            // (x & sign) == 0: x >= 0.
                            let Some(Op::Bin(BinOp::And, x, _)) = def.get(&a) else { unreachable!() };
                            Some(Op::Cmp(if op == CmpOp::Eq { CmpOp::Sge } else { CmpOp::Slt }, *x, b))
                        }
                        _ if wide.is_int() && wide != Ty::I1 => {
                            // Both sides known non-negative: unsigned, and
                            // in bytes when both fit in one.
                            let half = wide.mask() >> 1;
                            match (ubound(f, &def, a, 0), ubound(f, &def, b, 0)) {
                                (Some(x), Some(y)) if wide.bits() > 8 && x <= 0xFF && y <= 0xFF => {
                                    let mut tr = |f: &mut Function, v: Value| -> Value {
                                        if let Some(c) = konst(v) {
                                            return mk(f, Ty::I8, Op::Const(c & 0xFF));
                                        }
                                        mk(f, Ty::I8, Op::Cast(CastOp::Trunc, v))
                                    };
                                    let ta = tr(f, a);
                                    let tb = tr(f, b);
                                    Some(Op::Cmp(unsigned(op), ta, tb))
                                }
                                (Some(x), Some(y)) if op.is_signed() && x <= half && y <= half => Some(Op::Cmp(unsigned(op), a, b)),
                                _ => None,
                            }
                        }
                        _ => None,
                    }
                }
                Op::Cast(CastOp::Trunc, a) => {
                    let n = f.ty(r);
                    match def.get(&a).cloned() {
                        Some(Op::Cast(e @ (CastOp::Zext | CastOp::Sext), y)) => {
                            let t = f.ty(y);
                            if t == n {
                                repl.insert(r, y);
                                None
                            } else if t.bits() < n.bits() {
                                Some(Op::Cast(e, y))
                            } else {
                                Some(Op::Cast(CastOp::Trunc, y))
                            }
                        }
                        Some(Op::Bin(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or | BinOp::Xor), x, y))
                            if uses.get(&a) == Some(&1) && n != Ty::I1 =>
                        {
                            let mut tr = |f: &mut Function, v: Value| -> Value {
                                if let Some(c) = konst(v) {
                                    return mk(f, n, Op::Const(n.signed(n.wrap(c as u64))));
                                }
                                mk(f, n, Op::Cast(CastOp::Trunc, v))
                            };
                            let tx = tr(f, x);
                            let ty = if y == x { tx } else { tr(f, y) };
                            Some(Op::Bin(op, tx, ty))
                        }
                        Some(Op::Bin(BinOp::Shl, x, s))
                            if uses.get(&a) == Some(&1)
                                && n != Ty::I1
                                && konst(s).is_some_and(|s| (0..n.bits() as i64).contains(&s)) =>
                        {
                            let tx = mk(f, n, Op::Cast(CastOp::Trunc, x));
                            let ts = mk(f, n, Op::Const(konst(s).unwrap()));
                            Some(Op::Bin(BinOp::Shl, tx, ts))
                        }
                        _ => None,
                    }
                }
                Op::Bin(op @ (BinOp::And | BinOp::Or | BinOp::Xor), a, b) => {
                    // ext(x) op ext(y) == ext(x op y); a constant that fits
                    // the narrow type (unchanged by extending it) too.
                    let wide = f.ty(r);
                    match (ext(a), ext(b), konst(b)) {
                        (Some((ea, x)), Some((eb, y)), _) if ea == eb && f.ty(x) == f.ty(y) && f.ty(x) != Ty::I1 => {
                            let n = f.ty(x);
                            let nv = mk(f, n, Op::Bin(op, x, y));
                            Some(Op::Cast(ea, nv))
                        }
                        (Some((e, x)), None, Some(c)) if f.ty(x) != Ty::I1 => {
                            let n = f.ty(x);
                            let c = wide.wrap(c as u64);
                            let back = if e == CastOp::Zext { n.wrap(c) } else { wide.wrap(n.signed(n.wrap(c)) as u64) };
                            if back == c {
                                let k = mk(f, n, Op::Const(n.signed(n.wrap(c))));
                                let nv = mk(f, n, Op::Bin(op, x, k));
                                Some(Op::Cast(e, nv))
                            } else if op == BinOp::And && e == CastOp::Zext {
                                // Only the low bits of the mask matter.
                                let k = mk(f, n, Op::Const(n.signed(n.wrap(c))));
                                let nv = mk(f, n, Op::Bin(op, x, k));
                                Some(Op::Cast(e, nv))
                            } else {
                                None
                            }
                        }
                        _ => None,
                    }
                }
                Op::Bin(op @ (BinOp::LShr | BinOp::AShr), a, b) => match (ext(a), konst(b)) {
                    (Some((e, x)), Some(c)) if f.ty(x) != Ty::I1 => {
                        // zext(x) >> c == zext(x >> c) (either shift);
                        // sext(x) >>s c == sext(x >>s c).
                        let n = f.ty(x);
                        let c = c as u64;
                        match (e, op) {
                            (CastOp::Zext, _) if c >= n.bits() as u64 => Some(Op::Const(0)),
                            (CastOp::Zext, _) => {
                                let k = mk(f, n, Op::Const(c as i64));
                                let nv = mk(f, n, Op::Bin(BinOp::LShr, x, k));
                                Some(Op::Cast(CastOp::Zext, nv))
                            }
                            (CastOp::Sext, BinOp::AShr) => {
                                let k = mk(f, n, Op::Const(c.min(n.bits() as u64 - 1) as i64));
                                let nv = mk(f, n, Op::Bin(BinOp::AShr, x, k));
                                Some(Op::Cast(CastOp::Sext, nv))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                },
                _ => None,
            };
            let added = new.len();
            if let Some(op) = rewritten {
                let block = &mut f.blocks[bi];
                block.insts[k].op = op;
                block.insts.splice(k..k, new);
                changed = true;
                // The new truncations may narrow further: look at them
                // next (with fresh definitions on the next pass).
                k += added + 1;
            } else {
                k += 1;
            }
        }
    }
    if !repl.is_empty() {
        changed = true;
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

/// M9 (`phi8`, `zxc --next`): bytes through block parameters and switches.
///
/// * A 16-bit block parameter whose every use truncates it to a byte is a
///   byte; each branch passes the truncated value (which the truncation
///   rules above then compute in bytes): `x = c ? 0 : g - 2` stored to a
///   byte.
/// * A 16-bit block parameter whose every incoming value is a zero-extended
///   byte (or a constant 0..=255, or itself) is a byte, zero-extended where
///   it was used (`absdiff`'s two arms; the compare after it then narrows).
/// * A switch on an extended byte switches on the byte (cases the byte
///   cannot hold are dropped).
///
/// The entry block's parameters (the function's) are not touched.
pub fn phis(f: &mut Function) -> bool {
    let mut def: HashMap<Value, Op> = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(r) = i.res {
                def.insert(r, i.op.clone());
            }
        }
    }
    let mut changed = false;
    // Switches on an extended byte.
    for bi in 0..f.blocks.len() {
        let Term::Switch(v, cases, d) = &f.blocks[bi].term else { continue };
        let Some(Op::Cast(e @ (CastOp::Zext | CastOp::Sext), x)) = def.get(v) else { continue };
        let (wide, n) = (f.ty(*v), f.ty(*x));
        if n == Ty::I1 || !n.is_int() || n.bits() >= wide.bits() {
            continue;
        }
        let keep: Vec<(i64, Target)> = cases
            .iter()
            .filter_map(|(k, t)| {
                let kw = wide.wrap(*k as u64);
                let fits = match e {
                    CastOp::Zext => kw <= n.mask(),
                    _ => {
                        let s = wide.signed(kw);
                        let (lo, hi) = signed_range(n);
                        (lo..=hi).contains(&s)
                    }
                };
                fits.then(|| (n.signed(n.wrap(kw)), t.clone()))
            })
            .collect();
        f.blocks[bi].term = Term::Switch(*x, keep, d.clone());
        changed = true;
    }
    // Predecessor edges of each block: (block, target index).
    let nb = f.blocks.len();
    let mut preds: Vec<Vec<(usize, usize)>> = vec![Vec::new(); nb];
    for bi in 0..nb {
        for (ti, t) in f.blocks[bi].term.targets().iter().enumerate() {
            preds[t.block.0 as usize].push((bi, ti));
        }
    }
    // Real (not debug) uses of each value: the using instruction's op, or
    // None for a terminator.
    let mut uses: HashMap<Value, Vec<Option<Op>>> = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if matches!(i.op, Op::DbgValue(..)) {
                continue;
            }
            for u in i.op.uses() {
                uses.entry(u).or_default().push(Some(i.op.clone()));
            }
        }
        for u in b.term.uses() {
            uses.entry(u).or_default().push(None);
        }
    }
    for bi in 1..nb {
        if preds[bi].is_empty() {
            continue;
        }
        for pi in 0..f.blocks[bi].params.len() {
            let p = f.blocks[bi].params[pi];
            if f.ty(p) != Ty::I16 {
                continue;
            }
            let args: Vec<Value> = preds[bi].iter().map(|&(b, t)| f.blocks[b].term.targets()[t].args[pi]).collect();
            let u = uses.get(&p).cloned().unwrap_or_default();
            let all_trunc = !u.is_empty() && u.iter().all(|o| matches!(o, Some(Op::Cast(CastOp::Trunc, _))));
            let trunc_to_byte = all_trunc && {
                // every truncation is to i8 (the result types)
                let mut ok = true;
                for b in &f.blocks {
                    for i in &b.insts {
                        if let (Op::Cast(CastOp::Trunc, x), Some(r)) = (&i.op, i.res)
                            && *x == p
                            && f.ty(r) != Ty::I8
                        {
                            ok = false;
                        }
                    }
                }
                ok
            };
            let zext_in = args.iter().all(|a| {
                *a == p
                    || matches!(def.get(a), Some(Op::Cast(CastOp::Zext, x)) if f.ty(*x) == Ty::I8)
                    || matches!(def.get(a), Some(Op::Const(c)) if (0..=255).contains(&(Ty::I16.wrap(*c as u64) as i64)))
            });
            // The truncation rule only where it adds no value: each
            // incoming value is a constant or a single-use operation the
            // truncation narrows (else the wide value stays live and the
            // edge gets a copy of the narrow one).
            let trunc_to_byte = trunc_to_byte
                && args.iter().all(|a| {
                    *a == p
                        || matches!(def.get(a), Some(Op::Const(_)))
                        || (uses.get(a).is_some_and(|u| u.len() == 1)
                            && matches!(
                                def.get(a),
                                Some(Op::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or | BinOp::Xor | BinOp::Shl, ..))
                                    | Some(Op::Cast(CastOp::Zext | CastOp::Sext, _))
                            ))
                });
            if !trunc_to_byte && !zext_in {
                continue;
            }
            let (loc, scope) = (f.blocks[bi].term_loc, f.blocks[bi].term_scope);
            // The narrow incoming value of each edge.
            let mut narrowed: Vec<Value> = Vec::new();
            for (k, &(b, _)) in preds[bi].iter().enumerate() {
                let a = args[k];
                let nv = if a == p {
                    p
                } else if let Some(Op::Const(c)) = def.get(&a) {
                    let v = f.new_value(Ty::I8);
                    let c = Ty::I8.signed(Ty::I8.wrap(*c as u64));
                    let (tl, ts) = (f.blocks[b].term_loc, f.blocks[b].term_scope);
                    f.blocks[b].insts.push(Inst { res: Some(v), op: Op::Const(c), loc: tl, scope: ts });
                    v
                } else if let (false, Some(Op::Cast(CastOp::Zext, x))) = (trunc_to_byte, def.get(&a)) {
                    *x
                } else {
                    let v = f.new_value(Ty::I8);
                    let (tl, ts) = (f.blocks[b].term_loc, f.blocks[b].term_scope);
                    f.blocks[b].insts.push(Inst { res: Some(v), op: Op::Cast(CastOp::Trunc, a), loc: tl, scope: ts });
                    v
                };
                narrowed.push(nv);
            }
            // The parameter becomes a byte; its old uses read trunc(p) = p
            // or zext(p).
            let np = f.new_value(Ty::I8);
            f.blocks[bi].params[pi] = np;
            let old_uses = if trunc_to_byte {
                // trunc(p) is np: rewrite each truncation into a copy-free
                // replacement below.
                let mut repl: HashMap<Value, Value> = HashMap::new();
                for b in &mut f.blocks {
                    for i in &mut b.insts {
                        if let (Op::Cast(CastOp::Trunc, x), Some(r)) = (&i.op, i.res)
                            && *x == p
                        {
                            repl.insert(r, np);
                        }
                    }
                    b.insts.retain(|i| !i.res.is_some_and(|r| repl.contains_key(&r)));
                }
                // dbg.values of p: unknown now (only its low byte is kept).
                for b in &mut f.blocks {
                    for i in &mut b.insts {
                        if let Op::DbgValue(var, DbgVal::Value(x)) = &i.op
                            && *x == p
                        {
                            i.op = Op::DbgValue(*var, DbgVal::Undef);
                        }
                    }
                }
                repl
            } else {
                let z = f.new_value(Ty::I16);
                f.blocks[bi].insts.insert(0, Inst { res: Some(z), op: Op::Cast(CastOp::Zext, np), loc, scope });
                let mut repl = HashMap::new();
                repl.insert(p, z);
                repl
            };
            f.replace_uses(&|v| *old_uses.get(&v).unwrap_or(&v));
            // The edges into this block pass the narrow values (after the
            // replacement, which may have rewritten a self edge's `p`).
            for (k, &(b, t)) in preds[bi].iter().enumerate() {
                let nv = if narrowed[k] == p { np } else { narrowed[k] };
                f.blocks[b].term.targets_mut()[t].args[pi] = nv;
            }
            changed = true;
            return changed; // definitions changed: the caller runs again
        }
    }
    changed
}
