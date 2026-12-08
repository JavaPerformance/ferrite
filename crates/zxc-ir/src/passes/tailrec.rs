//! Tail recursion as a loop: `return f(args)` inside `f` becomes a jump
//! back to the top of `f` with the arguments as the new parameters (no
//! call, no frame, no return). The entry block's work moves to a new
//! header block whose parameters are the function's parameters; the entry
//! jumps there with the real ones.
//!
//! Only functions without frame memory whose address is taken (every
//! slot promoted): a recursive call would get fresh slots, the loop
//! reuses them. The debugger then shows one frame for the whole chain of
//! calls, with the values of the innermost (never another call's).

use std::collections::HashMap;

use crate::*;

/// Returns the number of calls turned into jumps.
pub fn run(f: &mut Function) -> usize {
    if f.blocks.is_empty()
        || f.has_asm()
        || f.attrs.interrupt
        || f.attrs.conv != CallConv::Default
        || f.slots.iter().any(|s| s.param.is_some())
        || f.blocks.iter().any(|b| b.insts.iter().any(|i| matches!(i.op, Op::SlotAddr(_))))
    {
        return 0;
    }
    // Tail calls: `%r = call f(args)`, then only debug markers, then
    // `ret %r` (or `ret` for a function without a result).
    let mut sites: Vec<(usize, usize)> = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        let Some(k) = b.insts.iter().rposition(|i| !i.op.is_debug()) else { continue };
        let i = &b.insts[k];
        let Op::Call(Callee::Direct(name), args) = &i.op else { continue };
        if *name != f.name || args.len() != f.params.len() {
            continue;
        }
        let ok = match (&b.term, i.res) {
            (Term::Ret(Some(v)), Some(r)) => *v == r,
            (Term::Ret(None), None) => f.ret.is_none(),
            _ => false,
        };
        // Debug markers after the call must not name its result.
        let later_ok = b.insts[k + 1..].iter().all(|x| !x.op.uses().iter().any(|u| Some(*u) == i.res));
        if ok && later_ok {
            sites.push((bi, k));
        }
    }
    if sites.is_empty() {
        return 0;
    }
    // The new header: the entry's parameters, instructions and terminator.
    let header = f.add_block();
    let old: Vec<Value> = f.blocks[0].params.clone();
    let new: Vec<Value> = old.iter().map(|&p| f.new_value(f.ty(p))).collect();
    let map: HashMap<Value, Value> = old.iter().copied().zip(new.iter().copied()).collect();
    f.replace_uses(&|v| *map.get(&v).unwrap_or(&v));
    let entry = &mut f.blocks[0];
    let insts = std::mem::take(&mut entry.insts);
    let term = std::mem::replace(&mut entry.term, Term::Br(Target::new(header, old.clone())));
    let (tl, ts) = (entry.term_loc, entry.term_scope);
    let h = &mut f.blocks[header.0 as usize];
    h.params = new;
    h.insts = insts;
    h.term = term;
    h.term_loc = tl;
    h.term_scope = ts;
    // Branches back to the entry (none in well-formed code) now reach the
    // header.
    for (bi, b) in f.blocks.iter_mut().enumerate() {
        if bi == 0 {
            continue;
        }
        for t in b.term.targets_mut() {
            if t.block == BlockId(0) {
                t.block = header;
            }
        }
    }
    let n = sites.len();
    for (bi, k) in sites {
        let b = &mut f.blocks[bi];
        let call = b.insts.remove(k);
        let Op::Call(_, args) = call.op else { unreachable!() };
        b.term = Term::Br(Target::new(header, args));
        b.term_loc = call.loc;
        b.term_scope = call.scope;
    }
    n
}
