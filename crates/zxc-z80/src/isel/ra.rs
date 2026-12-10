//! Stage-2 register allocation (DESIGN.md section 6): boundary locations
//! of the values live across blocks, block entries and the parallel copies
//! at block ends, the choice of locations, and variable locations
//! followed instruction by instruction.

use std::collections::HashMap;
use super::*;

/// One move of a parallel copy: `v` to `dst`, or (no `dst`) keep `v`
/// readable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mv {
    dst: Option<Place>,
    v: Value,
}

/// Byte ranges (base kind, first, end) of a memory place.
fn mem_range(h: Home, w: u16) -> (u8, i32, i32) {
    match h {
        Home::Static(o) => (0, o, o + w as i32),
        Home::Ix(d) => (1, d as i32, d as i32 + w as i32),
    }
}

fn overlaps(a: Place, b: Place) -> bool {
    match (a, b) {
        (Place::R8(x), Place::R8(y)) => x == y,
        (Place::R16(p), Place::R16(q)) => p == q,
        (Place::R8(x), Place::R16(p)) | (Place::R16(p), Place::R8(x)) => pair_of(x) == Some(p),
        (Place::Mem(h, w), Place::Mem(g, u)) => {
            let (k1, a1, e1) = mem_range(h, w);
            let (k2, a2, e2) = mem_range(g, u);
            k1 == k2 && a1 < e2 && a2 < e1
        }
        _ => false,
    }
}

fn place_regs(p: Place) -> u8 {
    match p {
        Place::R8(x) => 1 << x.idx(),
        Place::R16(q) => {
            let (h, l) = q.halves();
            1 << h.idx() | 1 << l.idx()
        }
        Place::Mem(..) => 0,
    }
}

/// Weight of code in a block at this loop depth.
pub(crate) fn weight(depth: u32) -> u64 {
    8u64.pow(depth.min(5))
}

/// M9 round 2 (`loop-freq`, opt-in): estimated executions of every
/// block per call of the function, in 64ths, in place of the loop-depth
/// weight: a loop header runs 8 times per entry (as `weight`), a join adds
/// its incoming counts up. M10a: a conditional branch splits its block's
/// count by static probabilities (`branch_odds`) instead of evenly: the
/// loop's way on is likely and leaving it (the latch's exit, `break`, an
/// early `return`) 1 in 8; a way to a return, to `unreachable` or to a
/// call 1 in 4 against a way without. So code on a rarely taken path
/// inside a loop (a call in an `if`) weighs less than the loop's main
/// path, and the register search keeps loop-carried values in registers
/// across it, spilling round the call instead of keeping them in their
/// homes everywhere.
pub(crate) fn block_freq(f: &Function, l: &zxc_ir::passes::loops::Loops) -> Vec<u64> {
    let n = f.blocks.len();
    let mut inflow = vec![0f64; n];
    let mut fr = vec![0f64; n];
    if n == 0 {
        return Vec::new();
    }
    inflow[0] = 1.0;
    for &b in &l.rpo {
        let bi = b.0 as usize;
        let mut x = inflow[bi];
        if l.loops.iter().any(|lp| lp.header == b) {
            x *= 8.0;
        }
        x = x.min(8f64.powi(l.depth[bi].min(5) as i32));
        fr[bi] = x;
        let succ = f.block(b).term.successors();
        let odds = branch_odds(f, l, b, &succ);
        for (s, p) in succ.into_iter().zip(odds) {
            let si = s.0 as usize;
            if l.dominates(s, b) {
                continue;
            }
            // (leaving a loop is in the odds once; each further loop left
            // divides by its trips)
            let left = l.depth[bi].saturating_sub(l.depth[si]);
            inflow[si] += x * p / 8f64.powi(left.saturating_sub(1).min(5) as i32);
        }
    }
    fr.iter().map(|x| ((x * 64.0).round() as u64).max(1)).collect()
}

/// Register allocation round 2 (`cold-calls`): in a loop whose header is
/// one of `heads` (the loops that walk a table through IY), a block that
/// calls a function and that not every trip runs (it does not dominate
/// every latch of its innermost loop) weighs as code one loop level out
/// (an eighth), in the register search's penalties, benefits and estimate.
/// So a rare call no longer weighs like the loop's hot path: a counter or
/// an invariant kept in a register is pushed across the call there
/// (`worth_saving` lets it across a run of calls in these blocks) instead
/// of living in its home on every trip. Only blocks with calls: other
/// conditional code keeps its loop's weight (M9 round 2's `loop-freq`
/// split every branch and lost on the benchmark's `c/state`, a loop
/// without calls). Only table loops: where the calls are a loop's work
/// (Glimmerwood 2's `hud_digits`) they are not rare. Returns the blocks
/// so weighed.
pub(crate) fn cold_calls(f: &Function, l: &zxc_ir::passes::loops::Loops, heads: &[BlockId], bw: &mut [u64]) -> Vec<bool> {
    let mut cold = vec![false; f.blocks.len()];
    for (bi, blk) in f.blocks.iter().enumerate() {
        let b = BlockId(bi as u32);
        if !blk.insts.iter().any(|i| matches!(i.op, IOp::Call(..))) {
            continue;
        }
        let Some(li) = l.innermost(b) else { continue };
        let lp = &l.loops[li];
        if lp.header == b || !heads.contains(&lp.header) || lp.latches.iter().all(|&t| l.dominates(b, t)) {
            continue;
        }
        if let Some(w) = bw.get_mut(bi) {
            *w = (*w / 8).max(1);
        }
        cold[bi] = true;
    }
    cold
}

