//! Full unrolling of small counted loops: a rotated loop whose counter
//! starts at a constant, steps by a constant and is compared with a
//! constant runs a known number of times; when that and the body are
//! small, the body is copied once per iteration and the counter, its test
//! and the jump back disappear (the copies fold to constants).
//!
//! Only loops with one latch (which is also the only way out) and no
//! calls or inline assembler qualify. The copies keep their source
//! locations; values used after the loop come from the last copy.

use std::collections::HashMap;

use crate::passes::loops::{Loop, Loops};
use crate::*;

/// Most iterations unrolled.
const MAX_TRIPS: u32 = 16;
/// Most instructions (debug ones excluded) after unrolling.
const MAX_SIZE: usize = 128;

/// Unroll every loop that qualifies. Returns true if anything changed.
pub fn run(f: &mut Function) -> bool {
    let mut any = false;
    for _ in 0..16 {
        let lp = Loops::new(f);
        let inner = |i: usize| !lp.loops.iter().any(|l| l.parent == Some(i));
        let Some(p) = (0..lp.loops.len()).filter(|&i| inner(i)).find_map(|i| plan(f, &lp.loops[i])) else {
            break;
        };
        unroll(f, &p);
        any = true;
    }
    any
}

struct Plan {
    blocks: Vec<BlockId>,
    header: BlockId,
    latch: BlockId,
    exit: BlockId,
    trips: u32,
}

fn plan(f: &Function, l: &Loop) -> Option<Plan> {
    let [latch] = l.latches[..] else { return None };
    let h = l.header;
    // One edge in from outside, one back.
    let mut outside = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for t in b.term.targets() {
            if t.block == h && !l.contains(BlockId(bi as u32)) {
                outside.push((BlockId(bi as u32), t.clone()));
            }
        }
    }
    let [(_, ref entry)] = outside[..] else { return None };
    // The latch is the only way out.
    let mut size = 0;
    for &b in &l.blocks {
        let blk = &f.blocks[b.0 as usize];
        if b != latch && blk.term.successors().iter().any(|s| !l.contains(*s)) {
            return None;
        }
        if matches!(blk.term, Term::Ret(_) | Term::Unreachable) {
            return None;
        }
        for i in &blk.insts {
            if matches!(i.op, Op::Call(..) | Op::Asm(_)) {
                return None;
            }
            if !i.op.is_debug() {
                size += 1;
            }
        }
        size += 1;
    }
    let lt = &f.blocks[latch.0 as usize];
    let Term::CondBr(c, a, b) = &lt.term else { return None };
    let (back, exit, cont_when) = match (a.block == h, b.block == h) {
        (true, false) => (a, b, true),
        (false, true) => (b, a, false),
        _ => return None,
    };
    if l.contains(exit.block) || a.block == b.block {
        return None;
    }
    let def = |v: Value| -> Option<&Op> {
        l.blocks.iter().flat_map(|b| f.blocks[b.0 as usize].insts.iter()).find(|i| i.res == Some(v)).map(|i| &i.op)
    };
    let konst = |v: Value| f.const_of(v);
    let Some(Op::Cmp(op, x, y)) = def(*c) else { return None };
    let params = &f.blocks[h.0 as usize].params;
    // A counter: constant in, `+ step` back, compared with a constant.
    for (k, &p) in params.iter().enumerate() {
        let Some(c0) = konst(entry.args[k]) else { continue };
        let next = back.args[k];
        let step = match def(next) {
            Some(Op::Bin(BinOp::Add, a, s)) if *a == p => konst(*s),
            Some(Op::Bin(BinOp::Sub, a, s)) if *a == p => konst(*s).map(|s| s.wrapping_neg()),
            _ => None,
        };
        let Some(step) = step else { continue };
        let t = f.ty(p);
        // Which operand is the counter (before or after the step).
        let side = |v: Value| -> Option<bool> {
            if v == next {
                Some(true)
            } else if v == p {
                Some(false)
            } else {
                None
            }
        };
        let (cv, n, counter_left) = match (side(*x), konst(*y), side(*y), konst(*x)) {
            (Some(s), Some(n), _, _) => (s, n, true),
            (_, _, Some(s), Some(n)) => (s, n, false),
            _ => continue,
        };
        let mut iv = t.wrap(c0 as u64);
        let mut trips = 0;
        loop {
            trips += 1;
            if trips > MAX_TRIPS {
                break;
            }
            let nx = t.wrap(iv.wrapping_add(step as u64));
            let val = if cv { nx } else { iv };
            let n = t.wrap(n as u64);
            let r = if counter_left { eval_cmp(*op, t, val, n) } else { eval_cmp(*op, t, n, val) };
            if r != cont_when {
                break;
            }
            iv = nx;
        }
        if !(2..=MAX_TRIPS).contains(&trips) || size * trips as usize > MAX_SIZE {
            return None;
        }
        return Some(Plan { blocks: l.blocks.clone(), header: h, latch, exit: exit.block, trips });
    }
    None
}

