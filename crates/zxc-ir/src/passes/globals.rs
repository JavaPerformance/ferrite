//! Global promotion: a scalar global whose address never escapes is kept
//! in a function-local slot (then an SSA value, by mem2reg) inside the
//! functions that use it repeatedly. Its memory is brought up to date
//! before every call that may read it and every return, and reloaded
//! after every call that may change it; inline assembler and assembler
//! routines count as reading and changing every global. Globals that
//! interrupt code can reach, volatile ones and those named in inline
//! assembler stay in memory.
//!
//! Debug info: a shadow variable with the global's name and type in the
//! function's scope follows the promoted value (the debugger finds it
//! before the global), so a breakpoint never shows the stale memory copy.

use std::collections::HashMap;

use super::callgraph::CallGraph;
use crate::*;

/// The name the debugger knows a global by (static locals carry a
/// numeric suffix in IR: `f.x.2`).
fn source_name(n: &str) -> &str {
    match n.rsplit_once('.') {
        Some((a, b)) if !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()) => a,
        _ => n,
    }
}

/// Calls to these externs touch no program global (the runtime), except
/// USR (it runs any code) and the exit (the memory must be up to date
/// when the program stops: the debugger and the BASIC oracle read it).
fn runtime(sym: &str) -> bool {
    sym.starts_with("__zxc_") && sym != "__zxc_usr" && sym != "__zxc_exit"
}

