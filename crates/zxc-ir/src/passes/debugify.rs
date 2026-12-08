//! Debugify (as in LLVM): give every instruction a synthetic location and
//! every value a synthetic variable with a `dbg.value`, run a pass, and
//! report any location dropped or variable lost.

use crate::*;

/// Attach synthetic locations (file 0, line = 1, 2, 3...) and variables.
/// Returns the number of lines used.
pub fn attach(m: &mut Module) -> u32 {
    if m.types.is_empty() {
        m.types.push(DbgType::Int { name: "int".into(), size: 2, signed: true });
    }
    let mut line = 0;
    for f in &mut m.functions {
        f.vars.clear();
        for b in 0..f.blocks.len() {
            let insts = std::mem::take(&mut f.blocks[b].insts);
            let mut out = Vec::new();
            for mut i in insts {
                if i.op.is_debug() {
                    continue;
                }
                line += 1;
                i.loc = Loc::new(0, line, 1);
                let res = i.res;
                out.push(i);
                if let Some(r) = res {
                    let var = f.add_var(DbgVar { name: format!("v{}", r.0), ty: 0, scope: 0, line, param: None });
                    out.push(Inst { res: None, op: Op::DbgValue(var, DbgVal::Value(r)), loc: Loc::new(0, line, 1), scope: 0 });
                }
            }
            f.blocks[b].insts = out;
            line += 1;
            f.blocks[b].term_loc = Loc::new(0, line, 1);
        }
    }
    line
}

/// Problems after a pass: instructions without a location, synthetic
/// variables with no `dbg.value` left.
pub fn check(m: &Module) -> Vec<String> {
    let mut errs = Vec::new();
    for f in &m.functions {
        let mut seen = vec![false; f.vars.len()];
        for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, i) in b.insts.iter().enumerate() {
                if i.loc.is_none() && !matches!(i.op, Op::Const(_)) {
                    errs.push(format!("@{} b{bi}[{ii}]: location dropped ({})", f.name, crate::print::inst_text(f, i)));
                }
                if let Op::DbgValue(v, _) = i.op
                    && let Some(s) = seen.get_mut(v.0 as usize)
                {
                    *s = true;
                }
            }
            if b.term_loc.is_none() {
                errs.push(format!("@{} b{bi}: terminator location dropped", f.name));
            }
        }
        for (i, s) in seen.iter().enumerate() {
            if !s {
                errs.push(format!("@{}: variable {} lost every dbg.value", f.name, f.vars[i].name));
            }
        }
    }
    errs
}
