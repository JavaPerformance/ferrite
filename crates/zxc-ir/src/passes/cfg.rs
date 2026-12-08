//! Control-flow analyses: dominators (Cooper, Harvey and Kennedy's
//! iterative algorithm over reverse post-order) and dominance frontiers.

use crate::{BlockId, Function};

pub struct Dom {
    rpo: Vec<BlockId>,
    /// Position of each block in `rpo` (usize::MAX: unreachable).
    order: Vec<usize>,
    idom: Vec<Option<BlockId>>,
}

impl Dom {
    pub fn new(f: &Function) -> Dom {
        let n = f.blocks.len();
        let rpo = f.rpo();
        let mut order = vec![usize::MAX; n];
        for (i, b) in rpo.iter().enumerate() {
            order[b.0 as usize] = i;
        }
        let preds = f.predecessors();
        let mut idom: Vec<Option<BlockId>> = vec![None; n];
        if n == 0 {
            return Dom { rpo, order, idom };
        }
        idom[0] = Some(BlockId(0));
        let intersect = |idom: &[Option<BlockId>], mut a: BlockId, mut b: BlockId| {
            while a != b {
                while order[a.0 as usize] > order[b.0 as usize] {
                    a = idom[a.0 as usize].unwrap();
                }
                while order[b.0 as usize] > order[a.0 as usize] {
                    b = idom[b.0 as usize].unwrap();
                }
            }
            a
        };
        let mut changed = true;
        while changed {
            changed = false;
            for &b in rpo.iter().skip(1) {
                let mut new: Option<BlockId> = None;
                for &p in &preds[b.0 as usize] {
                    if order[p.0 as usize] == usize::MAX || idom[p.0 as usize].is_none() {
                        continue;
                    }
                    new = Some(match new {
                        None => p,
                        Some(x) => intersect(&idom, p, x),
                    });
                }
                if new.is_some() && idom[b.0 as usize] != new {
                    idom[b.0 as usize] = new;
                    changed = true;
                }
            }
        }
        Dom { rpo, order, idom }
    }

    pub fn rpo(&self) -> &[BlockId] {
        &self.rpo
    }

    pub fn reachable(&self, b: BlockId) -> bool {
        self.order.get(b.0 as usize).is_some_and(|&o| o != usize::MAX)
    }

    /// Immediate dominator (`None` for the entry and unreachable blocks).
    pub fn idom(&self, b: BlockId) -> Option<BlockId> {
        if b.0 == 0 { None } else { self.idom[b.0 as usize] }
    }

    /// Does `a` dominate `b` (every block dominates itself)?
    pub fn dominates(&self, a: BlockId, b: BlockId) -> bool {
        if !self.reachable(b) || !self.reachable(a) {
            return false;
        }
        let mut x = b;
        loop {
            if x == a {
                return true;
            }
            match self.idom(x) {
                Some(p) => x = p,
                None => return false,
            }
        }
    }

    /// Children in the dominator tree.
    pub fn children(&self) -> Vec<Vec<BlockId>> {
        let mut c = vec![Vec::new(); self.idom.len()];
        for &b in &self.rpo {
            if let Some(p) = self.idom(b) {
                c[p.0 as usize].push(b);
            }
        }
        c
    }

    /// Dominance frontier of every block.
    pub fn frontiers(&self, f: &Function) -> Vec<Vec<BlockId>> {
        let preds = f.predecessors();
        let mut df: Vec<Vec<BlockId>> = vec![Vec::new(); f.blocks.len()];
        for &b in &self.rpo {
            let ps: Vec<BlockId> = preds[b.0 as usize].iter().copied().filter(|p| self.reachable(*p)).collect();
            if ps.len() < 2 {
                continue;
            }
            let stop = self.idom(b);
            for p in ps {
                let mut r = Some(p);
                while let Some(x) = r {
                    if Some(x) == stop {
                        break;
                    }
                    if !df[x.0 as usize].contains(&b) {
                        df[x.0 as usize].push(b);
                    }
                    r = self.idom(x);
                }
            }
        }
        df
    }
}