/// M10a: the static probability of each successor edge of `b` (same
/// order as `successors`): a two-way branch with one way unlikely gives
/// it 1/8 (it leaves the loop `b` is in, or the other way is the loop's
/// back edge) or 1/4 (it reaches a return, `unreachable` or a call where
/// the other way does not); otherwise the ways share evenly.
fn branch_odds(f: &Function, l: &zxc_ir::passes::loops::Loops, b: BlockId, succ: &[BlockId]) -> Vec<f64> {
    let even = vec![1.0 / succ.len().max(1) as f64; succ.len()];
    if succ.len() != 2 || succ[0] == succ[1] {
        return even;
    }
    let inner = l.innermost(b);
    let leaves = |s: BlockId| inner.is_some_and(|i| !l.loops[i].contains(s));
    let back = |s: BlockId| inner.is_some_and(|i| l.loops[i].header == s);
    let cold = |s: BlockId| {
        let blk = f.block(s);
        matches!(blk.term, Term::Ret(_) | Term::Unreachable) || blk.insts.iter().any(|i| matches!(i.op, IOp::Call(..)))
    };
    let (a, c) = (succ[0], succ[1]);
    let p_a = if back(a) || (leaves(c) && !leaves(a)) {
        7.0 / 8.0
    } else if back(c) || (leaves(a) && !leaves(c)) {
        1.0 / 8.0
    } else if cold(c) && !cold(a) {
        3.0 / 4.0
    } else if cold(a) && !cold(c) {
        1.0 / 4.0
    } else {
        0.5
    };
    vec![p_a, 1.0 - p_a]
}

impl<'a> Gen<'a> {
    /// Is `v`'s value in its home (and not overwritten by another value of
    /// its class)?
    pub(super) fn in_mem(&self, v: Value) -> bool {
        self.in_home[v.0 as usize]
            && self.home[v.0 as usize].is_some()
            && self.home_val[self.class[v.0 as usize] as usize] == Some(v)
    }

    /// Where `v` is between blocks (`None`: rematerialised).
    pub(super) fn bloc_of(&mut self, v: Value) -> Option<Place> {
        if self.rm(v).is_some() {
            return None;
        }
        let c = self.class[v.0 as usize] as usize;
        match self.bloc[c] {
            Some(p) => Some(p),
            None => {
                let h = self.home_of(v);
                Some(Place::Mem(h, self.w(v)))
            }
        }
    }

    /// Stage 2, start of a block: live-in values and parameters in their
    /// boundary locations; uses counted for this block.
    pub(super) fn enter_block2(&mut self, b: BlockId, entry: bool) {
        let f = self.f;
        let lv = self.live.as_ref().unwrap();
        let live_in: Vec<Value> = lv.live_in[b.0 as usize].iter().collect();
        self.live_out_cur = lv.live_out[b.0 as usize].clone();
        self.remaining.iter_mut().for_each(|x| *x = 0);
        let blk = f.block(b);
        for i in blk.insts.iter().filter(|i| !i.op.is_debug()) {
            for u in i.op.uses() {
                self.remaining[u.0 as usize] += 1;
            }
        }
        for u in blk.term.uses() {
            self.remaining[u.0 as usize] += 1;
        }
        self.count_lazy_uses(b);
        self.avail = VSet::new(f.vtypes.len());
        self.charged.clear();
        for v in live_in.iter().chain(&blk.params) {
            self.avail.set(*v);
        }
        if entry {
            for v in f.entry_params() {
                self.avail.set(*v);
            }
            return;
        }
        self.regs = [Reg::Empty; 7];
        self.flags = None;
        self.zf = None;
        // Nothing is known about memory but what the edges in say (the
        // block emitted before this one is not its predecessor).
        self.in_home.iter_mut().for_each(|x| *x = false);
        self.home_val.iter_mut().for_each(|x| *x = None);
        // Values also in their homes on every edge in (all emitted).
        let mut preds = self.preds[b.0 as usize].clone();
        preds.sort();
        preds.dedup();
        let known = preds.iter().all(|p| self.edge_from[b.0 as usize].contains(p));
        let mem = if known { self.edge_mem[b.0 as usize].clone() } else { None };
        for v in live_in.into_iter().chain(blk.params.iter().copied()) {
            match self.bloc_of(v) {
                None => {}
                Some(Place::R8(x)) => {
                    self.regs[x.idx()] = Reg::Byte(v, 0);
                    self.in_home[v.0 as usize] = false;
                }
                Some(Place::R16(p)) => {
                    self.set16(p, v);
                    self.in_home[v.0 as usize] = false;
                }
                Some(Place::Mem(..)) => self.mark_home(v),
            }
            if mem.as_ref().is_some_and(|m| m.has(v)) && self.home[v.0 as usize].is_some() {
                self.mark_home(v);
            }
        }
    }

    /// An edge to `t` is about to be taken: note which of its values are
    /// in their homes.
    fn record_edge(&mut self, t: &Target) {
        let s = t.block.0 as usize;
        let lv = self.live.as_ref().unwrap();
        let mut set = VSet::new(self.f.vtypes.len());
        for v in lv.live_in[s].iter() {
            if self.in_mem(v) {
                set.set(v);
            }
        }
        let params = &self.f.block(t.block).params;
        for (a, p) in t.args.iter().zip(params) {
            let mem_bloc = self.rm(*p).is_none() && self.bloc[self.class[p.0 as usize] as usize].is_none();
            if mem_bloc || (self.class[a.0 as usize] == self.class[p.0 as usize] && self.in_mem(*a)) {
                set.set(*p);
            }
        }
        match &mut self.edge_mem[s] {
            Some(m) => {
                for (x, y) in m.0.iter_mut().zip(&set.0) {
                    *x &= y;
                }
            }
            None => self.edge_mem[s] = Some(set),
        }
        let cur = self.cur_block;
        if !self.edge_from[s].contains(&cur) {
            self.edge_from[s].push(cur);
        }
    }

    // ------------------------------------------------------------ parallel copies

    fn sat(&self, m: &Mv, extra: &[(Place, Value)]) -> bool {
        match m.dst {
            None => false,
            Some(Place::R8(x)) => self.holds(x, m.v, 0),
            Some(Place::R16(p)) => self.pair_holds(p, m.v),
            Some(d @ Place::Mem(h, _)) => {
                (self.home[m.v.0 as usize] == Some(h) && self.in_mem(m.v)) || extra.contains(&(d, m.v))
            }
        }
    }

