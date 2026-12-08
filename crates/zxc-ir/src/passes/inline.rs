//! Inlining of compiled functions (C and BASIC) at their direct call
//! sites, bottom-up over the call graph (callees are inlined into first).
//!
//! A call is replaced by a copy of the callee's blocks: the calling block
//! ends in a jump to the copy's entry with the arguments, every `ret`
//! jumps to a continuation block whose parameter is the result. The
//! copy's slots, values, variables and scopes become the caller's; its
//! scopes hang under a new scope marked `inlined` (callee name and call
//! location), which the debug info turns into an inline site: the callee
//! shows as a frame of its own in the call stack, its variables in it.
//!
//! What is inlined (speed): a function called once that can then be
//! removed (file-local, address never taken, not named by assembler) and
//! the tiniest bodies, always (they do not grow the code); small
//! functions (`SMALL`), and middling ones (`IN_LOOP`) called inside
//! loops, while the program grows by at most `GROWTH_PCT` per cent
//! (at least `GROWTH_MIN` instructions; Swarm's 48K budget), unless the
//! function has a loop of its own (the call is little beside it). Sizes are
//! measured on cleaned-up copies (mem2reg and simplify), the program left
//! as it was. With a stored profile (`pgo.rs`) measured heat replaces the
//! loop depth: a call that grows the code is inlined only on a hot line.
//! An empty function that must stay (its address may be wanted, e.g. a
//! test's `finished()` sentinel) is never inlined. In the size profile
//! only what does not grow the code. Never: recursion, inline assembler,
//! interrupt handlers, Boriel's STDCALL/FASTCALL, zxc's own library code
//! (`zxc/...`, stepped over by the debugger). `ZXC_INLINE_LIMIT`,
//! `ZXC_INLINE_TRACE` and `ZXC_INLINE_GROWTH` are bisection and tuning
//! aids.

use std::collections::HashMap;

use super::callgraph::CallGraph;
use super::loops::Loops;
use crate::*;

/// What the pass may do.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The size profile: only inline what makes the code smaller.
    pub size: bool,
    /// Function names referenced from hand-written assembler (kept even
    /// when every call is inlined).
    pub keep: Vec<String>,
    /// A stored profile (`pgo.rs`): only calls on hot lines may grow the
    /// code.
    pub profile: Option<std::sync::Arc<super::pgo::Profile>>,
}

/// Functions of at most this many instructions are always inlined
/// (speed).
const SMALL: usize = 12;
/// Inside a loop, functions up to this size.
const IN_LOOP: usize = 40;
/// In the size profile: bodies this small are never bigger than the call.
const TINY: usize = 3;
/// A caller does not grow beyond this many instructions by inlining.
const CALLER_MAX: usize = 1500;
/// Copies that grow the code: at most this many percent of the program
/// (a program at the edge of its memory is a big one), and at least
/// `GROWTH_MIN` instructions in all.
const GROWTH_PCT: usize = 2;
const GROWTH_MIN: usize = 48;

/// Instructions that cost code (debug markers excluded), terminators
/// included.
pub fn size(f: &Function) -> usize {
    f.blocks.iter().map(|b| b.insts.iter().filter(|i| !i.op.is_debug()).count() + 1).sum()
}

/// The size of `f` after mem2reg and simplification (of a copy), and
/// whether it is then empty.
fn cleaned_size(f: &Function) -> (usize, bool) {
    let mut c = f.clone();
    super::simplify::remove_unreachable(&mut c);
    super::mem2reg::run(&mut c);
    super::simplify::run(&mut c);
    (size(&c), empty(&c))
}

/// Nothing but a return.
fn empty(f: &Function) -> bool {
    f.blocks.len() == 1 && f.blocks[0].insts.iter().all(|i| i.op.is_debug()) && matches!(f.blocks[0].term, Term::Ret(None))
}

fn eligible(m: &Module, g: &Function, recursive: bool) -> bool {
    let lib = m.files.get(g.loc.file as usize).is_some_and(|x| x.path.starts_with("zxc/"));
    !recursive
        && !g.blocks.is_empty()
        && g.attrs.conv == CallConv::Default
        && !g.attrs.interrupt
        && !g.attrs.noinline
        && !g.has_asm()
        && !lib
        && g.slots.iter().all(|s| s.param.is_none())
}

