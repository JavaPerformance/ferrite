//! The exact optimal ZX0 parse cost, by dynamic programming over every
//! decoder state (position, last offset, last block a literal or a copy).
//! Independent of the library's parser; used to measure how far from
//! optimal it is. O(n * window) time and memory, for inputs of a few KB.
//!
//! With `E(n)` the Elias gamma length of n and `B(i)` the cheapest state at
//! position i:
//!
//! * `M[r](i)`, a copy ending at i with offset r, needs the last `run`
//!   bytes before i to match at offset r: a new-offset copy of length
//!   L in 2..=run costs `B(i-L) + 1 + E(msb) + 7 + E(L-1)`; a last-offset
//!   copy costs `L[r](i-L) + 1 + E(L)` for L in 1..=run.
//! * `L[r](i)`, a literal run ending at i, costs `M[r](j) + 1 + E(i-j) +
//!   8(i-j)` from any earlier copy with the same offset (no flag bit for
//!   the first block, which starts from the initial state, offset 1).
//!
//! The minima over j with a distance-dependent `E(i-j)` use [`ClassMin`]:
//! E is constant on distances [2^c, 2^(c+1)), so one monotone queue per
//! distance class gives the exact minimum.

use std::collections::VecDeque;

const INF: i64 = i64::MAX / 4;

fn e(v: usize) -> i64 {
    2 * (usize::BITS - 1 - v.leading_zeros()) as i64 + 1
}

/// Minimum of `value + E(t - pos)` over pushed items, for queries at
/// non-decreasing `t` > pos. Items must be pushed in increasing `pos`.
#[derive(Default)]
struct ClassMin {
    /// Items not yet at distance 1 from the queries.
    pending: VecDeque<(usize, i64)>,
    classes: Vec<VecDeque<(usize, i64)>>,
}

impl ClassMin {
    fn clear(&mut self) {
        self.pending.clear();
        for c in &mut self.classes {
            c.clear();
        }
    }

    fn push_into(q: &mut VecDeque<(usize, i64)>, item: (usize, i64)) {
        while q.back().is_some_and(|b| b.1 >= item.1) {
            q.pop_back();
        }
        q.push_back(item);
    }

    fn push(&mut self, pos: usize, value: i64) {
        if value >= INF {
            return;
        }
        if self.classes.is_empty() {
            self.classes.resize_with(24, VecDeque::new);
        }
        self.pending.push_back((pos, value));
    }

    fn query(&mut self, t: usize) -> i64 {
        let mut best = INF;
        while let Some(&(p, v)) = self.pending.front() {
            if p >= t {
                break;
            }
            self.pending.pop_front();
            Self::push_into(&mut self.classes[0], (p, v));
        }
        for c in 0..self.classes.len() {
            // Move items whose distance left this class to the next one.
            while let Some(&(p, v)) = self.classes[c].front() {
                if t - p < 2usize << c {
                    break;
                }
                self.classes[c].pop_front();
                if c + 1 < self.classes.len() {
                    Self::push_into(&mut self.classes[c + 1], (p, v));
                }
            }
            if let Some(&(p, v)) = self.classes[c].front() {
                debug_assert!(t - p >= 1 << c);
                best = best.min(v + 2 * c as i64 + 1);
            }
        }
        best
    }
}

/// Minimal size in bytes of a ZX0 stream for `data` (offsets up to
/// `window`), including the end marker.
pub fn optimal_size(data: &[u8], window: usize) -> usize {
    let n = data.len();
    assert!(n > 0);
    let w = window.min(n);
    // Best state at each position; best copy state at each position.
    let mut best = vec![INF; n + 1];
    let mut best_m = vec![INF; n + 1];
    best[0] = 0;
    best_m[0] = 0;
    // Literal runs from any copy: value M(j) - 8j + flag.
    let mut lit_any = ClassMin::default();
    lit_any.push(0, 0);
    // Per offset: literal runs from copies with this offset, and the
    // last-offset copies over the current matching run.
    let mut lit_r: Vec<ClassMin> = (0..=w).map(|_| ClassMin::default()).collect();
    let mut rep_r: Vec<ClassMin> = (0..=w).map(|_| ClassMin::default()).collect();
    lit_r[1].push(0, 0);
    let mut run = vec![0usize; w + 1];
    // g[m] = min over L in 2..=m of best[i-L] + E(L-1).
    let mut g = vec![INF; n + 1];

    for i in 1..=n {
        g[1] = INF;
        for m in 2..=i {
            g[m] = g[m - 1].min(best[i - m].saturating_add(e(m - 1)));
        }
        let mut bm = INF;
        for r in 1..=w.min(i) {
            if i > r && data[i - 1] == data[i - 1 - r] {
                // The literal run state at i-1 with offset r, for copies
                // from the last offset that start there.
                let l = lit_r[r].query(i - 1).saturating_add(8 * (i - 1) as i64);
                if run[r] == 0 {
                    rep_r[r].clear();
                }
                run[r] += 1;
                rep_r[r].push(i - 1, l.saturating_add(1));
            } else {
                run[r] = 0;
                continue;
            }
            let mut m = rep_r[r].query(i);
            if run[r] >= 2 {
                let new = g[run[r]].saturating_add(1 + e((r - 1) / 128 + 1) + 7);
                m = m.min(new);
            }
            if m < INF {
                lit_r[r].push(i, m - 8 * i as i64 + 1);
                bm = bm.min(m);
            }
        }
        best_m[i] = bm;
        let bl = lit_any.query(i).saturating_add(8 * i as i64);
        best[i] = bm.min(bl);
        if bm < INF {
            lit_any.push(i, bm - 8 * i as i64 + 1);
        }
    }
    let bits = best[n] + 1 + e(256);
    (bits as usize).div_ceil(8)
}
