//! Range compares (M7.1, `zxc --next`): on a byte, `x > a && x < b` and
//! `x <= a || x >= b` (signed or unsigned, against constants) as one unsigned compare of `x - lo` against the width of
//! the range: `(x - lo) <u n` (inside) or `>=u n` (outside). The second
//! test's block (it holds nothing else) is left unreachable.
//!
//! Each compare with a constant is a half-line of values; in the
//! unsigned order of `x ^ signbit` (signed) or of `x` (unsigned) the
//! intersection of two half-lines is one interval [lo, hi], and
//! `x in [lo, hi]` is `(x - lo) mod 2^n < hi - lo + 1`.

use crate::{BinOp, BlockId, CmpOp, Function, Inst, Op, Term, Ty, Value};

/// The half-line of `x op k` in the order domain (`x ^ sign` for signed
/// compares), as [lo, hi]; and whether the compare is signed.
fn half(op: CmpOp, k: u64, bits: u32) -> Option<(u64, u64, bool)> {
    let max = (1u64 << bits) - 1;
    let signed = matches!(op, CmpOp::Slt | CmpOp::Sle | CmpOp::Sgt | CmpOp::Sge);
    let k = if signed { (k ^ (1 << (bits - 1))) & max } else { k & max };
    let (lo, hi) = match op {
        CmpOp::Ult | CmpOp::Slt => (0, k.checked_sub(1)?),
        CmpOp::Ule | CmpOp::Sle => (0, k),
        CmpOp::Ugt | CmpOp::Sgt => (k.checked_add(1).filter(|&x| x <= max)?, max),
        CmpOp::Uge | CmpOp::Sge => (k, max),
        _ => return None,
    };
    Some((lo, hi, signed))
}

/// The complement of a half-line (itself a half-line), if not empty.
fn complement(lo: u64, hi: u64, max: u64) -> Option<(u64, u64)> {
    if lo == 0 && hi < max {
        Some((hi + 1, max))
    } else if hi == max && lo > 0 {
        Some((0, lo - 1))
    } else {
        None
    }
}

pub fn run(f: &mut Function) -> bool {
    let mut changed = false;
    let preds = f.predecessors();
    // Where values are defined (block), for the "used only there" test.
    let mut def_block = vec![u32::MAX; f.vtypes.len()];
    for (b, bl) in f.blocks.iter().enumerate() {
        for &p in &bl.params {
            def_block[p.0 as usize] = b as u32;
        }
        for i in &bl.insts {
            if let Some(r) = i.res {
                def_block[r.0 as usize] = b as u32;
            }
        }
    }
    let mut used_outside = vec![false; f.vtypes.len()];
    for (b, bl) in f.blocks.iter().enumerate() {
        let mut mark = |v: Value| {
            if def_block[v.0 as usize] != b as u32 {
                used_outside[v.0 as usize] = true;
            }
        };
        for i in &bl.insts {
            i.op.uses().into_iter().for_each(&mut mark);
        }
        bl.term.uses().into_iter().for_each(&mut mark);
    }
    let cmp_of = |f: &Function, b: BlockId, c: Value| -> Option<(CmpOp, Value, u64)> {
        let bl = f.block(b);
        let inst = bl.insts.iter().find(|i| i.res == Some(c))?;
        let Op::Cmp(op, x, k) = &inst.op else { return None };
        let k = bl.insts.iter().chain(f.blocks.iter().flat_map(|b| b.insts.iter())).find(|i| i.res == Some(*k)).and_then(|i| match i.op {
            Op::Const(c) => Some(c as u64),
            _ => None,
        })?;
        Some((*op, *x, k))
    };
    for b in 0..f.blocks.len() {
        let bid = BlockId(b as u32);
        let Term::CondBr(c1, t1, f1) = f.block(bid).term.clone() else { continue };
        let Some((op1, x, k1)) = cmp_of(f, bid, c1) else { continue };
        let ty = f.ty(x);
        // Bytes only: a word's two compares are often cheaper than the
        // subtraction (high bytes alone, compares against 0; measured:
        // Swarm's frame 5% slower with words too).
        let bits = match ty {
            Ty::I8 => 8,
            _ => continue,
        };
        let max = (1u64 << bits) - 1;
        // AND: the true edge goes to the second test; OR: the false edge.
        for and in [true, false] {
            let (next, other) = if and { (&t1, &f1) } else { (&f1, &t1) };
            let b2 = next.block;
            if b2 == bid || !next.args.is_empty() || preds[b2.0 as usize] != [bid] || !f.block(b2).params.is_empty() {
                continue;
            }
            let bl2 = f.block(b2);
            let Term::CondBr(c2, t2, f2) = bl2.term.clone() else { continue };
            // Nothing else in it, nothing of it used elsewhere.
            if !bl2.insts.iter().all(|i| matches!(i.op, Op::Const(_) | Op::Cmp(..)) && i.res.is_some_and(|r| !used_outside.get(r.0 as usize).copied().unwrap_or(true))) {
                continue;
            }
            let Some((op2, x2, k2)) = cmp_of(f, b2, c2) else { continue };
            if x2 != x {
                continue;
            }
            // AND: both true -> t2, else the shared false edge; OR: either
            // true -> the shared true edge, else f2.
            let (shared, keep) = if and { (&f2, &t2) } else { (&t2, &f2) };
            if shared != other || keep.args.iter().any(|a| def_block.get(a.0 as usize).is_none_or(|&d| d == b2.0)) {
                continue;
            }
            let (Some((lo1, hi1, s1)), Some((lo2, hi2, s2))) = (half(op1, k1, bits), half(op2, k2, bits)) else { continue };
            if s1 != s2 {
                continue;
            }
            // The interval tested: inside it (AND) or outside it (OR).
            let (lo, hi) = if and {
                (lo1.max(lo2), hi1.min(hi2))
            } else {
                let (Some(c1), Some(c2)) = (complement(lo1, hi1, max), complement(lo2, hi2, max)) else { continue };
                (c1.0.max(c2.0), c1.1.min(c2.1))
            };
            if lo > hi || (lo == 0 && hi == max) {
                continue;
            }
            let xlo = if s1 { lo ^ (1 << (bits - 1)) } else { lo };
            let width = hi - lo + 1;
            let (loc, scope) = (f.block(bid).term_loc, f.block(bid).term_scope);
            let kv = f.new_value(ty);
            let tv = f.new_value(ty);
            let nv = f.new_value(ty);
            let cv = f.new_value(Ty::I1);
            let bl = f.block_mut(bid);
            bl.insts.push(Inst { res: Some(kv), op: Op::Const(ty.wrap(xlo) as i64), loc, scope });
            bl.insts.push(Inst { res: Some(tv), op: Op::Bin(BinOp::Sub, x, kv), loc, scope });
            bl.insts.push(Inst { res: Some(nv), op: Op::Const(width as i64), loc, scope });
            // (width = 2^bits cannot happen: the interval is not all values)
            bl.insts.push(Inst { res: Some(cv), op: Op::Cmp(if and { CmpOp::Ult } else { CmpOp::Uge }, tv, nv), loc, scope });
            bl.term = if and { Term::CondBr(cv, keep.clone(), shared.clone()) } else { Term::CondBr(cv, shared.clone(), keep.clone()) };
            changed = true;
            break;
        }
    }
    changed
}
