//! Quick, non-optimal parsing: greedy longest match in a small window with
//! short hash chains, a copy from the last offset whenever one is possible
//! right after a literal, and a one-step lazy check.

use super::{Block, MAX_LENGTH, elias_bits, offset_bits};

const NONE: u32 = u32::MAX;
const CHAIN: usize = 16;

fn common(d: &[u8], i: usize, o: usize) -> usize {
    let max = (d.len() - i).min(MAX_LENGTH);
    let mut n = 0;
    while n < max && d[i + n] == d[i + n - o] {
        n += 1;
    }
    n
}

struct Finder {
    head: Vec<u32>,
    prev: Vec<u32>,
    window: usize,
}

impl Finder {
    fn key(d: &[u8], i: usize) -> usize {
        (d[i] as usize) << 8 | d[i + 1] as usize
    }

    /// Best (offset, length) at `i`: longest, cheapest offset on ties.
    fn best(&self, d: &[u8], i: usize) -> Option<(usize, usize)> {
        if i + 1 >= d.len() {
            return None;
        }
        let mut best: Option<(usize, usize)> = None;
        let mut q = self.head[Self::key(d, i)];
        let mut steps = 0;
        while q != NONE && steps < CHAIN {
            let o = i - q as usize;
            if o > self.window {
                break;
            }
            steps += 1;
            let l = common(d, i, o);
            if best.is_none_or(|(_, bl)| l > bl) {
                best = Some((o, l));
            }
            q = self.prev[q as usize];
        }
        best.filter(|&(_, l)| l >= 2)
    }

    fn add(&mut self, d: &[u8], i: usize) {
        if i + 1 < d.len() {
            let h = Self::key(d, i);
            self.prev[i] = self.head[h];
            self.head[h] = i as u32;
        }
    }
}

/// Bits saved per byte by a new-offset copy (negative: not worth it).
fn gain(o: usize, l: usize) -> i64 {
    8 * l as i64 - (offset_bits(o) + elias_bits(l - 1)) as i64
}

pub(crate) fn parse(d: &[u8], window: usize) -> Vec<Block> {
    let n = d.len();
    let mut f = Finder { head: vec![NONE; 1 << 16], prev: vec![NONE; n], window };
    let mut blocks = Vec::new();
    let mut lit = 0usize; // length of the current literal run
    let mut rep = 1usize;
    let mut i = 0;
    let flush = |blocks: &mut Vec<Block>, lit: &mut usize| {
        if *lit > 0 {
            blocks.push(Block::Literal(*lit));
            *lit = 0;
        }
    };
    while i < n {
        // A copy from the last offset right after a literal is very cheap.
        if lit > 0 && rep <= i {
            let l = common(d, i, rep);
            if l >= 1 {
                let m = f.best(d, i);
                if m.is_none_or(|(o, ml)| gain(o, ml) <= 8 * l as i64 - 1 - elias_bits(l) as i64) {
                    flush(&mut blocks, &mut lit);
                    blocks.push(Block::Rep(l));
                    for p in i..i + l {
                        f.add(d, p);
                    }
                    i += l;
                    continue;
                }
            }
        }
        if i > 0
            && let Some((o, l)) = f.best(d, i)
            && gain(o, l) > 0
        {
            // Lazy: a longer match one byte later wins.
            f.add(d, i);
            let later = f.best(d, i + 1);
            if later.is_some_and(|(o2, l2)| gain(o2, l2) > gain(o, l) + 9) {
                lit += 1;
                i += 1;
                continue;
            }
            flush(&mut blocks, &mut lit);
            blocks.push(Block::Match { offset: o, len: l });
            rep = o;
            for p in i + 1..i + l {
                f.add(d, p);
            }
            i += l;
            continue;
        }
        f.add(d, i);
        lit += 1;
        i += 1;
    }
    flush(&mut blocks, &mut lit);
    blocks
}
