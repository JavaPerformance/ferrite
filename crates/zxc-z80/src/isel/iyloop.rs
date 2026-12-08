//! M9 round 2 (`--next`, switch `loop-iy`; Kit runtime): a loop's struct
//! or array pointer kept in IY for the whole loop, as hand-written Z80
//! does (`ld a,(iy+d)`, the pointer stepped with `add iy,de` at the
//! latch). The pointer is a parameter of the loop header that enters as
//! a constant address and comes round the latch as itself plus a
//! constant; inside the loop it is used only as a load or store address,
//! as `p + K` used only that way, or as a call argument (copied out with
//! `push iy / pop rr`). It then needs no register pair and no home
//! anywhere, BC/DE/HL are free for everything else, and it survives
//! every call (IY is preserved by the default ABI and by the Kit's
//! routines). The function saves the caller's IY in its static frame on
//! entry and restores it before returning.

use super::*;

/// The loop pointer chosen for a function.
#[derive(Clone, Debug)]
pub(crate) struct IyLoop {
    pub header: BlockId,
    /// The header's parameter (in IY inside the loop).
    pub p: Value,
    /// `p + step` on the latch edge: lowered as IY += step.
    pub next: Value,
    pub step: i32,
}

fn konst(f: &Function, def: &[Option<&IOp>], v: Value) -> Option<i64> {
    match def.get(v.0 as usize).copied().flatten() {
        Some(IOp::Const(c)) if matches!(f.ty(v), Ty::I8 | Ty::I16 | Ty::Ptr) => Some(f.ty(v).wrap(*c as u64) as i64),
        _ => None,
    }
}

fn entry_const(def: &[Option<&IOp>], v: Value) -> bool {
    matches!(def.get(v.0 as usize).copied().flatten(), Some(IOp::Const(_) | IOp::Addr(..)))
}

/// The loop pointers of `f` kept in IY: the candidates by weighted
/// address uses, best first, in loops that share no block (IY holds one
/// pointer at a time; outside its loop it is free for the next).
pub(crate) fn find(f: &Function, lp: &zxc_ir::passes::loops::Loops, bw: &[u64]) -> Vec<IyLoop> {
    let mut c = candidates(f, lp, bw);
    c.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out: Vec<(usize, IyLoop)> = Vec::new();
    for (_, li, y) in c {
        if out.iter().all(|(lj, _)| lp.loops[*lj].blocks.iter().all(|b| !lp.loops[li].contains(*b))) {
            out.push((li, y));
        }
    }
    out.into_iter().map(|(_, y)| y).collect()
}

