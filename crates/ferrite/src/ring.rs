//! Lock-free single-producer / single-consumer ring of `f32` samples.
//!
//! The samples are stored as `AtomicU32` bit patterns with relaxed ordering;
//! the indices publish them with release/acquire. That keeps the ring free of
//! `unsafe` while compiling to plain loads and stores. Indices count up
//! forever (wrapping) and are masked into the power-of-two buffer.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

struct Shared {
    buf: Box<[AtomicU32]>,
    mask: usize,
    /// Next slot the producer writes.
    head: AtomicUsize,
    /// Next slot the consumer reads.
    tail: AtomicUsize,
}

pub struct Producer {
    shared: Arc<Shared>,
}

pub struct Consumer {
    shared: Arc<Shared>,
}

/// A ring holding at least `capacity` samples.
pub fn ring(capacity: usize) -> (Producer, Consumer) {
    let cap = capacity.max(2).next_power_of_two();
    let buf: Box<[AtomicU32]> = (0..cap).map(|_| AtomicU32::new(0)).collect();
    let shared = Arc::new(Shared { buf, mask: cap - 1, head: AtomicUsize::new(0), tail: AtomicUsize::new(0) });
    (Producer { shared: shared.clone() }, Consumer { shared })
}

impl Shared {
    fn len(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Acquire);
        head.wrapping_sub(tail)
    }
}

impl Producer {
    #[cfg(test)]
    pub fn capacity(&self) -> usize {
        self.shared.buf.len()
    }

    /// Samples waiting to be consumed.
    pub fn len(&self) -> usize {
        self.shared.len()
    }

    /// Append as many samples as fit; returns how many were written.
    pub fn push_slice(&mut self, data: &[f32]) -> usize {
        let s = &*self.shared;
        let head = s.head.load(Ordering::Relaxed);
        let tail = s.tail.load(Ordering::Acquire);
        let free = s.buf.len() - head.wrapping_sub(tail);
        let n = data.len().min(free);
        for (i, &v) in data[..n].iter().enumerate() {
            s.buf[head.wrapping_add(i) & s.mask].store(v.to_bits(), Ordering::Relaxed);
        }
        s.head.store(head.wrapping_add(n), Ordering::Release);
        n
    }
}

impl Consumer {
    pub fn len(&self) -> usize {
        self.shared.len()
    }

    /// Move up to `out.len()` samples into `out`; returns how many were read.
    pub fn pop_slice(&mut self, out: &mut [f32]) -> usize {
        let s = &*self.shared;
        let tail = s.tail.load(Ordering::Relaxed);
        let head = s.head.load(Ordering::Acquire);
        let n = out.len().min(head.wrapping_sub(tail));
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = f32::from_bits(s.buf[tail.wrapping_add(i) & s.mask].load(Ordering::Relaxed));
        }
        s.tail.store(tail.wrapping_add(n), Ordering::Release);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifo_order_and_capacity() {
        let (mut p, mut c) = ring(5);
        assert_eq!(p.capacity(), 8);
        assert_eq!(p.push_slice(&[1.0, 2.0, 3.0]), 3);
        let mut out = [0.0; 2];
        assert_eq!(c.pop_slice(&mut out), 2);
        assert_eq!(out, [1.0, 2.0]);
        assert_eq!(p.push_slice(&[4.0; 10]), 7);
        assert_eq!(p.len(), 8);
        let mut out = [0.0; 16];
        assert_eq!(c.pop_slice(&mut out), 8);
        assert_eq!(&out[..2], &[3.0, 4.0]);
        assert_eq!(c.len(), 0);
    }

    #[test]
    fn threads() {
        let (mut p, mut c) = ring(1024);
        let total = 200_000usize;
        let t = std::thread::spawn(move || {
            let mut next = 0usize;
            let mut buf = [0.0f32; 64];
            while next < total {
                let n = c.pop_slice(&mut buf);
                for v in &buf[..n] {
                    assert_eq!(*v as usize, next);
                    next += 1;
                }
            }
        });
        let mut i = 0usize;
        while i < total {
            let chunk: Vec<f32> = (i..(i + 100).min(total)).map(|v| v as f32).collect();
            i += p.push_slice(&chunk);
        }
        t.join().unwrap();
    }
}
