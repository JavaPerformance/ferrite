//! Frame planning: which functions get IX frames, and where the static
//! frames go.
//!
//! Static frames are overlaid like a compile-time stack: a function's
//! frame starts where the highest frame of any caller ends, so frames of
//! functions that can be active at the same time never share bytes, and
//! frames of functions that cannot (siblings) do. Calls through pointers
//! count as calls to every address-taken function; a function that calls
//! an assembler routine counts as calling every function named in
//! [`Options::asm_referenced`] and every address-taken function (an
//! assembler routine may call back through a pointer). Functions in a cycle of this graph
//! (recursion) and every function an interrupt handler can reach get IX
//! frames on the stack instead.

use zxc_ir::Module;
use zxc_ir::passes::callgraph::{CallGraph, sccs};

use crate::Options;

#[derive(Clone, Debug)]
pub struct Plan {
    /// IX frame (re-entrant) per function.
    pub ix: Vec<bool>,
    /// Callees per function (the extended graph).
    pub callees: Vec<Vec<usize>>,
}

pub fn plan(m: &Module, o: &Options) -> Plan {
    let cg = CallGraph::new(m);
    let n = m.functions.len();
    let mut callees = cg.callees.clone();
    let asm: Vec<usize> = o.asm_referenced.iter().filter_map(|s| cg.index(s)).collect();
    for (f, cs) in callees.iter_mut().enumerate().take(n) {
        if !cg.extern_callees[f].is_empty() {
            for &k in &asm {
                if !cs.contains(&k) {
                    cs.push(k);
                }
            }
        }
    }
    // An assembler routine may call back through a function pointer it was
    // given or finds in memory (a scheduler's tasks): a function that calls
    // one counts as calling every address-taken function, unless that
    // function can already reach it (that would only make a cycle).
    let reaches = |g: &[Vec<usize>], a: usize, b: usize| {
        let mut seen = vec![false; n];
        let mut work = vec![a];
        while let Some(k) = work.pop() {
            if k == b {
                return true;
            }
            if k < n && !std::mem::replace(&mut seen[k], true) {
                work.extend(g[k].iter().copied());
            }
        }
        false
    };
    for f in 0..n {
        if cg.extern_callees[f].is_empty() {
            continue;
        }
        for k in 0..n {
            if cg.address_taken[k] && k != f && !callees[f].contains(&k) && !reaches(&callees, k, f) {
                callees[f].push(k);
            }
        }
    }
    let mut ix = vec![false; n];
    for scc in sccs(&callees) {
        if scc.len() > 1 || callees[scc[0]].contains(&scc[0]) {
            for k in scc {
                ix[k] = true;
            }
        }
    }
    for (i, f) in m.functions.iter().enumerate() {
        if f.attrs.interrupt {
            let mut seen = vec![false; n];
            let mut work = vec![i];
            while let Some(k) = work.pop() {
                if std::mem::replace(&mut seen[k], true) {
                    continue;
                }
                ix[k] = true;
                work.extend(callees[k].iter().copied());
            }
        }
    }
    // Boriel's STDCALL: the arguments are read through IX.
    for (i, f) in m.functions.iter().enumerate() {
        if f.attrs.conv == zxc_ir::CallConv::Stdcall {
            ix[i] = true;
        }
    }
    if o.ix_frames {
        ix = vec![true; n];
    }
    Plan { ix, callees }
}

impl Plan {
    /// Base offset of every static frame, given the frame sizes.
    pub fn bases(&self, sizes: &[u16]) -> Vec<u16> {
        let n = sizes.len();
        let mut top = vec![0u32; n];
        // The graph restricted to static frames is acyclic and IX frames
        // add nothing, so this settles within n rounds.
        for _ in 0..=n {
            let mut changed = false;
            for c in 0..n {
                let end = top[c] + if self.ix[c] { 0 } else { sizes[c] as u32 };
                for &k in &self.callees[c] {
                    if top[k] < end {
                        top[k] = end;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        top.into_iter().map(|t| t.min(u16::MAX as u32) as u16).collect()
    }
}
