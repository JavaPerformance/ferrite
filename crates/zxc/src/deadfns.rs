//! M12a: compiled functions nothing references are left out of release
//! builds (`dead-fns`; DESIGN.md "M12a decisions").
//!
//! A function stays when it is `main`, an interrupt handler, file-local
//! (`static`: the inliner already removes those it made dead), marked
//! `used` (C `__attribute__((used))` or `__used`, BASIC `#pragma
//! zxc_used`), named by hand-written assembler anywhere in the build
//! (the project's asm, the Kit's modules and its generated files, BASIC's
//! and C's inline assembler), placed by a fixed bank plan, or reached
//! from one that stays: a call, its address taken, or its address in a
//! global's initial value (callbacks, handler tables). A function whose
//! inline assembler defines a global label stays too (BASIC libraries
//! enter one SUB's ASM at a label from another's: fastplot.bas). Banking
//! stubs and
//! M11's outlining stubs are made later, from the functions that stay.
//! Debug builds keep every function (the debugger shows and calls them);
//! zx-unit's builds keep them too (its tests call functions by name).

use std::collections::{HashMap, HashSet};

use zxc_ir::{Callee, Init, Module, Op};

/// Remove the unreferenced functions; their names, in module order.
pub fn run(m: &mut Module, asm_ids: &[String], banked: &[String]) -> Vec<String> {
    let index: HashMap<&str, usize> = m.functions.iter().enumerate().map(|(i, f)| (f.name.as_str(), i)).collect();
    let n = m.functions.len();
    let ids: HashSet<&str> = asm_ids.iter().map(String::as_str).collect();
    let mut live = vec![false; n];
    let mut work = Vec::new();
    let mark = |k: usize, live: &mut Vec<bool>, work: &mut Vec<usize>| {
        if !live[k] {
            live[k] = true;
            work.push(k);
        }
    };
    for (k, f) in m.functions.iter().enumerate() {
        let a = &f.attrs;
        if f.name == "main"
            || a.interrupt
            || a.internal
            || a.used
            || f.blocks.is_empty()
            || ids.contains(f.symbol.as_str())
            || ids.contains(f.name.as_str())
            || banked.contains(&f.name)
            || defines_label(f)
        {
            mark(k, &mut live, &mut work);
        }
    }
    for g in &m.globals {
        for it in g.init.iter().flatten() {
            if let Init::Addr(s, _) = it
                && let Some(&k) = index.get(s.as_str())
            {
                mark(k, &mut live, &mut work);
            }
        }
    }
    while let Some(fi) = work.pop() {
        let mut found = Vec::new();
        for b in &m.functions[fi].blocks {
            for i in &b.insts {
                match &i.op {
                    Op::Call(Callee::Direct(c), _) | Op::Addr(c, _) => {
                        if let Some(&k) = index.get(c.as_str()) {
                            found.push(k);
                        }
                    }
                    _ => {}
                }
            }
        }
        for k in found {
            mark(k, &mut live, &mut work);
        }
    }
    let removed: Vec<String> = m.functions.iter().zip(&live).filter(|(_, l)| !**l).map(|(f, _)| f.name.clone()).collect();
    if !removed.is_empty() {
        let mut k = 0;
        m.functions.retain(|_| {
            k += 1;
            live[k - 1]
        });
    }
    removed
}

/// Inline assembler of `f` defines a global label (`name:` or `name equ`).
fn defines_label(f: &zxc_ir::Function) -> bool {
    f.blocks.iter().flat_map(|b| &b.insts).any(|i| {
        let Op::Asm(t) = &i.op else { return false };
        t.lines().any(|l| {
            let code = l.split(';').next().unwrap_or("").trim();
            let mut w = code.split_whitespace();
            let first = w.next().unwrap_or("");
            let named = first.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
            named && (first.ends_with(':') || w.next().is_some_and(|x| x.eq_ignore_ascii_case("equ") || x == "="))
        })
    })
}