    /// The places `v` can be read from now.
    fn places(&self, v: Value, extra: &[(Place, Value)]) -> Vec<Place> {
        let mut out = Vec::new();
        match self.w(v) {
            1 => {
                for x in ALL8 {
                    if self.holds(x, v, 0) {
                        out.push(Place::R8(x));
                    }
                }
            }
            2 => {
                for p in [HL, DE, BC] {
                    if self.pair_holds(p, v) {
                        out.push(Place::R16(p));
                    }
                }
            }
            _ => {}
        }
        if self.in_mem(v) {
            out.push(Place::Mem(self.home[v.0 as usize].unwrap(), self.w(v)));
        }
        for (p, x) in extra {
            if *x == v {
                out.push(*p);
            }
        }
        out
    }

    /// Would writing `d` destroy a value still needed (only there) or one
    /// already in place? (`skip`: the move writing it.)
    fn destroys(&self, d: Place, v: Option<Value>, mv: &[Mv], extra: &[(Place, Value)]) -> bool {
        for m in mv {
            if Some(m.v) == v || self.rm(m.v).is_some() {
                continue;
            }
            if self.sat(m, extra) {
                if m.dst.is_some_and(|x| overlaps(x, d)) {
                    return true;
                }
                continue;
            }
            let ps = self.places(m.v, extra);
            if ps.iter().all(|p| overlaps(*p, d)) {
                return true;
            }
        }
        false
    }

    fn scratch_ok(&self, x: R8, mv: &[Mv], extra: &[(Place, Value)]) -> bool {
        match self.regs[x.idx()] {
            Reg::Empty => true,
            Reg::Byte(..) => !self.destroys(Place::R8(x), None, mv, extra),
        }
    }

    fn free16(&self, mv: &[Mv], extra: &[(Place, Value)]) -> Option<R16> {
        [HL, DE, BC].into_iter().find(|p| !self.destroys(Place::R16(*p), None, mv, extra))
    }

    /// Make A usable as a scratch register: a byte needed only there goes
    /// to its home.
    fn free_a(&mut self, mv: &[Mv], extra: &[(Place, Value)]) {
        if self.scratch_ok(A, mv, extra) {
            return;
        }
        if let Reg::Byte(u, 0) = self.regs[A.idx()]
            && self.w(u) == 1
        {
            let h = self.home_of(u);
            let o = self.hop(h, 0);
            self.e(Mn::Ld, vec![o, r(A)]);
            self.mark_home(u);
            return;
        }
        self.err(format!("internal: A is needed at a block end ({:?})", self.loc));
    }

    /// Byte `k` of a value readable from memory (or a constant) as an
    /// operand for `ld a,..`.
    fn mem_byte(&self, v: Value, k: u16, extra: &[(Place, Value)]) -> Option<Op> {
        if let Some(c) = self.num(v) {
            return Some(n((c >> (8 * k)) as i64 & 0xFF));
        }
        let h = if self.in_mem(v) {
            self.home[v.0 as usize]
        } else {
            extra.iter().find_map(|(p, x)| match p {
                Place::Mem(h, _) if *x == v => Some(*h),
                _ => None,
            })
        }?;
        Some(self.hop(h, k as i32))
    }

    /// Write `v` (readable somewhere) to `d`; no value still needed is
    /// destroyed (the caller checked `d`, scratch registers are checked
    /// here).
    fn put(&mut self, d: Place, v: Value, mv: &[Mv], extra: &mut Vec<(Place, Value)>) {
        match d {
            Place::R8(x) => {
                if let Some(y) = self.find8(v, 0, Some(x)) {
                    self.e(Mn::Ld, vec![r(x), r(y)]);
                } else if let Some(c) = self.num(v) {
                    self.e(Mn::Ld, vec![r(x), n(c as i64 & 0xFF)]);
                } else if let Some(o) = self.mem_byte(v, 0, extra) {
                    if self.ix && matches!(o, Op::Idx(..)) {
                        self.e(Mn::Ld, vec![r(x), o]);
                    } else {
                        self.free_a(mv, extra);
                        self.e(Mn::Ld, vec![r(A), o]);
                        self.regs[A.idx()] = Reg::Byte(v, 0);
                        self.e(Mn::Ld, vec![r(x), r(A)]);
                    }
                } else {
                    self.err(format!("internal: value %{} is lost at a block end", v.0));
                }
                self.regs[x.idx()] = Reg::Byte(v, 0);
            }
            Place::R16(p) => {
                let (ph, pl) = p.halves();
                if let Some(q) = self.find16(v) {
                    let (qh, ql) = q.halves();
                    self.e(Mn::Ld, vec![r(ph), r(qh)]);
                    self.e(Mn::Ld, vec![r(pl), r(ql)]);
                } else if let Some(c) = self.num(v) {
                    self.e(Mn::Ld, vec![rr(p), n((c & 0xFFFF) as i64)]);
                } else if let Some(Remat::Sym(i)) = self.rm(v).cloned() {
                    self.e(Mn::Ld, vec![rr(p), Op::Imm(i)]);
                } else if matches!(self.rm(v), Some(Remat::Frame(_) | Remat::Iy(_))) {
                    let raw = std::mem::replace(&mut self.raw, false);
                    self.load16(p, v);
                    self.raw = raw;
                } else if let Some(h) = self.mem_home(v, extra) {
                    match h {
                        Home::Static(_) => {
                            let o = self.hop(h, 0);
                            self.e(Mn::Ld, vec![rr(p), o]);
                        }
                        Home::Ix(_) => {
                            let o = self.hop(h, 0);
                            self.e(Mn::Ld, vec![r(pl), o]);
                            let o = self.hop(h, 1);
                            self.e(Mn::Ld, vec![r(ph), o]);
                        }
                    }
                } else if let (Some(y0), Some(y1)) = (self.find8(v, 0, None), self.find8(v, 1, None)) {
                    if y1 == pl && y0 == ph {
                        self.err("internal: swapped bytes at a block end".into());
                    } else if y1 == pl {
                        self.e(Mn::Ld, vec![r(ph), r(y1)]);
                        self.e(Mn::Ld, vec![r(pl), r(y0)]);
                    } else {
                        if y0 != pl {
                            self.e(Mn::Ld, vec![r(pl), r(y0)]);
                        }
                        if y1 != ph {
                            self.e(Mn::Ld, vec![r(ph), r(y1)]);
                        }
                    }
                } else {
                    self.err(format!("internal: value %{} is lost at a block end", v.0));
                }
                self.set16(p, v);
            }
            Place::Mem(h, w) => {
                self.put_mem(h, w, v, mv, extra);
                // (M10a: a class member whose own home was never asked
                // for, as a counter tested from the flags, has the
                // class's)
                if self.o.next.djnz && self.home[v.0 as usize].is_none() && self.home[self.class[v.0 as usize] as usize] == Some(h) {
                    self.home[v.0 as usize] = Some(h);
                }
                // Its own home: it is there from now on (later copies may
                // take the register it came from).
                if self.home[v.0 as usize] == Some(h) && w == self.w(v) {
                    self.mark_home(v);
                }
                // Another class's home (a block parameter's): the value
                // that was there is not any more (M7.1: a cycle through
                // memory read it back from there after the write).
                let vc = self.class[v.0 as usize] as usize;
                for c in 0..self.home_val.len() {
                    if c == vc {
                        continue;
                    }
                    if let Some(u) = self.home_val[c]
                        && self.in_home[u.0 as usize]
                        && let Some(hu) = self.home[u.0 as usize]
                        && overlaps(Place::Mem(hu, self.w(u)), d)
                    {
                        self.in_home[u.0 as usize] = false;
                    }
                }
                extra.retain(|(p, _)| !overlaps(*p, d));
                extra.push((d, v));
            }
        }
    }

