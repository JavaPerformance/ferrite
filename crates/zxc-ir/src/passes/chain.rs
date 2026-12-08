//! Register allocation round 1 (`ptr-chain`, `--next`): pointer offsets
//! chained. In a block, `q = p + K2` after `a = p + K1` becomes
//! `q = a + (K2 - K1)` when `p` is not needed after `q` (no later use in
//! the block, not live out). `p` then dies at `a`, which the back end can
//! compute in place (`inc de`), instead of `p` and `a` holding two
//! register pairs until `q`: in `*d = (*d & s[0]) | s[1]; s += 2;` the
//! sprite pointer steps `inc de / inc de` and the pair that held `s + 1`
//! is free for the mask byte, which no longer goes to its home and back.
//! Only small steps (|K2 - K1| <= 4) are chained, and only within a
//! block, so no value lives across more code than before: `a` lives on
//! to `q` where `p` did. A loop's walking pointer (a block parameter
//! passed back as `p + K`, `loop-iy`'s candidate for IY with every field
//! at `(iy+d)`) is not chained.

use std::collections::HashMap;

use crate::*;

/// Returns true if anything changed.
pub fn run(f: &mut Function) -> bool {
    let live_out = super::sink::live_out(f);
    let mut konst: HashMap<Value, i64> = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let (Some(r), Op::Const(c)) = (i.res, &i.op) {
                konst.insert(r, *c);
            }
        }
    }
    // A block parameter passed back as `p + K` (a pointer walking a loop,
    // `loop-iy`'s candidate: every address `p + K`) is left alone.
    let mut walks: Vec<Value> = Vec::new();
    for b in &f.blocks {
        for t in b.term.targets() {
            let params = &f.block(t.block).params;
            for (k, a) in t.args.iter().enumerate() {
                let Some(&p) = params.get(k) else { continue };
                let def = b.insts.iter().find(|i| i.res == Some(*a));
                if def.is_some_and(|i| matches!(i.op, Op::PtrAdd(base, c) if base == p && konst.contains_key(&c))) {
                    walks.push(p);
                }
            }
        }
    }
    let mut changed = false;
    for bi in 0..f.blocks.len() {
        let blk = &f.blocks[bi];
        let n = blk.insts.len();
        // The last use of each value in the block (the terminator is `n`).
        let mut last: HashMap<Value, usize> = HashMap::new();
        for (k, i) in blk.insts.iter().enumerate() {
            for u in i.op.uses() {
                last.insert(u, k);
            }
        }
        for u in blk.term.uses() {
            last.insert(u, n);
        }
        // Per base pointer: the latest `base + K` seen (K, its value).
        let mut seen: HashMap<Value, (i64, Value)> = HashMap::new();
        let mut edits: Vec<(usize, Value, i64)> = Vec::new();
        for (k, i) in blk.insts.iter().enumerate() {
            let (Some(r), Op::PtrAdd(p, c)) = (i.res, &i.op) else { continue };
            let Some(&kc) = konst.get(c) else { continue };
            if walks.contains(p) {
                continue;
            }
            if let Some(&(k1, a)) = seen.get(p) {
                let d = kc.wrapping_sub(k1);
                if d != 0 && (-4..=4).contains(&d) && !live_out[bi][p.0 as usize] && last.get(p) == Some(&k) {
                    edits.push((k, a, d));
                }
            }
            seen.insert(*p, (kc, r));
        }
        if edits.is_empty() {
            continue;
        }
        changed = true;
        for (k, a, d) in edits.into_iter().rev() {
            let cv = f.new_value(Ty::I16);
            let blk = &mut f.blocks[bi];
            let (loc, scope) = (blk.insts[k].loc, blk.insts[k].scope);
            let Op::PtrAdd(_, c) = blk.insts[k].op else { unreachable!() };
            let _ = c;
            blk.insts[k].op = Op::PtrAdd(a, cv);
            blk.insts.insert(k, Inst { res: Some(cv), op: Op::Const(d), loc, scope });
        }
    }
    changed
}
