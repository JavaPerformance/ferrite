//! Simplification: constant folding and algebraic identities, branch
//! folding, dead-code elimination, removal of unused and trivial block
//! parameters, unreachable-block removal, block merging and jump
//! forwarding. Locations follow the fixed rules of DESIGN.md section 3: a
//! folded instruction keeps its own location; merged blocks keep each
//! instruction's location; a removed value's `dbg.value` becomes its
//! constant or "undef".

use std::collections::HashMap;

use crate::*;

/// Run everything to a fixed point. Returns true if anything changed.
pub fn run(f: &mut Function) -> bool {
    let mut any = false;
    for _ in 0..32 {
        let mut c = false;
        c |= fold(f);
        c |= fold_terms(f);
        c |= thread_consts(f);
        c |= trivial_params(f);
        c |= dce(f);
        c |= unused_params(f);
        c |= remove_unreachable(f);
        c |= merge_blocks(f);
        c |= forward_jumps(f);
        c |= remove_unreachable(f);
        any |= c;
        if !c {
            break;
        }
    }
    any
}

fn consts(f: &Function) -> HashMap<Value, i64> {
    let mut m = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let (Some(r), Op::Const(c)) = (i.res, &i.op) {
                m.insert(r, *c);
            }
        }
    }
    m
}

