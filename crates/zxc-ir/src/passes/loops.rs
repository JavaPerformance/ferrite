//! Dominators and natural loops (for LICM, loop idioms and the backend's
//! register allocation, which weighs code by loop depth).

use crate::{BlockId, Function};

/// Dominator tree and loop nest of a function (reachable blocks only).
#[derive(Clone, Debug)]
pub struct Loops {
    /// Immediate dominator of every block (the entry's is itself;
    /// unreachable blocks: `None`).
    pub idom: Vec<Option<BlockId>>,
    /// Reverse post-order of the reachable blocks.
    pub rpo: Vec<BlockId>,
    /// Position of each block in `rpo` (`usize::MAX`: unreachable).
    pub order: Vec<usize>,
    /// Natural loops, outer loops before the loops they contain.
    pub loops: Vec<Loop>,
    /// Loop depth of every block (0: in no loop).
    pub depth: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct Loop {
    pub header: BlockId,
    /// Every block of the loop (header included), sorted.
    pub blocks: Vec<BlockId>,
    /// Blocks inside that branch back to the header.
    pub latches: Vec<BlockId>,
    /// Index of the innermost enclosing loop.
    pub parent: Option<usize>,
}

impl Loop {
    pub fn contains(&self, b: BlockId) -> bool {
        self.blocks.binary_search(&b).is_ok()
    }
}

impl Loops {
    pub fn new(f: &Function) -> Loops {
        let n = f.blocks.len();
        let rpo = f.rpo();
        let mut order = vec![usize::MAX; n];
        for (i, b) in rpo.iter().enumerate() {
            order[b.0 as usize] = i;
        }
        let preds = f.predecessors();
        // Cooper, Harvey, Kennedy: "A Simple, Fast Dominance Algorithm".
        let mut idom: Vec<Option<usize>> = vec![None; n];
        if n > 0 {
            idom[0] = Some(0);
        }
        let intersect = |idom: &[Option<usize>], mut a: usize, mut b: usize| {
            while a != b {
                while order[a] > order[b] {
                    a = idom[a].unwrap();
                }
                while order[b] > order[a] {
                    b = idom[b].unwrap();
                }
            }
            a
        };
        loop {
            let mut changed = false;
            for &b in rpo.iter().skip(1) {
                let bi = b.0 as usize;
                let mut new: Option<usize> = None;
                for p in &preds[bi] {
                    let pi = p.0 as usize;
                    if idom[pi].is_none() {
                        continue;
                    }
                    new = Some(match new {
                        None => pi,
                        Some(x) => intersect(&idom, pi, x),
                    });
                }
                if new.is_some() && idom[bi] != new {
                    idom[bi] = new;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let idom: Vec<Option<BlockId>> = idom.into_iter().map(|x| x.map(|i| BlockId(i as u32))).collect();
        let mut l = Loops { idom, rpo, order, loops: Vec::new(), depth: vec![0; n] };
        // Back edges: a branch to a block that dominates its source.
        let mut by_header: Vec<(BlockId, Vec<BlockId>)> = Vec::new();
        for &b in &l.rpo {
            for s in f.block(b).term.successors() {
                if l.dominates(s, b) {
                    match by_header.iter_mut().find(|(h, _)| *h == s) {
                        Some((_, v)) => v.push(b),
                        None => by_header.push((s, vec![b])),
                    }
                }
            }
        }
        for (h, latches) in by_header {
            let mut blocks = vec![h];
            let mut work: Vec<BlockId> = latches.clone();
            while let Some(b) = work.pop() {
                if blocks.contains(&b) {
                    continue;
                }
                blocks.push(b);
                for p in &preds[b.0 as usize] {
                    if l.order[p.0 as usize] != usize::MAX {
                        work.push(*p);
                    }
                }
            }
            blocks.sort();
            blocks.dedup();
            l.loops.push(Loop { header: h, blocks, latches, parent: None });
        }
        // Outer loops first (more blocks), then parents.
        l.loops.sort_by(|a, b| b.blocks.len().cmp(&a.blocks.len()).then(l.order[a.header.0 as usize].cmp(&l.order[b.header.0 as usize])));
        for i in 0..l.loops.len() {
            let parent = (0..i).rev().find(|&j| l.loops[j].contains(l.loops[i].header) && l.loops[j].header != l.loops[i].header);
            l.loops[i].parent = parent;
            for b in l.loops[i].blocks.clone() {
                l.depth[b.0 as usize] += 1;
            }
        }
        l
    }

    /// Does `a` dominate `b`?
    pub fn dominates(&self, a: BlockId, b: BlockId) -> bool {
        if self.order[b.0 as usize] == usize::MAX {
            return false;
        }
        let mut x = b;
        loop {
            if x == a {
                return true;
            }
            match self.idom[x.0 as usize] {
                Some(p) if p != x => x = p,
                _ => return false,
            }
        }
    }

    /// The innermost loop containing `b`.
    pub fn innermost(&self, b: BlockId) -> Option<usize> {
        (0..self.loops.len()).rev().find(|&i| self.loops[i].contains(b))
    }
}
