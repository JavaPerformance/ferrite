//! Rewind history: one machine state per frame, bounded by time and memory.
//!
//! Consecutive states differ in very few bytes, so most entries are stored
//! as a run-length coded XOR against a recent keyframe (a full state kept
//! every `KEY_INTERVAL` frames). A 128K state of ~130 KB then typically
//! costs a few hundred bytes per frame.

use std::collections::VecDeque;
use std::sync::Arc;

const KEY_INTERVAL: u32 = 50;
/// Book-keeping cost per entry.
const ENTRY_OVERHEAD: usize = 48;

struct Entry {
    base: Arc<Vec<u8>>,
    /// `None`: the state is `base` itself (a keyframe).
    delta: Option<Vec<u8>>,
}

impl Entry {
    fn cost(&self) -> usize {
        ENTRY_OVERHEAD + self.delta.as_ref().map_or(self.base.len(), |d| d.len())
    }
}

pub struct Rewind {
    entries: VecDeque<Entry>,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    key: Option<Arc<Vec<u8>>>,
    since_key: u32,
}

impl Rewind {
    pub fn new(max_entries: usize, max_bytes: usize) -> Rewind {
        Rewind { entries: VecDeque::new(), bytes: 0, max_entries, max_bytes, key: None, since_key: 0 }
    }

    pub fn configure(&mut self, max_entries: usize, max_bytes: usize) {
        self.max_entries = max_entries.max(1);
        self.max_bytes = max_bytes;
        self.trim();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
        self.key = None;
        self.since_key = 0;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Record a state (the newest).
    pub fn push(&mut self, state: Vec<u8>) {
        let entry = match &self.key {
            Some(key) if self.since_key < KEY_INTERVAL && key.len() == state.len() => {
                self.since_key += 1;
                Entry { base: key.clone(), delta: Some(encode(key, &state)) }
            }
            _ => {
                let key = Arc::new(state);
                self.key = Some(key.clone());
                self.since_key = 0;
                Entry { base: key, delta: None }
            }
        };
        self.bytes += entry.cost();
        self.entries.push_back(entry);
        self.trim();
    }

    /// Remove and return the newest state.
    pub fn pop(&mut self) -> Option<Vec<u8>> {
        let e = self.entries.pop_back()?;
        self.bytes -= e.cost();
        // Start a fresh keyframe when recording resumes.
        self.key = None;
        Some(match e.delta {
            None => Arc::try_unwrap(e.base).unwrap_or_else(|a| (*a).clone()),
            Some(d) => decode(&e.base, &d),
        })
    }

    fn trim(&mut self) {
        while self.entries.len() > self.max_entries || (self.bytes > self.max_bytes && self.entries.len() > 1) {
            if let Some(e) = self.entries.pop_front() {
                self.bytes -= e.cost();
            }
        }
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: usize) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn get_varint(data: &[u8], pos: &mut usize) -> usize {
    let mut v = 0usize;
    let mut shift = 0;
    while let Some(&b) = data.get(*pos) {
        *pos += 1;
        v |= ((b & 0x7F) as usize) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    v
}

/// XOR `state` with `base` and code it as (zero run, literal run, literals)*.
fn encode(base: &[u8], state: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let n = state.len();
    let mut i = 0;
    while i < n {
        let z0 = i;
        while i < n && state[i] == base[i] {
            i += 1;
        }
        let zeros = i - z0;
        if i == n {
            break;
        }
        let l0 = i;
        // A literal run ends at the first stretch of 4 equal bytes.
        while i < n {
            if state[i] == base[i] {
                let mut j = i;
                while j < n && j - i < 4 && state[j] == base[j] {
                    j += 1;
                }
                if j - i >= 4 || j == n {
                    break;
                }
                i = j;
            } else {
                i += 1;
            }
        }
        put_varint(&mut out, zeros);
        put_varint(&mut out, i - l0);
        out.extend(state[l0..i].iter().zip(&base[l0..i]).map(|(s, b)| s ^ b));
    }
    out
}

fn decode(base: &[u8], delta: &[u8]) -> Vec<u8> {
    let mut out = base.to_vec();
    let mut pos = 0;
    let mut i = 0;
    while pos < delta.len() {
        i += get_varint(delta, &mut pos);
        let lits = get_varint(delta, &mut pos);
        for k in 0..lits {
            if let (Some(o), Some(d)) = (out.get_mut(i + k), delta.get(pos + k)) {
                *o ^= d;
            }
        }
        pos += lits;
        i += lits;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(frame: u32) -> Vec<u8> {
        let mut s = vec![0u8; 20_000];
        for (i, b) in s.iter_mut().enumerate() {
            *b = (i * 7 % 251) as u8;
        }
        // A few bytes change every frame, like registers and a sprite.
        s[10] = frame as u8;
        s[11] = (frame >> 8) as u8;
        for k in 0..64 {
            s[5000 + k + (frame as usize % 100)] ^= 0x55;
        }
        s
    }

    #[test]
    fn delta_roundtrip() {
        let a = state(0);
        let b = state(17);
        assert_eq!(decode(&a, &encode(&a, &b)), b);
        assert_eq!(decode(&a, &encode(&a, &a)), a);
        let mut c = a.clone();
        let last = c.len() - 1;
        c[last] ^= 1;
        c[0] ^= 1;
        assert_eq!(decode(&a, &encode(&a, &c)), c);
    }

    #[test]
    fn pops_newest_first_and_compresses() {
        let mut r = Rewind::new(1000, 64 << 20);
        for f in 0..200 {
            r.push(state(f));
        }
        assert_eq!(r.len(), 200);
        // Four keyframes of 20 KB plus small deltas.
        assert!(r.bytes() < 4 * 20_000 + 200 * 400, "bytes {}", r.bytes());
        for f in (150..200).rev() {
            assert_eq!(r.pop().unwrap(), state(f));
        }
        // Recording continues after rewinding.
        r.push(state(1000));
        assert_eq!(r.pop().unwrap(), state(1000));
        assert_eq!(r.pop().unwrap(), state(149));
    }

    #[test]
    fn bounded_by_count_and_memory() {
        let mut r = Rewind::new(30, 64 << 20);
        for f in 0..100 {
            r.push(state(f));
        }
        assert_eq!(r.len(), 30);
        let mut r = Rewind::new(10_000, 50_000);
        for f in 0..500 {
            r.push(state(f));
        }
        assert!(r.bytes() <= 50_000);
        assert_eq!(r.pop().unwrap(), state(499));
    }
}
