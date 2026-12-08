//! The call graph: direct calls, indirect calls resolved conservatively to
//! every address-taken function, recursion (cycles), and which functions
//! can be active at the same time (for static-frame overlay).

use std::collections::HashMap;

use crate::*;

#[derive(Clone, Debug)]
pub struct CallGraph {
    /// Function names, in module order.
    pub names: Vec<String>,
    /// Callees (indices) of each function, each once.
    pub callees: Vec<Vec<usize>>,
    /// Extern callees (names) of each function.
    pub extern_callees: Vec<Vec<String>>,
    pub address_taken: Vec<bool>,
    pub has_indirect: Vec<bool>,
    /// In a cycle (direct or through function pointers).
    pub recursive: Vec<bool>,
}

impl CallGraph {
    pub fn new(m: &Module) -> CallGraph {
        let n = m.functions.len();
        let index: HashMap<&str, usize> = m.functions.iter().enumerate().map(|(i, f)| (f.name.as_str(), i)).collect();
        let mut callees = vec![Vec::new(); n];
        let mut extern_callees = vec![Vec::new(); n];
        let mut address_taken = vec![false; n];
        let mut has_indirect = vec![false; n];
        for (fi, f) in m.functions.iter().enumerate() {
            for b in &f.blocks {
                for i in &b.insts {
                    match &i.op {
                        Op::Call(Callee::Direct(c), _) => {
                            if let Some(&k) = index.get(c.as_str()) {
                                if !callees[fi].contains(&k) {
                                    callees[fi].push(k);
                                }
                            } else if !extern_callees[fi].contains(c) {
                                extern_callees[fi].push(c.clone());
                            }
                        }
                        Op::Call(Callee::Indirect(_), _) => has_indirect[fi] = true,
                        Op::Addr(s, _) => {
                            if let Some(&k) = index.get(s.as_str()) {
                                address_taken[k] = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        for g in &m.globals {
            for it in g.init.iter().flatten() {
                if let Init::Addr(s, _) = it
                    && let Some(&k) = index.get(s.as_str())
                {
                    address_taken[k] = true;
                }
            }
        }
        for (fi, cs) in callees.iter_mut().enumerate() {
            if has_indirect[fi] {
                for (k, &taken) in address_taken.iter().enumerate() {
                    if taken && !cs.contains(&k) {
                        cs.push(k);
                    }
                }
            }
        }
        // Recursion: Tarjan's strongly connected components.
        let mut recursive = vec![false; n];
        for scc in sccs(&callees) {
            if scc.len() > 1 || callees[scc[0]].contains(&scc[0]) {
                for k in scc {
                    recursive[k] = true;
                }
            }
        }
        CallGraph { names: m.functions.iter().map(|f| f.name.clone()).collect(), callees, extern_callees, address_taken, has_indirect, recursive }
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// Functions reachable from `root` (itself included).
    pub fn reachable(&self, root: usize) -> Vec<bool> {
        let mut seen = vec![false; self.names.len()];
        let mut work = vec![root];
        while let Some(k) = work.pop() {
            if std::mem::replace(&mut seen[k], true) {
                continue;
            }
            work.extend(self.callees[k].iter().copied());
        }
        seen
    }
}

/// Strongly connected components (Tarjan, iterative).
pub fn sccs(g: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let n = g.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut on = vec![false; n];
    let mut stack = Vec::new();
    let mut out = Vec::new();
    let mut next = 0;
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut call: Vec<(usize, usize)> = vec![(root, 0)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on[root] = true;
        while let Some(&mut (v, ref mut i)) = call.last_mut() {
            if *i < g[v].len() {
                let w = g[v][*i];
                *i += 1;
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on[w] = true;
                    call.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                call.pop();
                if let Some(&(p, _)) = call.last() {
                    low[p] = low[p].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut c = Vec::new();
                    loop {
                        let w = stack.pop().unwrap();
                        on[w] = false;
                        c.push(w);
                        if w == v {
                            break;
                        }
                    }
                    out.push(c);
                }
            }
        }
    }
    out
}