fn candidates(f: &Function, lp: &zxc_ir::passes::loops::Loops, bw: &[u64]) -> Vec<(u64, usize, IyLoop)> {
    if f.attrs.interrupt || f.attrs.conv != CallConv::Default {
        return Vec::new();
    }
    let nv = f.vtypes.len();
    let mut def: Vec<Option<&IOp>> = vec![None; nv];
    let mut def_block: Vec<Option<(usize, usize)>> = vec![None; nv];
    for (b, blk) in f.blocks.iter().enumerate() {
        for (k, i) in blk.insts.iter().enumerate() {
            if matches!(i.op, IOp::Asm(_)) {
                return Vec::new();
            }
            if let Some(r) = i.res {
                def[r.0 as usize] = Some(&i.op);
                def_block[r.0 as usize] = Some((b, k));
            }
        }
    }
    let preds = f.predecessors();
    let trace = std::env::var_os("ZXC_IY_TRACE").is_some();
    let why = |l: u32| {
        if trace {
            eprintln!("iyloop {}: candidate rejected at iyloop.rs:{l}", f.name);
        }
    };
    let mut best: Vec<(u64, usize, IyLoop)> = Vec::new();
    for (li, l) in lp.loops.iter().enumerate() {
        let h = l.header;
        if h.0 == 0 {
            continue;
        }
        let hb = f.block(h);
        'param: for (pi, &p) in hb.params.iter().enumerate() {
            if !matches!(f.ty(p), Ty::Ptr | Ty::I16) {
                continue;
            }
            // The edges into the header: one latch edge with p + C, the
            // others (from outside) a constant address.
            let mut next: Option<(Value, i32)> = None;
            let mut ps: Vec<BlockId> = preds[h.0 as usize].clone();
            ps.sort();
            ps.dedup();
            for &q in &ps {
                let term = &f.block(q).term;
                if !matches!(term, Term::Br(_) | Term::CondBr(..)) {
                    {
                        why(line!());
                        continue 'param;
                    }
                }
                for t in term.targets().into_iter().filter(|t| t.block == h) {
                    let a = t.args[pi];
                    if l.contains(q) {
                        let Some(IOp::PtrAdd(x, k)) = def[a.0 as usize] else {
                            {
                                why(line!());
                                continue 'param;
                            }
                        };
                        let Some(c) = konst(f, &def, *k) else {
                            {
                                why(line!());
                                continue 'param;
                            }
                        };
                        if *x != p
                            || def_block[a.0 as usize].map(|d| d.0) != Some(q.0 as usize)
                            || next.is_some_and(|(n, _)| n != a)
                        {
                            {
                                why(line!());
                                continue 'param;
                            }
                        }
                        next = Some((a, c as i16 as i32));
                    } else if !entry_const(&def, a) {
                        {
                            why(line!());
                            continue 'param;
                        }
                    }
                }
            }
            let Some((nx, step)) = next else { continue };
            // Address values: p + K (K constant) used only as addresses.
            let mut addr: Vec<Option<i32>> = vec![None; nv];
            addr[p.0 as usize] = Some(0);
            for blk in &f.blocks {
                for i in &blk.insts {
                    if let (Some(r), IOp::PtrAdd(x, k)) = (i.res, &i.op)
                        && *x == p
                        && r != nx
                    {
                        let Some(c) = konst(f, &def, *k) else {
                            {
                                why(line!());
                                continue 'param;
                            }
                        };
                        addr[r.0 as usize] = Some(c as i16 as i32);
                    }
                }
            }
            let mut uses = 0u64;
            let in_loop = |b: usize| l.contains(BlockId(b as u32));
            for (b, blk) in f.blocks.iter().enumerate() {
                let (latch_cut, is_latch) = match def_block[nx.0 as usize] {
                    Some((lb, k)) if lb == b => (k, true),
                    _ => (usize::MAX, false),
                };
                for (k, i) in blk.insts.iter().enumerate() {
                    let us = i.op.uses();
                    let touches = us.iter().any(|u| addr[u.0 as usize].is_some() || *u == nx);
                    if !touches {
                        continue;
                    }
                    // (debug bindings: IY values show as unknown)
                    if Some(nx) == i.res || matches!(i.op, IOp::DbgValue(..)) {
                        continue;
                    }
                    if !in_loop(b) || (is_latch && k > latch_cut) {
                        {
                            why(line!());
                            continue 'param;
                        }
                    }
                    let width = |v: Value| f.ty(v).bytes() as i32;
                    let ok_off = |d: i32, w: i32| (-128..=127 - (w - 1)).contains(&d);
                    match &i.op {
                        IOp::PtrAdd(x, _) if *x == p => {}
                        IOp::Load(a, _) if addr[a.0 as usize].is_some() => {
                            let Some(r) = i.res else {
                                {
                                    why(line!());
                                    continue 'param;
                                }
                            };
                            if !ok_off(addr[a.0 as usize].unwrap(), width(r)) || f.ty(r) == Ty::F40 {
                                {
                                    why(line!());
                                    continue 'param;
                                }
                            }
                            uses += bw.get(b).copied().unwrap_or(1);
                        }
                        IOp::Store(a, v, _)
                            if addr[a.0 as usize].is_some() && addr[v.0 as usize].is_none() && *v != nx =>
                        {
                            if !ok_off(addr[a.0 as usize].unwrap(), width(*v)) || f.ty(*v) == Ty::F40 {
                                {
                                    why(line!());
                                    continue 'param;
                                }
                            }
                            uses += bw.get(b).copied().unwrap_or(1);
                        }
                        // p itself as an argument (copied out of IY)
                        IOp::Call(_, args)
                            if args.iter().all(|a| *a == p || (addr[a.0 as usize].is_none() && *a != nx)) => {}
                        IOp::DbgValue(..) => {}
                        _ => continue 'param,
                    }
                }
                // Terminators: only the latch edge's argument.
                for u in blk.term.uses() {
                    if addr[u.0 as usize].is_some() {
                        {
                            why(line!());
                            continue 'param;
                        }
                    }
                }
                for t in blk.term.targets() {
                    for (ai, a) in t.args.iter().enumerate() {
                        let ok = if *a == nx { t.block == h && ai == pi } else { addr[a.0 as usize].is_none() };
                        if !ok {
                            {
                                why(line!());
                                continue 'param;
                            }
                        }
                    }
                }
            }
            // Worth the save and restore of the caller's IY (and the
            // pointer's set-up): a few address uses on the loop's path.
            let entry = bw.first().copied().unwrap_or(1);
            if uses < 16 * entry.max(1) {
                continue;
            }
            best.push((uses, li, IyLoop { header: h, p, next: nx, step }));
        }
    }
    best
}