fn unroll(f: &mut Function, p: &Plan) {
    let in_loop = |b: BlockId| p.blocks.contains(&b);
    // Values defined in the loop.
    let mut defined: Vec<Value> = Vec::new();
    for &b in &p.blocks {
        let blk = &f.blocks[b.0 as usize];
        defined.extend(blk.params.iter().copied());
        defined.extend(blk.insts.iter().filter_map(|i| i.res));
    }
    // Copy 0 is the loop itself; copies 1.. are new blocks.
    let mut maps: Vec<(HashMap<Value, Value>, HashMap<BlockId, BlockId>)> =
        vec![(defined.iter().map(|v| (*v, *v)).collect(), p.blocks.iter().map(|b| (*b, *b)).collect())];
    for _ in 1..p.trips {
        let mut vm = HashMap::new();
        for &v in &defined {
            let t = f.ty(v);
            vm.insert(v, f.new_value(t));
        }
        let mut bm = HashMap::new();
        for &b in &p.blocks {
            bm.insert(b, f.add_block());
        }
        maps.push((vm, bm));
    }
    let originals: Vec<Block> = p.blocks.iter().map(|b| f.blocks[b.0 as usize].clone()).collect();
    let last = p.trips as usize - 1;
    for (j, (vm, bm)) in maps.iter().enumerate() {
        let next_header = maps.get(j + 1).map(|m| m.1[&p.header]);
        for (k, &b) in p.blocks.iter().enumerate() {
            let mut blk = originals[k].clone();
            let mv = |v: Value| *vm.get(&v).unwrap_or(&v);
            for x in &mut blk.params {
                *x = mv(*x);
            }
            for i in &mut blk.insts {
                i.op.map_uses(&mut |v| mv(v));
                if let Some(r) = &mut i.res {
                    *r = mv(*r);
                }
            }
            blk.term.map_uses(&mut |v| mv(v));
            if b == p.latch {
                let Term::CondBr(_, a, e) = &blk.term else { unreachable!() };
                let (back, exit) = if a.block == p.header { (a.clone(), e.clone()) } else { (e.clone(), a.clone()) };
                blk.term = match next_header {
                    Some(nh) => Term::Br(Target::new(nh, back.args)),
                    None => Term::Br(exit),
                };
            }
            for t in blk.term.targets_mut() {
                if in_loop(t.block) && !(b == p.latch && t.block == p.header) {
                    t.block = bm[&t.block];
                }
            }
            f.blocks[bm[&b].0 as usize] = blk;
        }
    }
    // Uses after the loop take the last copy's values.
    let (vm, _) = &maps[last];
    let blocks_in: Vec<BlockId> = maps.iter().flat_map(|m| m.1.values().copied()).collect();
    for (bi, blk) in f.blocks.iter_mut().enumerate() {
        if blocks_in.contains(&BlockId(bi as u32)) {
            continue;
        }
        for i in &mut blk.insts {
            i.op.map_uses(&mut |v| *vm.get(&v).unwrap_or(&v));
        }
        blk.term.map_uses(&mut |v| *vm.get(&v).unwrap_or(&v));
    }
    let _ = p.exit;
}
