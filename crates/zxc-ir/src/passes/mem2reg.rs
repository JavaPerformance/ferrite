//! `mem2reg`: promote frame slots whose address never escapes to SSA
//! values (block parameters where control flow merges). `dbg.declare` of a
//! promoted slot becomes a `dbg.value` at every store and merge, so the
//! variable can still be followed.

use std::collections::HashMap;

use super::cfg::Dom;
use crate::*;

/// Returns the number of slots promoted.
pub fn run(f: &mut Function) -> usize {
    promote(f, None)
}

/// Promote only the slots listed (`None`: every promotable slot).
pub fn promote(f: &mut Function, only: Option<&[SlotId]>) -> usize {
    super::simplify::remove_unreachable(f);
    let ns = f.slots.len();
    // Which slot does each slotaddr value point at?
    let mut addr_of: HashMap<Value, SlotId> = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let (Some(r), Op::SlotAddr(s)) = (i.res, &i.op) {
                addr_of.insert(r, *s);
            }
        }
    }
    // Promotable: every use of its addresses is a load or a store *to*
    // it, all with one type that fills the slot.
    // Parameter slots are filled by the caller: never promoted.
    let mut ok: Vec<bool> = f
        .slots
        .iter()
        .enumerate()
        .map(|(k, s)| s.param.is_none() && only.is_none_or(|o| o.contains(&SlotId(k as u32))))
        .collect();
    let mut sty: Vec<Option<Ty>> = vec![None; ns];
    let mut note = |s: SlotId, t: Ty, ok: &mut Vec<bool>| {
        let k = s.0 as usize;
        match sty[k] {
            None => sty[k] = Some(t),
            Some(x) if x != t => ok[k] = false,
            _ => {}
        }
    };
    for b in &f.blocks {
        for i in &b.insts {
            match &i.op {
                Op::Load(p, vol) if addr_of.contains_key(p) => {
                    let s = addr_of[p];
                    if *vol {
                        ok[s.0 as usize] = false;
                    }
                    note(s, f.ty(i.res.unwrap()), &mut ok);
                }
                Op::Store(p, v, vol) if addr_of.contains_key(p) => {
                    let s = addr_of[p];
                    if *vol {
                        ok[s.0 as usize] = false;
                    }
                    note(s, f.ty(*v), &mut ok);
                    if let Some(s2) = addr_of.get(v) {
                        ok[s2.0 as usize] = false;
                    }
                }
                Op::SlotAddr(_) => {}
                op => {
                    for u in op.uses() {
                        if let Some(s) = addr_of.get(&u)
                            && !matches!(op, Op::DbgValue(..))
                        {
                            ok[s.0 as usize] = false;
                        }
                    }
                }
            }
        }
        for u in b.term.uses() {
            if let Some(s) = addr_of.get(&u) {
                ok[s.0 as usize] = false;
            }
        }
    }
    for k in 0..ns {
        match sty[k] {
            Some(t) if t.bytes() == f.slots[k].size => {}
            None => {} // never accessed: promotable (and removed)
            _ => ok[k] = false,
        }
    }
    let promoted: Vec<usize> = (0..ns).filter(|&k| ok[k]).collect();
    if promoted.is_empty() {
        return 0;
    }
    let slot_index: HashMap<usize, usize> = promoted.iter().enumerate().map(|(i, &k)| (k, i)).collect();
    // Debug variables declared in promoted slots.
    let mut var_of: Vec<Vec<VarId>> = vec![Vec::new(); promoted.len()];
    for b in &f.blocks {
        for i in &b.insts {
            if let Op::DbgDeclare(v, s) = i.op
                && let Some(&pi) = slot_index.get(&(s.0 as usize))
                && !var_of[pi].contains(&v)
            {
                var_of[pi].push(v);
            }
        }
    }
    let dom = Dom::new(f);
    let df = dom.frontiers(f);
    let nb = f.blocks.len();
    // Blocks storing to each promoted slot.
    let mut defs: Vec<Vec<BlockId>> = vec![Vec::new(); promoted.len()];
    for (bi, b) in f.blocks.iter().enumerate() {
        for i in &b.insts {
            if let Op::Store(p, ..) = &i.op
                && let Some(s) = addr_of.get(p)
                && let Some(&pi) = slot_index.get(&(s.0 as usize))
                && !defs[pi].contains(&BlockId(bi as u32))
            {
                defs[pi].push(BlockId(bi as u32));
            }
        }
    }
    // Merge parameters: iterated dominance frontier of the stores.
    // phis[block] = [(promoted index, param value)].
    let mut phis: Vec<Vec<(usize, Value)>> = vec![Vec::new(); nb];
    for pi in 0..promoted.len() {
        let Some(t) = sty[promoted[pi]] else { continue };
        let mut work = defs[pi].clone();
        let mut has = vec![false; nb];
        while let Some(b) = work.pop() {
            for &d in &df[b.0 as usize] {
                if !has[d.0 as usize] && d.0 != 0 {
                    has[d.0 as usize] = true;
                    let v = f.new_value(t);
                    f.blocks[d.0 as usize].params.push(v);
                    phis[d.0 as usize].push((pi, v));
                    work.push(d);
                }
            }
        }
    }
    // Initial values (C leaves locals undefined; 0 is deterministic).
    let mut init: Vec<Option<Value>> = vec![None; promoted.len()];
    let mut entry_consts: Vec<Inst> = Vec::new();
    for pi in 0..promoted.len() {
        if let Some(t) = sty[promoted[pi]] {
            let v = f.new_value(t);
            entry_consts.push(Inst { res: Some(v), op: Op::Const(0), loc: Loc::NONE, scope: 0 });
            init[pi] = Some(v);
        }
    }
    // Rename over the dominator tree.
    let children = dom.children();
    let mut repl: HashMap<Value, Value> = HashMap::new();
    let mut stack: Vec<Vec<Value>> = init.iter().map(|v| v.iter().copied().collect()).collect();
    enum Step {
        Enter(BlockId),
        Leave(Vec<usize>),
    }
    let mut work = vec![Step::Enter(BlockId(0))];
    while let Some(step) = work.pop() {
        match step {
            Step::Leave(pushed) => {
                for pi in pushed {
                    stack[pi].pop();
                }
            }
            Step::Enter(b) => {
                let bi = b.0 as usize;
                let mut pushed = Vec::new();
                let mut new_insts: Vec<Inst> = Vec::new();
                let (loc0, scope0) = f.blocks[bi].insts.first().map_or((f.blocks[bi].term_loc, f.blocks[bi].term_scope), |i| (i.loc, i.scope));
                for &(pi, v) in &phis[bi] {
                    stack[pi].push(v);
                    pushed.push(pi);
                    for &var in &var_of[pi] {
                        new_insts.push(Inst { res: None, op: Op::DbgValue(var, DbgVal::Value(v)), loc: loc0, scope: scope0 });
                    }
                }
                let insts = std::mem::take(&mut f.blocks[bi].insts);
                for inst in insts {
                    let slot_pi = |p: &Value| addr_of.get(p).and_then(|s| slot_index.get(&(s.0 as usize))).copied();
                    match &inst.op {
                        Op::Load(p, _) if slot_pi(p).is_some() => {
                            let pi = slot_pi(p).unwrap();
                            let cur = *stack[pi].last().expect("initial value");
                            repl.insert(inst.res.unwrap(), cur);
                        }
                        Op::Store(p, v, _) if slot_pi(p).is_some() => {
                            let pi = slot_pi(p).unwrap();
                            stack[pi].push(*v);
                            pushed.push(pi);
                            for &var in &var_of[pi] {
                                new_insts.push(Inst { res: None, op: Op::DbgValue(var, DbgVal::Value(*v)), loc: inst.loc, scope: inst.scope });
                            }
                        }
                        Op::SlotAddr(s) if slot_index.contains_key(&(s.0 as usize)) => {}
                        Op::DbgDeclare(_, s) if slot_index.contains_key(&(s.0 as usize)) => {}
                        Op::DbgValue(var, DbgVal::Value(p)) if slot_pi(p).is_some() => {
                            new_insts.push(Inst { op: Op::DbgValue(*var, DbgVal::Undef), ..inst });
                        }
                        _ => new_insts.push(inst),
                    }
                }
                f.blocks[bi].insts = new_insts;
                // Arguments for the successors' merge parameters.
                let cur: Vec<Option<Value>> = stack.iter().map(|s| s.last().copied()).collect();
                let mut term = std::mem::replace(&mut f.blocks[bi].term, Term::Unreachable);
                for t in term.targets_mut() {
                    for &(pi, _) in &phis[t.block.0 as usize] {
                        t.args.push(cur[pi].expect("value"));
                    }
                }
                f.blocks[bi].term = term;
                work.push(Step::Leave(pushed));
                for &c in children[bi].iter().rev() {
                    work.push(Step::Enter(c));
                }
            }
        }
    }
    // The entry's constants go first.
    let mut e = entry_consts;
    e.append(&mut f.blocks[0].insts);
    f.blocks[0].insts = e;
    // Resolve chains of replacements.
    let resolve = |mut v: Value| {
        let mut n = 0;
        while let Some(&r) = repl.get(&v) {
            v = r;
            n += 1;
            if n > 1_000_000 {
                break;
            }
        }
        v
    };
    f.replace_uses(&resolve);
    // The promoted slots stay (empty) so slot numbers keep their meaning;
    // a size of 0 marks them unused.
    for &k in &promoted {
        f.slots[k].size = 0;
    }
    promoted.len()
}