    fn mem_home(&self, v: Value, extra: &[(Place, Value)]) -> Option<Home> {
        if self.in_mem(v) {
            return self.home[v.0 as usize];
        }
        extra.iter().find_map(|(p, x)| match p {
            Place::Mem(h, _) if *x == v => Some(*h),
            _ => None,
        })
    }

    fn put_mem(&mut self, h: Home, w: u16, v: Value, mv: &[Mv], extra: &[(Place, Value)]) {
        // From registers.
        if w == 1 {
            if self.holds(A, v, 0) {
                let o = self.hop(h, 0);
                self.e(Mn::Ld, vec![o, r(A)]);
                return;
            }
            if let Some(y) = self.find8(v, 0, None) {
                let o = self.hop(h, 0);
                if self.ix {
                    self.e(Mn::Ld, vec![o, r(y)]);
                } else {
                    self.free_a(mv, extra);
                    self.e(Mn::Ld, vec![r(A), r(y)]);
                    self.regs[A.idx()] = Reg::Byte(v, 0);
                    self.e(Mn::Ld, vec![o, r(A)]);
                }
                return;
            }
        }
        if w == 2
            && let Some(q) = self.find16(v)
        {
            self.store_pair_raw(q, h, 0);
            return;
        }
        if w == 2
            && let Some(Remat::Sym(i)) = self.rm(v).cloned()
        {
            match self.free16(mv, extra) {
                Some(q) => {
                    self.e(Mn::Ld, vec![rr(q), Op::Imm(i)]);
                    self.set16(q, v);
                    self.store_pair_raw(q, h, 0);
                }
                None => self.err("internal: no pair for an address at a block end".into()),
            }
            return;
        }
        if w == 2 && matches!(self.rm(v), Some(Remat::Frame(_) | Remat::Iy(_))) {
            let raw = std::mem::replace(&mut self.raw, false);
            self.load16(HL, v);
            self.raw = raw;
            self.store_pair_raw(HL, h, 0);
            return;
        }
        // From memory or a constant: by pairs where a pair is free
        // (static frames), else bytes through A.
        if !self.ix
            && w >= 2
            && let Some(q) = self.free16(mv, extra)
            && (self.num(v).is_some() || self.mem_home(v, extra).is_some())
        {
            let mut k = 0;
            while k + 1 < w {
                match self.num(v) {
                    Some(c) => self.e(Mn::Ld, vec![rr(q), n((c >> (8 * k)) as i64 & 0xFFFF)]),
                    None => {
                        let s = self.mem_home(v, extra).unwrap();
                        let o = self.hop(s, k as i32);
                        self.e(Mn::Ld, vec![rr(q), o]);
                    }
                }
                let o = self.hop(h, k as i32);
                self.e(Mn::Ld, vec![o, rr(q)]);
                k += 2;
            }
            let (qh, ql) = q.halves();
            self.regs[qh.idx()] = Reg::Empty;
            self.regs[ql.idx()] = Reg::Empty;
            if k < w {
                self.copy_byte(h, k, v, mv, extra);
            }
            return;
        }
        for k in 0..w {
            self.copy_byte(h, k, v, mv, extra);
        }
    }

    fn copy_byte(&mut self, h: Home, k: u16, v: Value, mv: &[Mv], extra: &[(Place, Value)]) {
        let o = self.hop(h, k as i32);
        if let Some(c) = self.num(v)
            && self.ix
        {
            self.e(Mn::Ld, vec![o, n((c >> (8 * k)) as i64 & 0xFF)]);
            return;
        }
        let Some(s) = self.mem_byte(v, k, extra) else {
            self.err(format!("internal: value %{} is lost at a block end", v.0));
            return;
        };
        self.free_a(mv, extra);
        self.e(Mn::Ld, vec![r(A), s]);
        self.regs[A.idx()] = if self.w(v) == 1 { Reg::Byte(v, 0) } else { Reg::Empty };
        self.e(Mn::Ld, vec![o, r(A)]);
    }

