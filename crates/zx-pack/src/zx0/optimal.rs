//! Near-optimal parsing: a forward dynamic programme over positions.
//!
//! The decoder state that matters for the future is (position, last
//! offset, whether the last block was a literal). Every position keeps up
//! to `arrivals` cheapest such states ("arrivals"), each remembering the
//! block that led to it. From each arrival at position `i`:
//!
//! * after a copy (or at the start): a literal run of one byte begins;
//! * after a literal: the run extends by one byte (the run's cost is
//!   recomputed from its start, so the Elias length code stays exact), and
//!   copies from the last offset of every length are tried;
//! * copies from a new offset only depend on the cost so far, so they are
//!   tried from the cheapest arrival only, for each match the match finder
//!   reports (closest offset first, each longer than the previous) and
//!   each length up to a cap (plus the full length).
//!
//! The result is compared with an exact optimal parse in the tests.

use super::{Block, MAX_LENGTH, elias_bits, offset_bits};

const START: u8 = 0;
const LIT: u8 = 1;
const REP: u8 = 2;
const NEW: u8 = 3;
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Default)]
struct Arrival {
    cost: u32,
    /// Last offset after this block.
    rep: u16,
    kind: u8,
    /// Arrival index at `from` this block continues from.
    idx: u8,
    /// Position where the block started.
    from: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub arrivals: usize,
    /// Hash chain steps per position.
    pub chain: usize,
    /// Copy lengths tried exhaustively up to this; longer copies only at
    /// their full length.
    pub len_cap: usize,
    /// Matches that are not longer than a closer one are also tried (for
    /// their last offset), up to this many per position.
    pub extra: usize,
    pub window: usize,
}

impl Params {
    pub fn for_window(window: usize) -> Params {
        Params { arrivals: 32, chain: 1024, len_cap: 64, extra: 32, window }
    }
}

struct Parser<'a> {
    data: &'a [u8],
    k: usize,
    arr: Vec<Arrival>,
    cnt: Vec<u8>,
    /// Per offset: (position, length) of the last match length computed,
    /// so the length at a later position inside that match is free.
    memo: Vec<(u32, u32)>,
}

impl Parser<'_> {
    fn insert(&mut self, t: usize, a: Arrival) {
        let k = self.k;
        let c = self.cnt[t] as usize;
        let slots = &mut self.arr[t * k..t * k + k];
        let lit = a.kind == LIT;
        let mut at = None;
        for (s, slot) in slots.iter().enumerate().take(c) {
            if slot.rep == a.rep && (slot.kind == LIT) == lit {
                if a.cost >= slot.cost {
                    return;
                }
                at = Some(s);
                break;
            }
        }
        let mut s = match at {
            Some(s) => s,
            None if c < k => {
                self.cnt[t] += 1;
                c
            }
            None => {
                if a.cost >= slots[k - 1].cost {
                    return;
                }
                k - 1
            }
        };
        slots[s] = a;
        while s > 0 && slots[s - 1].cost > slots[s].cost {
            slots.swap(s - 1, s);
            s -= 1;
        }
    }

    /// Length of the match at `i` with offset `o` (`o <= i`), not capped.
    fn match_len(&mut self, i: usize, o: usize) -> usize {
        let (p, l) = self.memo[o];
        if p != NONE && (p as usize) <= i && i - (p as usize) < l as usize {
            return l as usize - (i - p as usize);
        }
        let d = self.data;
        let max = d.len() - i;
        let mut n = 0;
        while n < max && d[i + n] == d[i + n - o] {
            n += 1;
        }
        self.memo[o] = (i as u32, n as u32);
        n
    }
}

/// Lengths worth trying for a copy of up to `max` bytes, from `min`.
fn lengths(min: usize, max: usize, cap: usize) -> impl Iterator<Item = usize> {
    let top = max.min(cap);
    (min..=top).chain((max > top).then_some(max))
}

pub(crate) fn parse(data: &[u8], p: &Params) -> Vec<Block> {
    let n = data.len();
    let k = p.arrivals.clamp(1, 32);
    let mut ps = Parser {
        data,
        k,
        arr: vec![Arrival::default(); (n + 1) * k],
        cnt: vec![0; n + 1],
        memo: vec![(NONE, 0); p.window + 1],
    };
    ps.arr[0] = Arrival { cost: 0, rep: 1, kind: START, idx: 0, from: 0 };
    ps.cnt[0] = 1;

    // Hash chains over byte pairs.
    let mut head = vec![NONE; 1 << 16];
    let mut prev = vec![NONE; n];
    let key = |i: usize| (data[i] as usize) << 8 | data[i + 1] as usize;
    let mut cands: Vec<(usize, usize)> = Vec::with_capacity(64);

    for i in 0..n {
        let c = ps.cnt[i] as usize;
        for j in 0..c {
            let a = ps.arr[i * k + j];
            if a.kind == LIT {
                // Extend the literal run.
                let from = a.from as usize;
                let base = ps.arr[from * k + a.idx as usize];
                let len = i + 1 - from;
                let cost = base.cost + (base.kind != START) as u32 + elias_bits(len) + 8 * len as u32;
                ps.insert(i + 1, Arrival { cost, ..a });
                // Copy from the last offset.
                let r = a.rep as usize;
                if r <= i {
                    let l = ps.match_len(i, r).min(MAX_LENGTH);
                    for len in lengths(1, l, p.len_cap) {
                        let cost = a.cost + 1 + elias_bits(len);
                        ps.insert(i + len, Arrival { cost, rep: a.rep, kind: REP, idx: j as u8, from: i as u32 });
                    }
                }
            } else {
                let cost = a.cost + (a.kind != START) as u32 + elias_bits(1) + 8;
                ps.insert(i + 1, Arrival { cost, rep: a.rep, kind: LIT, idx: j as u8, from: i as u32 });
            }
        }

        // New offsets, from the cheapest arrival.
        if i + 1 < n {
            cands.clear();
            let mut best = 1usize;
            let mut extra = 0;
            let mut q = head[key(i)];
            let mut steps = 0;
            while q != NONE && steps < p.chain {
                let o = i - q as usize;
                if o > p.window {
                    break;
                }
                steps += 1;
                let reject = i + best < n && data[i + best] != data[q as usize + best];
                if !reject || extra < p.extra {
                    let l = ps.match_len(i, o).min(MAX_LENGTH);
                    if l > best {
                        best = l;
                        cands.push((o, l));
                        if i + l == n || l == MAX_LENGTH {
                            break;
                        }
                    } else if extra < p.extra && l >= 2 {
                        extra += 1;
                        cands.push((o, l));
                    }
                }
                q = prev[q as usize];
            }
            let base = ps.arr[i * k].cost;
            for &(o, l) in &cands {
                let ob = base + offset_bits(o);
                for len in lengths(2, l, p.len_cap) {
                    let cost = ob + elias_bits(len - 1);
                    ps.insert(i + len, Arrival { cost, rep: o as u16, kind: NEW, idx: 0, from: i as u32 });
                }
            }
            let h = key(i);
            prev[i] = head[h];
            head[h] = i as u32;
        }
    }

    // Walk back from the cheapest arrival at the end.
    let mut blocks = Vec::new();
    let mut t = n;
    let mut j = 0usize;
    while t > 0 {
        let a = ps.arr[t * k + j];
        let from = a.from as usize;
        let len = t - from;
        blocks.push(match a.kind {
            LIT => Block::Literal(len),
            REP => Block::Rep(len),
            _ => Block::Match { offset: a.rep as usize, len },
        });
        t = from;
        j = a.idx as usize;
    }
    blocks.reverse();
    blocks
}
