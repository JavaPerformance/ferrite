//! The IR verifier: structure, types, SSA dominance, debug references. Run
//! after every pass in tests.

use crate::passes::cfg::Dom;
use crate::*;

/// Check a whole module. Returns every problem found.
pub fn module(m: &Module) -> Result<(), Vec<String>> {
    let mut errs = Vec::new();
    let mut names = std::collections::HashSet::new();
    for n in m.globals.iter().map(|g| &g.name).chain(m.functions.iter().map(|f| &f.name)).chain(m.externs.iter().map(|e| &e.name)) {
        if !names.insert(n.clone()) {
            errs.push(format!("@{n} is defined twice"));
        }
    }
    for g in &m.globals {
        if let Some(init) = &g.init {
            let n: u32 = init.iter().map(|i| i.size() as u32).sum();
            if n != g.size as u32 {
                errs.push(format!("@{}: initialiser is {n} bytes, size is {}", g.name, g.size));
            }
            for i in init {
                if let Init::Addr(s, _) = i
                    && !m.has_symbol(s)
                {
                    errs.push(format!("@{}: initialiser refers to unknown @{s}", g.name));
                }
            }
        }
        if let Some((t, _)) = g.dbg
            && t as usize >= m.types.len()
        {
            errs.push(format!("@{}: debug type {t} out of range", g.name));
        }
    }
    for f in &m.functions {
        if let Err(e) = function(m, f) {
            errs.extend(e.into_iter().map(|e| format!("@{}: {e}", f.name)));
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// Check one function in its module.
pub fn function(m: &Module, f: &Function) -> Result<(), Vec<String>> {
    let mut errs: Vec<String> = Vec::new();
    let nb = f.blocks.len();
    if nb == 0 {
        return Err(vec!["no blocks".into()]);
    }
    let nv = f.vtypes.len();
    // Definitions.
    let mut defined = vec![false; nv];
    let mut def = |v: Value, errs: &mut Vec<String>| {
        if v.0 as usize >= nv {
            errs.push(format!("%{} has no type", v.0));
        } else if defined[v.0 as usize] {
            errs.push(format!("%{} is defined twice", v.0));
        } else {
            defined[v.0 as usize] = true;
        }
    };
    for b in &f.blocks {
        for &p in &b.params {
            def(p, &mut errs);
        }
        for i in &b.insts {
            if let Some(r) = i.res {
                def(r, &mut errs);
            }
        }
    }
    if !errs.is_empty() {
        return Err(errs);
    }
    // Entry.
    let entry_tys: Vec<Ty> = f.blocks[0].params.iter().map(|&p| f.ty(p)).collect();
    if entry_tys != f.params {
        errs.push(format!("entry parameters {entry_tys:?} do not match the signature {:?}", f.params));
    }
    let preds = f.predecessors();
    if !preds[0].is_empty() {
        errs.push("the entry block has predecessors".into());
    }
    let dom = Dom::new(f);
    let defs = f.def_sites();
    let ty = |v: Value| f.vtypes.get(v.0 as usize).copied();
    // Is value `v` available at (block b, position i)? i = insts.len() for
    // the terminator.
    let avail = |v: Value, b: BlockId, i: usize| -> bool {
        let Some(Some((db, di))) = defs.get(v.0 as usize) else { return false };
        if !dom.reachable(b) {
            return true;
        }
        if *db == b {
            return *di == usize::MAX || *di < i;
        }
        dom.dominates(*db, b)
    };
    for (bi, b) in f.blocks.iter().enumerate() {
        let bid = BlockId(bi as u32);
        let at = |i: usize| format!("b{bi}[{i}]");
        for (ii, inst) in b.insts.iter().enumerate() {
            for u in inst.op.uses() {
                if !avail(u, bid, ii) {
                    errs.push(format!("{}: %{} is used where it is not defined (or not dominated)", at(ii), u.0));
                }
            }
            if inst.scope as usize >= f.scopes.len() {
                errs.push(format!("{}: scope {} out of range", at(ii), inst.scope));
            }
            let rt = inst.res.and_then(ty);
            if let Err(e) = check_op(m, f, &inst.op, rt) {
                errs.push(format!("{}: {e} ({})", at(ii), crate::print::inst_text(f, inst)));
            }
        }
        let tn = b.insts.len();
        for u in b.term.uses() {
            if !avail(u, bid, tn) {
                errs.push(format!("b{bi} terminator: %{} is used where it is not defined", u.0));
            }
        }
        for t in b.term.targets() {
            if t.block.0 as usize >= nb {
                errs.push(format!("b{bi}: branch to missing b{}", t.block.0));
                continue;
            }
            if t.block.0 == 0 {
                errs.push(format!("b{bi}: branch to the entry block"));
            }
            let ps = &f.blocks[t.block.0 as usize].params;
            if ps.len() != t.args.len() {
                errs.push(format!("b{bi}: b{} takes {} arguments, {} given", t.block.0, ps.len(), t.args.len()));
            } else {
                for (a, p) in t.args.iter().zip(ps) {
                    if ty(*a) != ty(*p) {
                        errs.push(format!("b{bi}: argument %{} for b{} has the wrong type", a.0, t.block.0));
                    }
                }
            }
        }
        match &b.term {
            Term::CondBr(c, ..) if ty(*c) != Some(Ty::I1) => errs.push(format!("b{bi}: condbr on a non-i1 value")),
            Term::Switch(v, ..) if !ty(*v).is_some_and(|t| t.is_int() && t != Ty::I1) => {
                errs.push(format!("b{bi}: switch on a non-integer"))
            }
            Term::Ret(v) if v.and_then(ty) != f.ret => {
                errs.push(format!("b{bi}: ret type does not match the function's"));
            }
            _ => {}
        }
        if b.term_scope as usize >= f.scopes.len() {
            errs.push(format!("b{bi}: terminator scope out of range"));
        }
    }
    for (i, v) in f.vars.iter().enumerate() {
        if v.scope as usize >= f.scopes.len() {
            errs.push(format!("!{i}: scope out of range"));
        }
        if v.ty as usize >= m.types.len() {
            errs.push(format!("!{i}: debug type {} out of range", v.ty));
        }
    }
    for (i, s) in f.scopes.iter().enumerate().skip(1) {
        if s.parent.is_none_or(|p| p as usize >= i) {
            errs.push(format!("scope {i}: its parent must be an earlier scope"));
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

fn check_op(m: &Module, f: &Function, op: &Op, rt: Option<Ty>) -> Result<(), String> {
    let ty = |v: &Value| f.vtypes[v.0 as usize];
    let int = |t: Ty| matches!(t, Ty::I8 | Ty::I16 | Ty::I32);
    let need = |c: bool, m: &str| if c { Ok(()) } else { Err(m.to_string()) };
    match op {
        Op::Const(_) => need(rt.is_some_and(|t| t.is_int() || t == Ty::Ptr), "const needs an integer or ptr type"),
        Op::Addr(n, _) => {
            need(rt == Some(Ty::Ptr), "addr gives ptr")?;
            need(m.has_symbol(n), &format!("unknown symbol @{n}"))
        }
        Op::SlotAddr(s) => {
            need(rt == Some(Ty::Ptr), "slotaddr gives ptr")?;
            need((s.0 as usize) < f.slots.len(), "slot out of range")
        }
        Op::Bin(o, a, b) => {
            let t = ty(a);
            need(t == ty(b) && Some(t) == rt, "operands and result must have one type")?;
            let ok = int(t) || (t == Ty::I1 && matches!(o, BinOp::And | BinOp::Or | BinOp::Xor));
            need(ok, "arithmetic needs integers")
        }
        Op::Un(_, a) => need(Some(ty(a)) == rt && (int(ty(a)) || ty(a) == Ty::I1), "neg/not: integer operand and result"),
        Op::Cmp(_, a, b) => {
            need(rt == Some(Ty::I1), "cmp gives i1")?;
            need(ty(a) == ty(b) && (int(ty(a)) || ty(a) == Ty::Ptr || ty(a) == Ty::I1), "cmp operands must have one type")
        }
        Op::Cast(c, a) => {
            let (from, to) = (ty(a), rt.ok_or("cast without result")?);
            let ok = match c {
                CastOp::Zext | CastOp::Sext => from.is_int() && to.is_int() && from.bits() < to.bits() && to != Ty::I1,
                CastOp::Trunc => from.is_int() && to.is_int() && from.bits() > to.bits(),
                CastOp::PtrToInt => from == Ty::Ptr && to == Ty::I16,
                CastOp::IntToPtr => from == Ty::I16 && to == Ty::Ptr,
            };
            need(ok, &format!("bad {} from {from} to {to}", c.name()))
        }
        Op::PtrAdd(p, n) => need(ty(p) == Ty::Ptr && ty(n) == Ty::I16 && rt == Some(Ty::Ptr), "ptradd ptr, i16 -> ptr"),
        Op::Select(c, a, b) => need(ty(c) == Ty::I1 && ty(a) == ty(b) && Some(ty(a)) == rt, "select i1, T, T -> T"),
        Op::Load(p, _) => need(ty(p) == Ty::Ptr && rt.is_some_and(|t| t != Ty::I1), "load from a ptr, not i1"),
        Op::Store(p, v, _) => need(ty(p) == Ty::Ptr && ty(v) != Ty::I1, "store to a ptr, not i1"),
        Op::Call(Callee::Direct(n), args) => {
            let sig = m.sig(n).ok_or_else(|| format!("call to unknown @{n}"))?;
            let at: Vec<Ty> = args.iter().map(ty).collect();
            need(at == sig.params, &format!("arguments {at:?} do not match @{n}{:?}", sig.params))?;
            need(rt.is_none() || rt == sig.ret, "result type does not match the callee")
        }
        Op::Call(Callee::Indirect(p), _) => need(ty(p) == Ty::Ptr, "indirect call through a non-ptr"),
        Op::Intrinsic(i, args) => {
            let (ps, r) = i.signature();
            let at: Vec<Ty> = args.iter().map(ty).collect();
            need(at == ps, &format!("{} takes {ps:?}", i.name()))?;
            need(rt.is_none() || rt == r, "intrinsic result type")
        }
        Op::DbgValue(v, _) => need((v.0 as usize) < f.vars.len(), "variable out of range"),
        Op::DbgDeclare(v, s) => need((v.0 as usize) < f.vars.len() && (s.0 as usize) < f.slots.len(), "variable or slot out of range"),
        Op::Stmt => Ok(()),
        Op::Asm(_) => need(rt.is_none_or(|t| matches!(t, Ty::I8 | Ty::I16 | Ty::I32 | Ty::Ptr)), "asm result: i8, i16, i32 or ptr"),
    }
}

#[cfg(test)]
mod tests {
    use crate::parse::module as parse;

    #[test]
    fn finds_problems() {
        let ok = "func @f(i16) -> i16 {\nb0(%0: i16):\n  %1 = add i16 %0, %0\n  ret %1\n}\n";
        assert!(super::module(&parse(ok).unwrap()).is_ok());
        let bad_ty = "func @f(i16) -> i16 {\nb0(%0: i16):\n  %1 = add i8 %0, %0\n  ret %1\n}\n";
        assert!(super::module(&parse(bad_ty).unwrap()).is_err());
        let not_dom = "func @f(i1) -> i16 {\nb0(%0: i1):\n  condbr %0, b1, b2\nb1:\n  %1 = const i16 1\n  br b2\nb2:\n  ret %1\n}\n";
        let e = super::module(&parse(not_dom).unwrap()).unwrap_err();
        assert!(e[0].contains("not defined"), "{e:?}");
        let args = "func @f() {\nb0:\n  br b1\nb1(%0: i8):\n  ret\n}\n";
        assert!(super::module(&parse(args).unwrap()).is_err());
    }
}