    /// Carry out a parallel copy with loads, stores and exchanges only
    /// (the flags survive). Moves without a destination keep their value
    /// readable.
    pub(super) fn pcopy(&mut self, mv: Vec<Mv>) {
        let raw = std::mem::replace(&mut self.raw, true);
        let mut extra: Vec<(Place, Value)> = Vec::new();
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > 200 {
                self.err("internal: parallel copy does not converge".into());
                break;
            }
            let pend: Vec<usize> = (0..mv.len()).filter(|&i| mv[i].dst.is_some() && !self.sat(&mv[i], &extra)).collect();
            if pend.is_empty() {
                break;
            }
            // Memory destinations first (they read registers that later
            // moves may overwrite), then pairs, then bytes.
            let rank = |m: &Mv| match m.dst {
                Some(Place::Mem(..)) => 0,
                Some(Place::R16(_)) => 1,
                _ => 2,
            };
            let mut order = pend.clone();
            order.sort_by_key(|&i| rank(&mv[i]));
            let pick = order.iter().copied().find(|&i| !self.destroys(mv[i].dst.unwrap(), Some(mv[i].v), &mv, &extra));
            if let Some(i) = pick {
                let m = mv[i];
                let d = m.dst.unwrap();
                // DE <-> HL: an exchange keeps the other pair's value.
                if let Place::R16(p) = d
                    && (p == DE || p == HL)
                {
                    let q = if p == DE { HL } else { DE };
                    let q_placed = mv.iter().any(|x| x.dst == Some(Place::R16(q)) && self.sat(x, &extra));
                    if self.pair_holds(q, m.v) && !q_placed {
                        self.e(Mn::Ex, vec![rr(DE), rr(HL)]);
                        self.regs.swap(D.idx(), H.idx());
                        self.regs.swap(E.idx(), L.idx());
                        continue;
                    }
                }
                self.put(d, m.v, &mv, &mut extra);
                continue;
            }
            // Every move would destroy a value: a cycle.
            let i = order[0];
            let m = mv[i];
            let d = m.dst.unwrap();
            if let Place::R16(p) = d
                && (p == DE || p == HL)
            {
                let q = if p == DE { HL } else { DE };
                if self.pair_holds(q, m.v) {
                    self.e(Mn::Ex, vec![rr(DE), rr(HL)]);
                    self.regs.swap(D.idx(), H.idx());
                    self.regs.swap(E.idx(), L.idx());
                    continue;
                }
            }
            // Keep another readable copy of the value that this destination would overwrite.
            let blocker = mv.iter().find(|x| {
                x.v != m.v
                    && self.rm(x.v).is_none()
                    && !self.sat(x, &extra)
                    && self.places(x.v, &extra).iter().all(|p| overlaps(*p, d))
            });
            let Some(u) = blocker.map(|x| x.v) else {
                self.err(format!("internal: parallel copy deadlock at {:?}", self.loc));
                break;
            };
            match d {
                Place::Mem(..) => {
                    // Its ordinary spill slot may overlap the pending memory
                    // destination. A fresh slot survives the move that breaks the cycle.
                    let w = self.w(u);
                    let t = self.alloc(w);
                    self.put_mem(t, w, u, &mv, &extra);
                    extra.push((Place::Mem(t, w), u));
                }
                _ => {
                    // Write it to its home.
                    let h = self.home_of(u);
                    let w = self.w(u);
                    self.put_mem(h, w, u, &mv, &extra);
                    self.mark_home(u);
                }
            }
        }
        self.raw = raw;
    }

    fn arg_moves(&mut self, t: &Target) -> Vec<Mv> {
        let params = self.f.block(t.block).params.clone();
        let mut out = Vec::new();
        for (a, p) in t.args.iter().zip(&params) {
            if let Some(d) = self.bloc_of(*p) {
                out.push(Mv { dst: Some(d), v: *a });
            }
        }
        out
    }

    fn live_moves(&mut self, vals: Vec<Value>) -> Vec<Mv> {
        let mut out = Vec::new();
        for v in vals {
            if let Some(d) = self.bloc_of(v) {
                out.push(Mv { dst: Some(d), v });
            }
        }
        out
    }

    fn edge_needs_copies(&mut self, t: &Target) -> bool {
        if self.iy_entry_arg(t).is_some() {
            return true;
        }
        let mv = self.arg_moves(t);
        mv.iter().any(|m| !self.sat(m, &[]))
    }

    /// Copies on the edge to `t`: its arguments into place, its live-in
    /// values kept.
    fn edge2(&mut self, t: &Target) {
        self.iy_enter(t);
        let live_in: Vec<Value> = self.live.as_ref().unwrap().live_in[t.block.0 as usize].iter().collect();
        let mut mv = self.live_moves(live_in);
        mv.extend(self.arg_moves(t));
        self.pcopy(mv);
        self.record_edge(t);
    }

    /// Every move into `t` already done (its live-in values and arguments
    /// in place).
    fn edge_ready(&mut self, t: &Target) -> bool {
        if self.iy_entry_arg(t).is_some() {
            return false;
        }
        let live_in: Vec<Value> = self.live.as_ref().unwrap().live_in[t.block.0 as usize].iter().collect();
        let mut mv = self.live_moves(live_in);
        mv.extend(self.arg_moves(t));
        mv.iter().all(|m| self.sat(m, &[]))
    }

    /// The copies for edge `x` before the conditional jump, when they keep
    /// the flags and leave everything edge `y` needs in place (the jump
    /// then goes straight to `x`'s block). Undone otherwise.
    fn hoist_edge(&mut self, x: &Target, y: &Target) -> bool {
        let snap = self.snapshot();
        let n = self.lines.len();
        let (est, shown, bound, deferred, sp) = (self.est, self.shown.clone(), self.bound.clone(), self.deferred.clone(), self.sp_off);
        let live_in: Vec<Value> = self.live.as_ref().unwrap().live_in[x.block.0 as usize].iter().collect();
        let mut mv = self.live_moves(live_in);
        mv.extend(self.arg_moves(x));
        self.iy_enter(x);
        self.pcopy(mv);
        let keeps_flags = self.lines[n..].iter().all(|l| match &l.item {
            Item::Inst(i) => matches!(i.mn, Mn::Ld | Mn::Ex | Mn::Push | Mn::Pop),
            _ => true,
        });
        if keeps_flags && self.edge_ready(y) && self.edge_ready(x) {
            return true;
        }
        self.lines.truncate(n);
        self.restore(&snap);
        self.est = est;
        self.shown = shown;
        self.bound = bound;
        self.deferred = deferred;
        self.sp_off = sp;
        false
    }

    fn snapshot(&self) -> ([Reg; 7], Vec<bool>, Vec<Option<Value>>) {
        (self.regs, self.in_home.clone(), self.home_val.clone())
    }

    fn restore(&mut self, s: &([Reg; 7], Vec<bool>, Vec<Option<Value>>)) {
        self.regs = s.0;
        self.in_home = s.1.clone();
        self.home_val = s.2.clone();
    }

    /// Stage 2: a block's terminator.
    pub(super) fn term2(&mut self, t: &Term) {
        // The condition first, while the arguments still count as needed
        // (testing it may take A).
        let cond = match t {
            Term::CondBr(c, ..) => Some(self.cond_of(*c)),
            _ => None,
        };
        for u in t.uses() {
            self.remaining[u.0 as usize] -= 1;
        }
        self.in_term = true;
        let b = self.cur_block;
        let lo: Vec<Value> = self.live.as_ref().unwrap().live_out[b.0 as usize].iter().collect();
        let mut common = self.live_moves(lo);
        match t {
            Term::Br(tg) => {
                common.extend(self.arg_moves(tg));
                self.iy_enter(tg);
                self.pcopy(common);
                self.record_edge(tg);
                if Some(tg.block) != self.next_block {
                    self.e(Mn::Jp, vec![lab(&blabel(tg.block))]);
                }
            }
            Term::CondBr(_, tt, te) => {
                let k = cond.unwrap();
                // M10a `djnz`: the estimate counts DJNZ (3 T a trip less
                // than `dec b / jr nz`) where the counter is in B.
                if self.track
                    && let Some((v, _)) = self.djnz_ctr.iter().find(|(_, l)| *l == b)
                    && self.bloc[self.class[v.0 as usize] as usize] == Some(Place::R8(B))
                {
                    let wt = self.bw.get(b.0 as usize).copied().unwrap_or(1);
                    self.est = self.est.saturating_sub(3 * wt);
                }
                for a in tt.args.iter().chain(&te.args) {
                    if self.rm(*a).is_none() {
                        common.push(Mv { dst: None, v: *a });
                    }
                }
                self.pcopy(common);
                let (mut ct, mut ce) = (self.edge_needs_copies(tt), self.edge_needs_copies(te));
                // One edge with copies: done before the jump if they can.
                if ct && !ce && self.hoist_edge(tt, te) {
                    ct = false;
                } else if ce && !ct && self.hoist_edge(te, tt) {
                    ce = false;
                }
                if !ct {
                    self.record_edge(tt);
                }
                if !ce {
                    self.record_edge(te);
                }
                let snap = self.snapshot();
                if !ct && !ce {
                    if Some(tt.block) == self.next_block {
                        self.e(Mn::Jp, vec![cc(k.inverse()), lab(&blabel(te.block))]);
                    } else {
                        self.e(Mn::Jp, vec![cc(k), lab(&blabel(tt.block))]);
                        if Some(te.block) != self.next_block {
                            self.e(Mn::Jp, vec![lab(&blabel(te.block))]);
                        }
                    }
                } else if !ct {
                    self.e(Mn::Jp, vec![cc(k), lab(&blabel(tt.block))]);
                    self.edge2(te);
                    if Some(te.block) != self.next_block {
                        self.e(Mn::Jp, vec![lab(&blabel(te.block))]);
                    }
                } else if !ce {
                    self.e(Mn::Jp, vec![cc(k.inverse()), lab(&blabel(te.block))]);
                    self.edge2(tt);
                    if Some(tt.block) != self.next_block {
                        self.e(Mn::Jp, vec![lab(&blabel(tt.block))]);
                    }
                } else {
                    let l = self.new_label("e");
                    self.e(Mn::Jp, vec![cc(k.inverse()), lab(&l)]);
                    self.edge2(tt);
                    self.e(Mn::Jp, vec![lab(&blabel(tt.block))]);
                    self.label(&l);
                    self.restore(&snap);
                    self.edge2(te);
                    if Some(te.block) != self.next_block {
                        self.e(Mn::Jp, vec![lab(&blabel(te.block))]);
                    }
                }
            }
            Term::Switch(x, cases, def) => {
                for tg in cases.iter().map(|(_, t)| t).chain(std::iter::once(def)) {
                    for a in &tg.args {
                        if self.rm(*a).is_none() {
                            common.push(Mv { dst: None, v: *a });
                        }
                    }
                }
                if self.rm(*x).is_none() {
                    common.push(Mv { dst: None, v: *x });
                }
                self.pcopy(common.clone());
                self.switch2(*x, cases, def, &common);
            }
            Term::Ret(_) | Term::Unreachable => {
                self.in_term = false;
                for u in t.uses() {
                    self.remaining[u.0 as usize] += 1;
                }
                self.term(t);
                return;
            }
        }
        self.in_term = false;
    }

    /// A byte of the switch value as a `cp` operand (A is not used).
    fn sw_byte(&self, x: Value, k: u16) -> Option<Op> {
        if let Some(c) = self.num(x) {
            return Some(n((c >> (8 * k)) as i64 & 0xFF));
        }
        if let Some(y) = self.find8(x, k as u8, Some(A)) {
            return Some(r(y));
        }
        self.mem_byte(x, k, &[])
    }

    fn switch2(&mut self, x: Value, cases: &[(i64, Target)], def: &Target, common: &[Mv]) {
        let w = self.w(x);
        let mut stubs: Vec<(String, &Target)> = Vec::new();
        let raw = std::mem::replace(&mut self.raw, true);
        // A is the scratch register: a value needed only there goes home
        // (the switch value too, when it is not elsewhere).
        if w == 1 && self.holds(A, x, 0) && self.find8(x, 0, Some(A)).is_none() && !self.in_mem(x) && self.num(x).is_none() {
            let h = self.home_of(x);
            let o = self.hop(h, 0);
            self.e(Mn::Ld, vec![o, r(A)]);
            self.mark_home(x);
        }
        self.free_a(common, &[]);
        // M9 (`phi8`): a byte switch loads A once (`cp` keeps it).
        let once = w == 1 && self.o.next.phi8;
        for (ci, (k, t)) in cases.iter().enumerate() {
            let l = if self.edge_needs_copies(t) {
                self.new_label("e")
            } else {
                self.record_edge(t);
                blabel(t.block)
            };
            if l.starts_with(".e") {
                stubs.push((l.clone(), t));
            }
            let k = *k as u64;
            let nx = self.new_label("n");
            for b in 0..w {
                let Some(s) = self.sw_byte(x, b) else {
                    self.err(format!("internal: switch value %{} is lost", x.0));
                    return;
                };
                if !(once && ci > 0) {
                    self.e(Mn::Ld, vec![r(A), s]);
                }
                self.e(Mn::Cp, vec![n((k >> (8 * b)) as i64 & 0xFF)]);
                if b + 1 < w {
                    self.e(Mn::Jr, vec![cc(Cc::Nz), lab(&nx)]);
                }
            }
            self.e(Mn::Jp, vec![cc(Cc::Z), lab(&l)]);
            if w > 1 {
                self.label(&nx);
            }
        }
        self.regs[A.idx()] = Reg::Empty;
        self.raw = raw;
        let snap = self.snapshot();
        self.edge2(def);
        if Some(def.block) != self.next_block || !stubs.is_empty() {
            self.e(Mn::Jp, vec![lab(&blabel(def.block))]);
        }
        for (l, t) in stubs {
            self.label(&l);
            self.restore(&snap);
            self.edge2(t);
            self.e(Mn::Jp, vec![lab(&blabel(t.block))]);
        }
    }

    // ------------------------------------------------------------ variables

    /// Where a bound variable can be read now.
    fn bind_loc(&self, b: Bind) -> VarLoc {
        let v = match b {
            Bind::K(c) => return VarLoc::Const(c),
            Bind::Undef => return VarLoc::Undef,
            Bind::V(v) => v,
        };
        match self.rm(v) {
            Some(Remat::Num(x)) => return VarLoc::Const(*x as i64),
            Some(Remat::Sym(i)) => return VarLoc::Addr(i.clone()),
            Some(Remat::Frame(_) | Remat::Byte { .. } | Remat::Iy(_)) => return VarLoc::Undef,
            None => {}
        }
        if self.in_mem(v) {
            return match self.home[v.0 as usize] {
                Some(Home::Static(o)) => VarLoc::Static(Imm::sym(&self.fsym, o)),
                Some(Home::Ix(d)) => VarLoc::Frame(d),
                None => VarLoc::Undef,
            };
        }
        let name = |x: R8| x.name().to_ascii_uppercase();
        match self.w(v) {
            1 => match self.find8(v, 0, None) {
                Some(x) => VarLoc::Regs(vec![name(x)]),
                None => VarLoc::Undef,
            },
            2 => match (self.find8(v, 0, None), self.find8(v, 1, None)) {
                (Some(lo), Some(hi)) => VarLoc::Regs(vec![name(lo), name(hi)]),
                _ => VarLoc::Undef,
            },
            _ => VarLoc::Undef,
        }
    }

    /// Report variables whose location changed (events go to the next
    /// line).
    pub(super) fn track_vars(&mut self) {
        if !self.track {
            return;
        }
        for k in 0..self.bound.len() {
            let (var, b) = self.bound[k];
            let loc = self.bind_loc(b);
            match self.shown.iter().position(|(v, _)| *v == var) {
                Some(i) if self.shown[i].1 == loc => {}
                Some(i) => {
                    self.shown[i].1 = loc.clone();
                    self.events.push(Event::Var { var, loc });
                }
                None => {
                    self.shown.push((var, loc.clone()));
                    self.events.push(Event::Var { var, loc });
                }
            }
        }
    }

    /// A block starts: its bindings replace the previous block's.
    pub(super) fn bind_block(&mut self, b: BlockId) {
        self.deferred.clear();
        self.bound = self.in_bind[b.0 as usize].clone();
        for k in 0..self.shown.len() {
            let var = self.shown[k].0;
            if !self.bound.iter().any(|(v, _)| *v == var) && self.shown[k].1 != VarLoc::Undef {
                self.shown[k].1 = VarLoc::Undef;
                self.events.push(Event::Var { var, loc: VarLoc::Undef });
            }
        }
        self.track_vars();
    }

    pub(super) fn bind_var(&mut self, var: u32, b: Bind) {
        if self.line_flags & lf::STMT != 0 {
            self.deferred.retain(|(v, _)| *v != var);
            self.deferred.push((var, b));
            return;
        }
        self.bound.retain(|(v, _)| *v != var);
        self.bound.push((var, b));
        self.track_vars();
    }

    // ------------------------------------------------------------ choice

    /// Boundary locations for the next attempt, from what the previous
    /// attempt `g` learnt: classes by benefit (uses after a block start,
    /// values kept at block ends, weighted by loop depth), each given the
    /// register with the best benefit less the cost of the blocks that
    /// write it while the class is live, if positive.
    /// Boundary locations for the next attempt: classes by benefit (uses
    /// and live-outs weighted by loop depth) minus `scale` times the
    /// penalty of the registers `g` wrote while they were live.
    pub(crate) fn choose(g: &Gen, scale: i64) -> Vec<Option<Place>> {
        let f = g.f;
        let nv = f.vtypes.len();
        let mut out: Vec<Option<Place>> = vec![None; nv];
        let Some(lv) = g.live.as_ref() else { return out };
        let nb = f.blocks.len();
        let ok = |v: Value| g.rm(v).is_none() && matches!(g.w(v), 1 | 2);
        // Per class: blocks where it arrives (S) and leaves (T).
        let mut s_in: Vec<Vec<usize>> = vec![Vec::new(); nv];
        let mut t_out: Vec<Vec<usize>> = vec![Vec::new(); nv];
        let mut sets: Vec<Vec<u32>> = Vec::new();
        let mut bad = vec![false; nv];
        for b in 0..nb {
            let mut s: Vec<u32> = lv.live_in[b].iter().chain(f.blocks[b].params.iter().copied()).filter(|v| b != 0 || !f.blocks[0].params.contains(v)).map(|v| {
                if !ok(v) {
                    bad[g.class[v.0 as usize] as usize] = true;
                }
                g.class[v.0 as usize]
            }).collect();
            s.sort();
            s.dedup();
            let mut t: Vec<u32> = lv.live_out[b].iter().map(|v| g.class[v.0 as usize]).collect();
            t.sort();
            t.dedup();
            for c in &s {
                s_in[*c as usize].push(b);
            }
            for c in &t {
                t_out[*c as usize].push(b);
            }
            sets.push(s);
            sets.push(t);
        }
        // Classes with any member not fit for a register stay in memory.
        for v in 0..nv {
            if !ok(Value(v as u32)) && g.class[v] as usize != v {
                bad[g.class[v] as usize] = true;
            }
        }
        // Uses per (class, block), with the weight of the use: an argument
        // on an edge out of a loop is passed as often as the edge is taken.
        let dep = |b: usize| g.bw.get(b).copied().unwrap_or(1);
        let mut used: Vec<Vec<u32>> = vec![Vec::new(); nv];
        let mut use_wt: Vec<HashMap<u32, i64>> = vec![HashMap::new(); nv];
        for (b, blk) in f.blocks.iter().enumerate() {
            let mut add = |u: Value, d: u64| {
                let c = g.class[u.0 as usize] as usize;
                if !used[c].contains(&(b as u32)) {
                    used[c].push(b as u32);
                }
                let w = use_wt[c].entry(b as u32).or_insert(0);
                *w = (*w).max(d as i64);
            };
            for u in blk.insts.iter().filter(|i| !i.op.is_debug()).flat_map(|i| i.op.uses()) {
                add(u, dep(b));
            }
            match &blk.term {
                Term::CondBr(c, ..) | Term::Switch(c, ..) | Term::Ret(Some(c)) => add(*c, dep(b)),
                _ => {}
            }
            for t in blk.term.targets() {
                for a in &t.args {
                    add(*a, dep(b).min(dep(t.block.0 as usize)));
                }
            }
        }
        let mut defd: Vec<Vec<u32>> = vec![Vec::new(); nv];
        for (b, blk) in f.blocks.iter().enumerate() {
            for r in blk.insts.iter().filter_map(|i| i.res) {
                let c = g.class[r.0 as usize] as usize;
                if !defd[c].contains(&(b as u32)) {
                    defd[c].push(b as u32);
                }
            }
        }
        let wt = |b: usize| g.bw.get(b).copied().unwrap_or(1) as i64;
        let mut cands: Vec<(i64, usize)> = Vec::new();
        for c in 0..nv {
            if g.class[c] as usize != c || bad[c] || (s_in[c].is_empty() && t_out[c].is_empty()) {
                continue;
            }
            let mut ben = 0i64;
            for &b in &s_in[c] {
                if let Some(w) = use_wt[c].get(&(b as u32)) {
                    ben += 10 * w;
                }
            }
            // Leaving a block in a register saves a store when the value
            // was computed or used there (not when it merely passes by).
            for &b in &t_out[c] {
                if used[c].contains(&(b as u32)) || defd[c].contains(&(b as u32)) {
                    ben += 7 * wt(b);
                }
            }
            if ben > 0 {
                cands.push((ben, c));
            }
        }
        cands.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut taken: Vec<(usize, Place)> = Vec::new();
        let interferes = |a: usize, b: usize| sets.iter().any(|s| s.contains(&(a as u32)) && s.contains(&(b as u32)));
        for (ben, c) in cands {
            let opts: Vec<Place> = if g.w(Value(c as u32)) == 2 {
                vec![Place::R16(BC), Place::R16(DE), Place::R16(HL)]
            } else {
                [B, C, D, E, L, H].into_iter().map(Place::R8).collect()
            };
            let mut best: Option<(i64, Place)> = None;
            for p in opts {
                if taken.iter().any(|(o, q)| overlaps(*q, p) && interferes(*o, c)) {
                    continue;
                }
                let m = place_regs(p);
                // A pair is usually written whole: one clobber.
                let pen: i64 = (0..7).filter(|k| m >> k & 1 != 0).map(|k| 10 * g.pen[c][k] as i64).max().unwrap_or(0);
                // (DJNZ against `dec r / jr nz`: 3 T and a byte a trip)
                let djnz = match g.djnz_ctr.iter().find(|(v, _)| g.class[v.0 as usize] as usize == c) {
                    Some((_, latch)) if p == Place::R8(B) => 4 * wt(latch.0 as usize),
                    _ => 0,
                };
                let score = ben - scale * pen + djnz;
                if score > 0 && best.is_none_or(|(s, _)| score > s) {
                    best = Some((score, p));
                }
            }
            if let Some((_, p)) = best {
                taken.push((c, p));
                out[c] = Some(p);
            }
        }
        out
    }
}