/// Returns the number of (function, global) promotions.
pub fn run(m: &mut Module) -> usize {
    let ng = m.globals.len();
    let nf = m.functions.len();
    let gidx: HashMap<String, usize> = m.globals.iter().enumerate().map(|(i, g)| (g.name.clone(), i)).collect();
    let fidx: HashMap<String, usize> = m.functions.iter().enumerate().map(|(i, f)| (f.name.clone(), i)).collect();
    let ext: HashMap<String, String> = m.externs.iter().map(|e| (e.name.clone(), e.symbol.clone())).collect();
    // Candidates: scalars accessed whole with one type, address never
    // escaping, not volatile, defined here.
    let mut ok: Vec<bool> = m.globals.iter().map(|g| !g.volatile && !g.external && !g.konst && matches!(g.size, 1 | 2 | 4)).collect();
    let mut gty: Vec<Option<Ty>> = vec![None; ng];
    // Direct reads and writes per function.
    let mut reads: Vec<Vec<bool>> = vec![vec![false; ng]; nf];
    let mut writes: Vec<Vec<bool>> = vec![vec![false; ng]; nf];
    // Unknown effects: inline asm, assembler routines, indirect calls.
    let mut unknown = vec![false; nf];
    let mut asm_ids: Vec<String> = Vec::new();
    for (fi, f) in m.functions.iter().enumerate() {
        let mut addr: HashMap<Value, usize> = HashMap::new();
        for b in &f.blocks {
            for i in &b.insts {
                if let (Some(r), Op::Addr(n, off)) = (i.res, &i.op)
                    && let Some(&g) = gidx.get(n)
                {
                    if *off != 0 {
                        ok[g] = false;
                    }
                    addr.insert(r, g);
                }
            }
        }
        let mut note = |g: usize, t: Ty, ok: &mut Vec<bool>| match gty[g] {
            None => gty[g] = Some(t),
            Some(x) if x != t => ok[g] = false,
            _ => {}
        };
        for b in &f.blocks {
            for i in &b.insts {
                match &i.op {
                    Op::Load(p, vol) if addr.contains_key(p) => {
                        let g = addr[p];
                        if *vol {
                            ok[g] = false;
                        }
                        note(g, f.ty(i.res.unwrap()), &mut ok);
                        reads[fi][g] = true;
                    }
                    Op::Store(p, v, vol) if addr.contains_key(p) => {
                        let g = addr[p];
                        if *vol {
                            ok[g] = false;
                        }
                        note(g, f.ty(*v), &mut ok);
                        writes[fi][g] = true;
                        if let Some(&g2) = addr.get(v) {
                            ok[g2] = false;
                        }
                    }
                    Op::Addr(..) | Op::DbgValue(..) => {}
                    op => {
                        for u in op.uses() {
                            if let Some(&g) = addr.get(&u) {
                                ok[g] = false;
                            }
                        }
                        match op {
                            Op::Asm(t) => {
                                unknown[fi] = true;
                                asm_ids.extend(t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')).map(str::to_string));
                            }
                            Op::Call(Callee::Indirect(_), _) => unknown[fi] = true,
                            Op::Call(Callee::Direct(n), _) if !fidx.contains_key(n) && !ext.get(n).is_some_and(|s| runtime(s)) => {
                                unknown[fi] = true;
                            }
                            _ => {}
                        }
                    }
                }
            }
            for u in b.term.uses() {
                if let Some(&g) = addr.get(&u) {
                    ok[g] = false;
                }
            }
        }
    }
    for (g, gl) in m.globals.iter().enumerate() {
        if asm_ids.iter().any(|s| *s == gl.symbol || *s == gl.name) {
            ok[g] = false;
        }
        match gty[g] {
            Some(t) if t.bytes() == gl.size => {}
            Some(_) => ok[g] = false,
            None => ok[g] = false,
        }
    }
    // Transitive effects over the call graph.
    let cg = CallGraph::new(m);
    let mut unk = unknown.clone();
    let mut rd = reads.clone();
    let mut wr = writes.clone();
    loop {
        let mut changed = false;
        for f in 0..nf {
            for &c in &cg.callees[f] {
                if unk[c] && !unk[f] {
                    unk[f] = true;
                    changed = true;
                }
                for g in 0..ng {
                    if rd[c][g] && !rd[f][g] {
                        rd[f][g] = true;
                        changed = true;
                    }
                    if wr[c][g] && !wr[f][g] {
                        wr[f][g] = true;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    // Interrupt code (and everything it reaches) keeps its globals in
    // memory.
    for (i, f) in m.functions.iter().enumerate() {
        if f.attrs.interrupt {
            let r = cg.reachable(i);
            for (k, reach) in r.iter().enumerate() {
                if *reach {
                    for g in 0..ng {
                        if reads[k][g] || writes[k][g] {
                            ok[g] = false;
                        }
                    }
                    if unknown[k] {
                        ok.iter_mut().for_each(|x| *x = false);
                    }
                }
            }
        }
    }
    let mut count = 0;
    for fi in 0..nf {
        let cands: Vec<usize> = (0..ng).filter(|&g| ok[g] && (reads[fi][g] || writes[fi][g])).collect();
        if cands.is_empty() {
            continue;
        }
        // Effects of each call site: (reads g, writes g).
        let effect = |op: &Op, g: usize| -> (bool, bool) {
            match op {
                Op::Asm(_) | Op::Call(Callee::Indirect(_), _) => (true, true),
                Op::Call(Callee::Direct(n), _) => match fidx.get(n) {
                    // The callee's frames show the global's memory to a
                    // debugger: always up to date there.
                    Some(&c) => (true, unk[c] || wr[c][g]),
                    None => match ext.get(n).map(String::as_str) {
                        Some("__zxc_exit") => (true, false),
                        Some(s) if runtime(s) => (false, false),
                        _ => (true, true),
                    },
                },
                _ => (false, false),
            }
        };
        let f = &m.functions[fi];
        let depth = super::loops::Loops::new(f).depth;
        let mut chosen = Vec::new();
        for &g in &cands {
            // Worth it: each access saved (weighted by loop depth) against
            // the copies in and out (a copy costs about two accesses):
            // in at entry, out before each call that may read it (any
            // compiled function: its frame shows memory to a debugger),
            // back in after each that may write it, out at returns.
            let w = |bi: usize| 8u64.pow(depth[bi].min(4));
            let (mut benefit, mut cost) = (0u64, 2u64);
            for (bi, b) in f.blocks.iter().enumerate() {
                for i in &b.insts {
                    if let Op::Addr(n, _) = &i.op
                        && gidx.get(n) == Some(&g)
                    {
                        benefit += w(bi);
                    }
                    let (r, wr) = effect(&i.op, g);
                    cost += 2 * w(bi) * (u64::from(r || wr) + u64::from(wr));
                }
                if writes[fi][g] && matches!(b.term, Term::Ret(_)) {
                    cost += 2 * w(bi);
                }
            }
            // A global only written here saves little (stores become
            // moves) for a register held throughout.
            if !reads[fi][g] {
                benefit /= 2;
            }
            if benefit > cost {
                chosen.push(g);
            }
        }
        if chosen.is_empty() {
            continue;
        }
        let per: Vec<Vec<Vec<(bool, bool)>>> = m.functions[fi]
            .blocks
            .iter()
            .map(|b| b.insts.iter().map(|i| chosen.iter().map(|&g| effect(&i.op, g)).collect()).collect())
            .collect();
        let globals: Vec<Promoted> =
            chosen.iter().map(|&g| (m.globals[g].name.clone(), gty[g].unwrap(), m.globals[g].dbg, wr[fi][g] || writes[fi][g])).collect();
        let f = &mut m.functions[fi];
        promote(f, &globals, &per);
        count += chosen.len();
    }
    count
}

/// A global promoted in one function: name, type, debug type, written there.
type Promoted = (String, Ty, Option<(TypeId, Loc)>, bool);

/// Rewrite `f`: each global in `gs` (name, type, debug type, written
/// here) lives in a new slot; `eff[block][inst][k]` says whether that
/// instruction reads / writes global `k`.
fn promote(f: &mut Function, gs: &[Promoted], eff: &[Vec<Vec<(bool, bool)>>]) {
    let slots: Vec<SlotId> = gs
        .iter()
        .map(|(name, t, _, _)| {
            f.slots.push(Slot { size: t.bytes(), align: 1, name: name.clone(), param: None });
            SlotId(f.slots.len() as u32 - 1)
        })
        .collect();
    let floc = f.loc;
    // Shadow variables.
    let vars: Vec<Option<VarId>> = gs
        .iter()
        .map(|(name, _, dbg, _)| {
            dbg.map(|(ty, l)| f.add_var(DbgVar { name: source_name(name).to_string(), ty, scope: 0, line: l.line, param: None }))
        })
        .collect();
    let gidx: HashMap<&str, usize> = gs.iter().enumerate().map(|(k, g)| (g.0.as_str(), k)).collect();
    let mk = |f: &mut Function, op: Op, t: Option<Ty>, loc: Loc, scope: u32| -> Inst {
        let res = t.map(|t| f.new_value(t));
        Inst { res, op, loc, scope }
    };
    // Copy global k into its slot / back.
    let load_in = |f: &mut Function, k: usize, loc: Loc, scope: u32, out: &mut Vec<Inst>| {
        let a = mk(f, Op::Addr(gs[k].0.clone(), 0), Some(Ty::Ptr), loc, scope);
        let v = mk(f, Op::Load(a.res.unwrap(), false), Some(gs[k].1), loc, scope);
        let s = mk(f, Op::SlotAddr(slots[k]), Some(Ty::Ptr), loc, scope);
        let st = mk(f, Op::Store(s.res.unwrap(), v.res.unwrap(), false), None, loc, scope);
        out.extend([a, v, s, st]);
    };
    let write_out = |f: &mut Function, k: usize, loc: Loc, scope: u32, out: &mut Vec<Inst>| {
        let s = mk(f, Op::SlotAddr(slots[k]), Some(Ty::Ptr), loc, scope);
        let v = mk(f, Op::Load(s.res.unwrap(), false), Some(gs[k].1), loc, scope);
        let a = mk(f, Op::Addr(gs[k].0.clone(), 0), Some(Ty::Ptr), loc, scope);
        let st = mk(f, Op::Store(a.res.unwrap(), v.res.unwrap(), false), None, loc, scope);
        out.extend([s, v, a, st]);
    };
    let nb = f.blocks.len();
    for (bi, eff) in eff.iter().enumerate().take(nb) {
        let insts = std::mem::take(&mut f.blocks[bi].insts);
        let mut out: Vec<Inst> = Vec::with_capacity(insts.len() + 8);
        if bi == 0 {
            for (k, var) in vars.iter().enumerate() {
                load_in(f, k, floc, 0, &mut out);
                if let Some(v) = *var {
                    out.push(Inst { res: None, op: Op::DbgDeclare(v, slots[k]), loc: floc, scope: 0 });
                }
            }
        }
        for (ii, mut i) in insts.into_iter().enumerate() {
            if let Op::Addr(n, 0) = &i.op
                && let Some(&k) = gidx.get(n.as_str())
            {
                i.op = Op::SlotAddr(slots[k]);
                out.push(i);
                continue;
            }
            let e = &eff[ii];
            let (loc, scope) = (i.loc, i.scope);
            for (k, &(r, w)) in e.iter().enumerate() {
                if r || w {
                    write_out(f, k, loc, scope, &mut out);
                }
            }
            out.push(i);
            for (k, &(_, w)) in e.iter().enumerate() {
                if w {
                    load_in(f, k, loc, scope, &mut out);
                }
            }
        }
        if matches!(f.blocks[bi].term, Term::Ret(_)) {
            let (loc, scope) = (f.blocks[bi].term_loc, f.blocks[bi].term_scope);
            for (k, g) in gs.iter().enumerate() {
                if g.3 {
                    write_out(f, k, loc, scope, &mut out);
                }
            }
        }
        f.blocks[bi].insts = out;
    }
    super::mem2reg::promote(f, Some(&slots));
}