/// Inline what pays. Returns the number of call sites inlined.
pub fn run(m: &mut Module, o: &Options) -> usize {
    let cg = CallGraph::new(m);
    let n = m.functions.len();
    // Direct calls of each function in the whole module.
    let mut calls = vec![0usize; n];
    for f in &m.functions {
        for b in &f.blocks {
            for i in &b.insts {
                if let Op::Call(Callee::Direct(c), _) = &i.op
                    && let Some(k) = cg.index(c)
                {
                    calls[k] += 1;
                }
            }
        }
    }
    let had_calls: Vec<bool> = calls.iter().map(|&c| c > 0).collect();
    let removable: Vec<bool> = (0..n)
        .map(|k| {
            let f = &m.functions[k];
            f.attrs.internal && !cg.address_taken[k] && f.name != "main" && !o.keep.iter().any(|x| *x == f.name || *x == f.symbol)
        })
        .collect();
    let ok: Vec<bool> = (0..n).map(|k| eligible(m, &m.functions[k], cg.recursive[k])).collect();
    // A function with a loop of its own: its call costs little beside the
    // loop, so a copy that grows the code is not worth it (bench c/print's
    // putu: +79 bytes and 0.3% slower; c/fill's copy: +23 bytes for 0.1%).
    let looped: Vec<bool> =
        m.functions.iter().map(|g| !g.blocks.is_empty() && Loops::new(g).depth.iter().any(|&d| d > 0)).collect();
    // Bottom-up: callees first.
    let mut order = Vec::with_capacity(n);
    let mut state = vec![0u8; n];
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some((k, i)) = stack.pop() {
            if i < cg.callees[k].len() {
                stack.push((k, i + 1));
                let c = cg.callees[k][i];
                if state[c] == 0 {
                    state[c] = 1;
                    stack.push((c, 0));
                }
            } else {
                state[k] = 2;
                order.push(k);
            }
        }
    }
    let mut total = 0;
    // Sizes after clean-up (mem2reg and simplification of a copy: the
    // functions themselves, and the bodies copied, stay as they are; the
    // pipeline cleans the callers up afterwards).
    // (Emptiness too: BASIC's `SUB f / END SUB` is a jump to its return
    // until simplified.)
    let (mut sizes, empties): (Vec<usize>, Vec<bool>) = (0..n)
        .map(|k| if ok[k] { cleaned_size(&m.functions[k]) } else { (size(&m.functions[k]), empty(&m.functions[k])) })
        .unzip();
    // Copies that grow the program (a function that stays, more than a
    // tiny body) share a budget: a part of the program's size.
    // Experiments: ZXC_INLINE_GROWTH=percent.
    let pct: usize = std::env::var("ZXC_INLINE_GROWTH").ok().and_then(|s| s.parse().ok()).unwrap_or(GROWTH_PCT);
    let budget = (sizes.iter().sum::<usize>() * pct / 100).max(GROWTH_MIN.min(pct * 1000));
    let mut growth = 0usize;
    // Bisecting a miscompile: ZXC_INLINE_LIMIT=n stops after n call sites
    // (ZXC_INLINE_TRACE=1 lists them on standard error).
    let limit: usize = std::env::var("ZXC_INLINE_LIMIT").ok().and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
    let trace = std::env::var_os("ZXC_INLINE_TRACE").is_some();
    for &fi in &order {
        if !m.functions[fi].blocks.is_empty() && m.functions[fi].has_asm() {
            continue;
        }
        loop {
            let f = &m.functions[fi];
            let lp = Loops::new(f);
            // The first call site worth inlining.
            let mut pick = None;
            'find: for (bi, b) in f.blocks.iter().enumerate() {
                for (ii, inst) in b.insts.iter().enumerate() {
                    let Op::Call(Callee::Direct(c), args) = &inst.op else { continue };
                    let Some(gi) = cg.index(c) else { continue };
                    if gi == fi || !ok[gi] {
                        continue;
                    }
                    let g = &m.functions[gi];
                    // 128K banking (M8): a function placed in a bank is
                    // not copied out of it (it is there to leave main
                    // memory or another bank free).
                    if g.attrs.section.starts_with("bank") && g.attrs.section != f.attrs.section {
                        continue;
                    }
                    if g.params.len() != args.len() || inst.res.map(|r| f.ty(r)) != g.ret.filter(|_| inst.res.is_some()) {
                        continue;
                    }
                    let gs = sizes[gi];
                    if sizes[fi] + gs > CALLER_MAX {
                        continue;
                    }
                    let once = removable[gi] && calls[gi] == 1;
                    // An empty function that stays (a hook, or a place for
                    // a breakpoint or a test harness to stop): its calls
                    // stay too.
                    if !removable[gi] && empties[gi] {
                        continue;
                    }
                    let deep = lp.depth.get(bi).copied().unwrap_or(0) > 0;
                    let grows = !once && gs > TINY;
                    // With a profile, measured heat replaces the loop
                    // depth: only calls on hot lines grow the code.
                    let worth = !looped[gi]
                        && match &o.profile {
                            Some(p) => {
                                let file = m.files.get(inst.loc.file as usize).map_or("", |x| x.path.as_str());
                                p.hot(p.line(file, inst.loc.line)) && gs <= IN_LOOP
                            }
                            None => gs <= SMALL || (deep && gs <= IN_LOOP),
                        };
                    let want = if o.size { !grows } else { !grows || (worth && growth + gs <= budget) };
                    if want {
                        if grows {
                            growth += gs;
                        }
                        pick = Some((bi, ii, gi));
                        break 'find;
                    }
                }
            }
            let Some((bi, ii, gi)) = pick else { break };
            if total >= limit {
                break;
            }
            if trace {
                eprintln!("inline {}: {} into {} (b{bi})", total + 1, m.functions[gi].name, m.functions[fi].name);
            }
            let g = m.functions[gi].clone();
            inline_at(&mut m.functions[fi], BlockId(bi as u32), ii, &g);
            // (An estimate: the call goes, the body comes.)
            sizes[fi] = (sizes[fi] + sizes[gi]).saturating_sub(1);
            total += 1;
            // The copy's calls are new call sites.
            calls[gi] -= 1;
            for b in &g.blocks {
                for i in &b.insts {
                    if let Op::Call(Callee::Direct(c), _) = &i.op
                        && let Some(k) = cg.index(c)
                    {
                        calls[k] += 1;
                    }
                }
            }
        }
    }
    // Functions no longer called.
    if total > 0 {
        let cg2 = CallGraph::new(m);
        let mut called = vec![false; m.functions.len()];
        for f in &m.functions {
            for b in &f.blocks {
                for i in &b.insts {
                    if let Op::Call(Callee::Direct(c), _) = &i.op
                        && let Some(k) = cg2.index(c)
                    {
                        called[k] = true;
                    }
                }
            }
        }
        // (Only functions that had calls: one never called stays, as
        // before.)
        let mut k = 0;
        m.functions.retain(|_| {
            let drop = removable[k] && !called[k] && had_calls[k];
            k += 1;
            !drop
        });
    }
    total
}