/// Constant folding and identities. Returns true if anything changed.
pub fn fold(f: &mut Function) -> bool {
    let k = consts(f);
    let mut addr: HashMap<Value, (String, i32)> = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let (Some(r), Op::Addr(n, o)) = (i.res, &i.op) {
                addr.insert(r, (n.clone(), *o));
            }
        }
    }
    let vt = f.vtypes.clone();
    let ty = |v: Value| vt[v.0 as usize];
    let mut repl: HashMap<Value, Value> = HashMap::new();
    let mut changed = false;
    for b in &mut f.blocks {
        for inst in &mut b.insts {
            let Some(r) = inst.res else { continue };
            let c = |v: &Value| k.get(v).map(|&x| x as u64);
            let new: Option<Op> = match &inst.op {
                Op::Bin(op, a, bb) => {
                    let t = ty(*a);
                    match (c(a), c(bb)) {
                        (Some(x), Some(y)) => Some(Op::Const(eval_bin(*op, t, x, y) as i64)),
                        (_, Some(y)) => {
                            let y = t.wrap(y);
                            let ones = t.mask();
                            match op {
                                BinOp::Add | BinOp::Sub | BinOp::Or | BinOp::Xor | BinOp::Shl | BinOp::LShr | BinOp::AShr
                                    if y == 0 =>
                                {
                                    repl.insert(r, *a);
                                    None
                                }
                                BinOp::Mul | BinOp::UDiv | BinOp::SDiv if y == 1 => {
                                    repl.insert(r, *a);
                                    None
                                }
                                BinOp::And if y == ones => {
                                    repl.insert(r, *a);
                                    None
                                }
                                BinOp::Mul | BinOp::And if y == 0 => Some(Op::Const(0)),
                                BinOp::Or if y == ones => Some(Op::Const(ones as i64)),
                                BinOp::URem if y == 1 => Some(Op::Const(0)),
                                _ => None,
                            }
                        }
                        (Some(x), _) => {
                            let x = t.wrap(x);
                            match op {
                                BinOp::Add | BinOp::Or | BinOp::Xor if x == 0 => {
                                    repl.insert(r, *bb);
                                    None
                                }
                                BinOp::Mul if x == 1 => {
                                    repl.insert(r, *bb);
                                    None
                                }
                                BinOp::And if x == t.mask() => {
                                    repl.insert(r, *bb);
                                    None
                                }
                                BinOp::Mul | BinOp::And | BinOp::Shl | BinOp::LShr if x == 0 => Some(Op::Const(0)),
                                _ => None,
                            }
                        }
                        _ if a == bb => match op {
                            BinOp::Sub | BinOp::Xor => Some(Op::Const(0)),
                            BinOp::And | BinOp::Or => {
                                repl.insert(r, *a);
                                None
                            }
                            _ => None,
                        },
                        _ => None,
                    }
                }
                Op::Un(op, a) => c(a).map(|x| Op::Const(eval_un(*op, ty(*a), x) as i64)),
                Op::Cmp(op, a, bb) => match (c(a), c(bb)) {
                    (Some(x), Some(y)) => Some(Op::Const(eval_cmp(*op, ty(*a), x, y) as i64)),
                    _ if a == bb => Some(Op::Const(matches!(op, CmpOp::Eq | CmpOp::Ule | CmpOp::Uge | CmpOp::Sle | CmpOp::Sge) as i64)),
                    // Unsigned against zero (M7): `x > 0` is `x != 0` and
                    // `x <= 0` is `x == 0` (a test of the bits, not a
                    // subtraction: `or a` / `ld a,l; or h`); `x < 0` and
                    // `x >= 0` are constants.
                    (None, Some(0)) => match op {
                        CmpOp::Ugt => Some(Op::Cmp(CmpOp::Ne, *a, *bb)),
                        CmpOp::Ule => Some(Op::Cmp(CmpOp::Eq, *a, *bb)),
                        CmpOp::Ult => Some(Op::Const(0)),
                        CmpOp::Uge => Some(Op::Const(1)),
                        _ => None,
                    },
                    (Some(0), None) => match op {
                        CmpOp::Ult => Some(Op::Cmp(CmpOp::Ne, *bb, *a)),
                        CmpOp::Uge => Some(Op::Cmp(CmpOp::Eq, *bb, *a)),
                        CmpOp::Ugt => Some(Op::Const(0)),
                        CmpOp::Ule => Some(Op::Const(1)),
                        _ => None,
                    },
                    _ => None,
                },
                Op::Cast(op, a) => c(a).map(|x| Op::Const(eval_cast(*op, ty(*a), ty(r), x) as i64)),
                Op::Select(cc, a, bb) => {
                    if let Some(x) = c(cc) {
                        repl.insert(r, if x & 1 != 0 { *a } else { *bb });
                        None
                    } else if a == bb {
                        repl.insert(r, *a);
                        None
                    } else {
                        None
                    }
                }
                Op::PtrAdd(p, n) => match (addr.get(p), c(n)) {
                    (_, Some(0)) => {
                        repl.insert(r, *p);
                        None
                    }
                    (Some((name, o)), Some(x)) => Some(Op::Addr(name.clone(), o.wrapping_add(Ty::I16.signed(x) as i32))),
                    _ => None,
                },
                _ => None,
            };
            if let Some(op) = new
                && inst.op != op
            {
                inst.op = op;
                changed = true;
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

/// Branches on constants, and condbr with identical targets.
pub fn fold_terms(f: &mut Function) -> bool {
    let k = consts(f);
    let mut changed = false;
    for b in &mut f.blocks {
        let new = match &b.term {
            Term::CondBr(c, t, e) => {
                if let Some(x) = k.get(c) {
                    Some(Term::Br(if x & 1 != 0 { t.clone() } else { e.clone() }))
                } else if t == e {
                    Some(Term::Br(t.clone()))
                } else {
                    None
                }
            }
            Term::Switch(v, cases, d) => {
                if let Some(&x) = k.get(v) {
                    let t = cases.iter().find(|(c, _)| *c == x).map_or(d, |(_, t)| t);
                    Some(Term::Br(t.clone()))
                } else if cases.is_empty() {
                    Some(Term::Br(d.clone()))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(t) = new {
            b.term = t;
            changed = true;
        }
    }
    changed
}

/// Jump threading (M7): a block that only tests one of its parameters
/// (`b(p): t = cmp ne p, 0; condbr t, x, y`, what `&&`, `||` and a
/// returned truth value leave once inlined) is skipped by every edge that
/// passes it a constant: the edge goes to `x` or `y` itself. Only when
/// nothing the block defines is used outside it (its edges out included).
pub fn thread_consts(f: &mut Function) -> bool {
    let k = consts(f);
    let mut changed = false;
    for c in 1..f.blocks.len() {
        let blk = &f.blocks[c];
        let Term::CondBr(cv, t, e) = &blk.term else { continue };
        if blk.params.is_empty() {
            continue;
        }
        let mut local: std::collections::HashSet<Value> = blk.params.iter().copied().collect();
        let mut test = None;
        let mut ok = true;
        for i in &blk.insts {
            match (&i.op, i.res) {
                (Op::Const(_), Some(r)) => {
                    local.insert(r);
                }
                (Op::Cmp(op, a, b), Some(r)) if test.is_none() && r == *cv => {
                    test = Some((*op, *a, *b));
                    local.insert(r);
                }
                _ => ok = false,
            }
        }
        if !ok || (test.is_none() && !blk.params.contains(cv)) || t.args.iter().chain(&e.args).any(|a| local.contains(a)) {
            continue;
        }
        let used_outside = f.blocks.iter().enumerate().any(|(bi, b)| {
            bi != c && (b.insts.iter().any(|i| i.op.uses().iter().any(|u| local.contains(u))) || b.term.uses().iter().any(|u| local.contains(u)))
        });
        if used_outside {
            continue;
        }
        let (params, t, e) = (blk.params.clone(), t.clone(), e.clone());
        let cv = *cv;
        // The value of `v` on an edge with these arguments, if constant.
        let val = |v: Value, args: &[Value]| -> Option<i64> {
            match params.iter().position(|p| *p == v) {
                Some(j) => k.get(&args[j]).copied(),
                None => k.get(&v).copied(),
            }
        };
        let tys: Vec<Ty> = test.map_or(vec![], |(_, a, _)| vec![f.ty(a)]);
        for p in 0..f.blocks.len() {
            if p == c {
                continue;
            }
            let mut term = std::mem::replace(&mut f.blocks[p].term, Term::Unreachable);
            for tg in term.targets_mut() {
                if tg.block.0 as usize != c || tg.args.len() != params.len() {
                    continue;
                }
                let taken = match test {
                    Some((op, a, b)) => match (val(a, &tg.args), val(b, &tg.args)) {
                        (Some(x), Some(y)) => Some(eval_cmp(op, tys[0], x as u64, y as u64)),
                        _ => None,
                    },
                    None => val(cv, &tg.args).map(|x| x & 1 != 0),
                };
                if let Some(taken) = taken {
                    *tg = if taken { t.clone() } else { e.clone() };
                    changed = true;
                }
            }
            f.blocks[p].term = term;
        }
    }
    changed
}

/// Remove instructions whose results are unused and that have no effect.
/// A removed value's `dbg.value`s become its constant, or "undef".
pub fn dce(f: &mut Function) -> bool {
    let mut changed = false;
    loop {
        let uses = f.use_counts(false);
        let k = consts(f);
        let mut dead: HashMap<Value, Option<i64>> = HashMap::new();
        for b in &f.blocks {
            for i in &b.insts {
                if let Some(r) = i.res
                    && uses[r.0 as usize] == 0
                    && i.op.is_pure()
                {
                    dead.insert(r, k.get(&r).copied());
                }
            }
        }
        if dead.is_empty() {
            break;
        }
        changed = true;
        for b in &mut f.blocks {
            b.insts.retain(|i| !i.res.is_some_and(|r| dead.contains_key(&r)));
            for i in &mut b.insts {
                if let Op::DbgValue(var, DbgVal::Value(v)) = i.op
                    && let Some(c) = dead.get(&v)
                {
                    i.op = Op::DbgValue(var, c.map_or(DbgVal::Undef, DbgVal::Const));
                }
            }
        }
    }
    changed
}

/// Incoming arguments for every (block, param index).
fn incoming(f: &Function) -> Vec<Vec<Vec<Value>>> {
    let mut inc: Vec<Vec<Vec<Value>>> = f.blocks.iter().map(|b| vec![Vec::new(); b.params.len()]).collect();
    for b in &f.blocks {
        for t in b.term.targets() {
            for (i, a) in t.args.iter().enumerate() {
                if let Some(v) = inc.get_mut(t.block.0 as usize).and_then(|x| x.get_mut(i)) {
                    v.push(*a);
                }
            }
        }
    }
    inc
}

fn remove_param(f: &mut Function, b: usize, i: usize) {
    f.blocks[b].params.remove(i);
    for blk in &mut f.blocks {
        for t in blk.term.targets_mut() {
            if t.block.0 as usize == b && i < t.args.len() {
                t.args.remove(i);
            }
        }
    }
}

/// A parameter whose incoming values are all one value (or itself) is that
/// value.
pub fn trivial_params(f: &mut Function) -> bool {
    let mut changed = false;
    loop {
        let inc = incoming(f);
        let mut found = None;
        'outer: for (bi, b) in f.blocks.iter().enumerate().skip(1) {
            for (pi, &p) in b.params.iter().enumerate() {
                let mut only: Option<Value> = None;
                let mut ok = true;
                for &a in &inc[bi][pi] {
                    if a == p {
                        continue;
                    }
                    match only {
                        None => only = Some(a),
                        Some(x) if x == a => {}
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok && let Some(v) = only {
                    found = Some((bi, pi, p, v));
                    break 'outer;
                }
            }
        }
        let Some((bi, pi, p, v)) = found else { break };
        remove_param(f, bi, pi);
        f.replace_uses(&|x| if x == p { v } else { x });
        changed = true;
    }
    changed
}

/// Parameters used nowhere, except as arguments of such parameters (a
/// variable carried round a loop that nobody reads).
pub fn unused_params(f: &mut Function) -> bool {
    let n = f.vtypes.len();
    let mut pidx: HashMap<Value, (usize, usize)> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate().skip(1) {
        for (pi, &p) in b.params.iter().enumerate() {
            pidx.insert(p, (bi, pi));
        }
    }
    let mut live = vec![false; n];
    let mut work: Vec<Value> = Vec::new();
    let mark = |v: Value, live: &mut Vec<bool>, work: &mut Vec<Value>| {
        if !live[v.0 as usize] {
            live[v.0 as usize] = true;
            work.push(v);
        }
    };
    for b in &f.blocks {
        for i in &b.insts {
            if !matches!(i.op, Op::DbgValue(..)) {
                for u in i.op.uses() {
                    mark(u, &mut live, &mut work);
                }
            }
        }
        match &b.term {
            Term::CondBr(c, ..) | Term::Switch(c, ..) | Term::Ret(Some(c)) => mark(*c, &mut live, &mut work),
            _ => {}
        }
    }
    let inc = incoming(f);
    while let Some(v) = work.pop() {
        if let Some(&(bi, pi)) = pidx.get(&v) {
            for &a in &inc[bi][pi] {
                mark(a, &mut live, &mut work);
            }
        }
    }
    let mut dead: Vec<Value> = Vec::new();
    for bi in 1..f.blocks.len() {
        for pi in (0..f.blocks[bi].params.len()).rev() {
            let p = f.blocks[bi].params[pi];
            if !live[p.0 as usize] {
                remove_param(f, bi, pi);
                dead.push(p);
            }
        }
    }
    if dead.is_empty() {
        return false;
    }
    for b in &mut f.blocks {
        for i in &mut b.insts {
            if let Op::DbgValue(var, DbgVal::Value(v)) = i.op
                && dead.contains(&v)
            {
                i.op = Op::DbgValue(var, DbgVal::Undef);
            }
        }
    }
    true
}

/// Remove blocks the entry cannot reach, renumbering the rest.
pub fn remove_unreachable(f: &mut Function) -> bool {
    let rpo = f.rpo();
    if rpo.len() == f.blocks.len() {
        return false;
    }
    let mut keep = vec![false; f.blocks.len()];
    for b in &rpo {
        keep[b.0 as usize] = true;
    }
    let mut map = vec![u32::MAX; f.blocks.len()];
    let mut n = 0;
    for (i, k) in keep.iter().enumerate() {
        if *k {
            map[i] = n;
            n += 1;
        }
    }
    let old = std::mem::take(&mut f.blocks);
    for (i, mut b) in old.into_iter().enumerate() {
        if keep[i] {
            for t in b.term.targets_mut() {
                t.block = BlockId(map[t.block.0 as usize]);
            }
            f.blocks.push(b);
        }
    }
    true
}

/// Merge a block into its only predecessor when that predecessor jumps
/// only to it.
pub fn merge_blocks(f: &mut Function) -> bool {
    let mut changed = false;
    loop {
        let preds = f.predecessors();
        let mut found = None;
        for (bi, b) in f.blocks.iter().enumerate() {
            if let Term::Br(t) = &b.term {
                let s = t.block.0 as usize;
                if s != bi && s != 0 && preds[s].len() == 1 {
                    found = Some((bi, s));
                    break;
                }
            }
        }
        let Some((bi, s)) = found else { break };
        let Term::Br(t) = f.blocks[bi].term.clone() else { unreachable!() };
        let params = std::mem::take(&mut f.blocks[s].params);
        let map: HashMap<Value, Value> = params.iter().copied().zip(t.args.iter().copied()).collect();
        let mut moved = std::mem::take(&mut f.blocks[s].insts);
        let term = std::mem::replace(&mut f.blocks[s].term, Term::Unreachable);
        let (tl, ts) = (f.blocks[s].term_loc, f.blocks[s].term_scope);
        f.blocks[bi].insts.append(&mut moved);
        f.blocks[bi].term = term;
        f.blocks[bi].term_loc = tl;
        f.blocks[bi].term_scope = ts;
        f.replace_uses(&|v| *map.get(&v).unwrap_or(&v));
        changed = true;
        remove_unreachable(f);
    }
    changed
}

/// Branches to an empty block without parameters that only jumps on go
/// straight to its target.
pub fn forward_jumps(f: &mut Function) -> bool {
    let mut changed = false;
    let fwd: Vec<Option<Target>> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| match &b.term {
            Term::Br(t) if i != 0 && b.params.is_empty() && b.insts.is_empty() && t.block.0 as usize != i => Some(t.clone()),
            _ => None,
        })
        .collect();
    for bi in 0..f.blocks.len() {
        let mut term = std::mem::replace(&mut f.blocks[bi].term, Term::Unreachable);
        for t in term.targets_mut() {
            let mut hops = 0;
            while let Some(n) = &fwd[t.block.0 as usize] {
                if t.args.is_empty() && hops < 8 && n.block.0 as usize != bi {
                    *t = n.clone();
                    changed = true;
                    hops += 1;
                } else {
                    break;
                }
            }
        }
        f.blocks[bi].term = term;
    }
    changed
}