/// Replace the call at `f.blocks[b].insts[at]` by a copy of `g`.
pub fn inline_at(f: &mut Function, b: BlockId, at: usize, g: &Function) {
    let call = f.blocks[b.0 as usize].insts[at].clone();
    let Op::Call(_, args) = &call.op else { return };
    let args = args.clone();
    // Scopes: the inline scope under the call's, the callee's under it.
    let site = f.scopes.len() as u32;
    f.scopes.push(IrScope { parent: Some(call.scope), inlined: Some((g.name.clone(), call.loc)) });
    let mut smap = vec![site; g.scopes.len().max(1)];
    for (k, sc) in g.scopes.iter().enumerate().skip(1) {
        let parent = sc.parent.map_or(site, |p| smap.get(p as usize).copied().unwrap_or(site));
        smap[k] = f.scopes.len() as u32;
        f.scopes.push(IrScope { parent: Some(parent), inlined: sc.inlined.clone() });
    }
    let ms = |s: u32| smap.get(s as usize).copied().unwrap_or(site);
    // Slots and variables.
    let slot0 = f.slots.len() as u32;
    for s in &g.slots {
        f.slots.push(s.clone());
    }
    let var0 = f.vars.len() as u32;
    for v in &g.vars {
        f.vars.push(DbgVar { name: v.name.clone(), ty: v.ty, scope: ms(v.scope), line: v.line, param: None });
    }
    // Values.
    let vmap: Vec<Value> = g.vtypes.iter().map(|&t| f.new_value(t)).collect();
    let mv = |v: Value| vmap[v.0 as usize];
    // Blocks: the continuation first, then the copies.
    let cont = f.add_block();
    let res_param = call.res.map(|r| {
        let p = f.new_value(f.ty(r));
        f.blocks[cont.0 as usize].params.push(p);
        p
    });
    let bmap: Vec<BlockId> = g.blocks.iter().map(|_| f.add_block()).collect();
    for (k, gb) in g.blocks.iter().enumerate() {
        let mut nb = gb.clone();
        for p in &mut nb.params {
            *p = mv(*p);
        }
        for i in &mut nb.insts {
            i.op.map_uses(&mut |v| mv(v));
            if let Some(r) = &mut i.res {
                *r = mv(*r);
            }
            i.scope = ms(i.scope);
            match &mut i.op {
                Op::SlotAddr(s) => s.0 += slot0,
                Op::DbgDeclare(v, s) => {
                    v.0 += var0;
                    s.0 += slot0;
                }
                Op::DbgValue(v, _) => v.0 += var0,
                _ => {}
            }
        }
        nb.term.map_uses(&mut |v| mv(v));
        nb.term_scope = ms(nb.term_scope);
        for t in nb.term.targets_mut() {
            t.block = bmap[t.block.0 as usize];
        }
        if let Term::Ret(r) = &nb.term {
            let args = match (r, res_param) {
                (Some(v), Some(_)) => vec![*v],
                _ => vec![],
            };
            nb.term = Term::Br(Target::new(cont, args));
        }
        f.blocks[bmap[k].0 as usize] = nb;
    }
    // Split the calling block.
    let blk = &mut f.blocks[b.0 as usize];
    let rest: Vec<Inst> = blk.insts.split_off(at + 1);
    blk.insts.pop();
    let term = std::mem::replace(&mut blk.term, Term::Br(Target::new(bmap[0], args)));
    let (tl, ts) = (blk.term_loc, blk.term_scope);
    blk.term_loc = call.loc;
    blk.term_scope = call.scope;
    let c = &mut f.blocks[cont.0 as usize];
    c.insts = rest;
    c.term = term;
    c.term_loc = tl;
    c.term_scope = ts;
    // Uses of the call's result take the continuation's parameter.
    if let (Some(r), Some(p)) = (call.res, res_param) {
        let map: HashMap<Value, Value> = [(r, p)].into_iter().collect();
        f.replace_uses(&|v| *map.get(&v).unwrap_or(&v));
    }
}
