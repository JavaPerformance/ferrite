//! Test and diagnosis helpers: a clock that can be driven by hand, an
//! in-memory datagram network, and [`Lossy`], a wrapper that gives any
//! transport latency, jitter, loss, duplication and reordering.
//!
//! With a [`ManualClock`] and [`MemNetwork`] a whole two-player session runs
//! in one thread, deterministically and faster than real time; `Lossy` over
//! a [`crate::UdpTransport`] simulates a bad link on real sockets.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::transport::Transport;

/// Where the session (and `Lossy`) get the time from.
#[derive(Clone, Debug, Default)]
pub enum Clock {
    /// `Instant::now()`.
    #[default]
    System,
    /// A clock advanced by hand (tests, simulations).
    Manual(Arc<ManualClock>),
}

impl Clock {
    pub fn now(&self) -> Instant {
        match self {
            Clock::System => Instant::now(),
            Clock::Manual(c) => c.now(),
        }
    }

    /// A new manual clock starting now, and a handle to advance it.
    pub fn manual() -> (Clock, Arc<ManualClock>) {
        let c = Arc::new(ManualClock::new());
        (Clock::Manual(c.clone()), c)
    }
}

#[derive(Debug)]
pub struct ManualClock {
    base: Instant,
    micros: AtomicU64,
}

impl ManualClock {
    pub fn new() -> ManualClock {
        ManualClock { base: Instant::now(), micros: AtomicU64::new(0) }
    }

    pub fn now(&self) -> Instant {
        self.base + Duration::from_micros(self.micros.load(Ordering::SeqCst))
    }

    pub fn advance(&self, d: Duration) {
        self.micros.fetch_add(d.as_micros() as u64, Ordering::SeqCst);
    }
}

impl Default for ManualClock {
    fn default() -> Self {
        ManualClock::new()
    }
}

/// xorshift64*: small, seedable, good enough for simulations.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in [0, n) (n > 0).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }

    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }
}

/// How `Lossy` mistreats the packets it sends.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkConfig {
    /// One-way latency added to every packet.
    pub delay: Duration,
    /// Plus a uniformly random extra 0..jitter (reorders packets sent
    /// closer together than the jitter).
    pub jitter: Duration,
    /// Probability that a packet is dropped (0.0 - 1.0).
    pub loss: f64,
    /// Probability that a packet is delivered twice (the copy with its own
    /// random delay).
    pub duplicate: f64,
    /// Probability that a packet is held back an extra 20-80 ms (arrives
    /// after packets sent later).
    pub reorder: f64,
    pub seed: u64,
}

impl Default for LinkConfig {
    fn default() -> Self {
        LinkConfig {
            delay: Duration::ZERO,
            jitter: Duration::ZERO,
            loss: 0.0,
            duplicate: 0.0,
            reorder: 0.0,
            seed: 1,
        }
    }
}

/// Counters of what `Lossy` did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkStats {
    pub sent: u64,
    pub dropped: u64,
    pub duplicated: u64,
    pub reordered: u64,
    pub delivered: u64,
}

/// Wraps a transport and impairs outgoing packets. Delayed packets are
/// released from inside `send_to` / `recv_from`, so the session (which
/// calls these every frame) drives delivery.
pub struct Lossy<T: Transport> {
    inner: T,
    config: Arc<Mutex<LinkConfig>>,
    clock: Clock,
    rng: Rng,
    /// (release time, sequence for stable ordering, data, destination).
    queue: Vec<(Instant, u64, Vec<u8>, SocketAddr)>,
    seq: u64,
    stats: Arc<Mutex<LinkStats>>,
}

impl<T: Transport> Lossy<T> {
    pub fn new(inner: T, config: LinkConfig, clock: Clock) -> Lossy<T> {
        let rng = Rng::new(config.seed);
        Lossy { inner, config: Arc::new(Mutex::new(config)), clock, rng, queue: Vec::new(), seq: 0, stats: Default::default() }
    }

    /// A handle to the counters (readable after the transport has been
    /// moved into a session).
    pub fn stats_handle(&self) -> Arc<Mutex<LinkStats>> {
        self.stats.clone()
    }

    /// A handle to change the impairments on the fly, also after the
    /// transport has been moved into a session (`loss = 1.0` cuts the
    /// link; packets already in flight still arrive).
    pub fn config_handle(&self) -> Arc<Mutex<LinkConfig>> {
        self.config.clone()
    }

    fn pump(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        let now = self.clock.now();
        self.queue.sort_by_key(|(t, s, _, _)| (*t, *s));
        let due = self.queue.iter().take_while(|(t, ..)| *t <= now).count();
        let mut delivered = 0;
        for (_, _, data, to) in self.queue.drain(..due) {
            // Lost on the wire if the receiver is gone: same as UDP.
            let _ = self.inner.send_to(&data, to);
            delivered += 1;
        }
        self.stats.lock().unwrap().delivered += delivered;
    }

    fn delay(&mut self, config: &LinkConfig) -> Duration {
        let mut d = config.delay;
        let j = config.jitter.as_micros() as u64;
        if j > 0 {
            d += Duration::from_micros(self.rng.below(j + 1));
        }
        d
    }
}

impl<T: Transport> Transport for Lossy<T> {
    fn send_to(&mut self, data: &[u8], to: SocketAddr) -> io::Result<()> {
        let config = self.config.lock().unwrap().clone();
        let (mut dropped, mut duplicated, mut reordered) = (0, 0, 0);
        if self.rng.chance(config.loss) {
            dropped = 1;
        } else {
            let copies = if self.rng.chance(config.duplicate) {
                duplicated = 1;
                2
            } else {
                1
            };
            for _ in 0..copies {
                let mut d = self.delay(&config);
                if self.rng.chance(config.reorder) {
                    reordered += 1;
                    d += Duration::from_millis(20 + self.rng.below(61));
                }
                let at = self.clock.now() + d;
                self.seq += 1;
                self.queue.push((at, self.seq, data.to_vec(), to));
            }
        }
        {
            let mut s = self.stats.lock().unwrap();
            s.sent += 1;
            s.dropped += dropped;
            s.duplicated += duplicated;
            s.reordered += reordered;
        }
        self.pump();
        Ok(())
    }

    fn recv_from(&mut self, buf: &mut [u8]) -> io::Result<Option<(usize, SocketAddr)>> {
        self.pump();
        self.inner.recv_from(buf)
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }
}

type Mailboxes = HashMap<SocketAddr, VecDeque<(Vec<u8>, SocketAddr)>>;

/// An in-memory datagram network: endpoints with made-up addresses that
/// deliver instantly and in order (wrap them in `Lossy` for a bad link).
#[derive(Clone, Default)]
pub struct MemNetwork {
    boxes: Arc<Mutex<Mailboxes>>,
}

impl MemNetwork {
    pub fn new() -> MemNetwork {
        MemNetwork::default()
    }

    /// An endpoint at `addr` (e.g. "10.0.0.1:7777").
    pub fn endpoint(&self, addr: SocketAddr) -> MemTransport {
        self.boxes.lock().unwrap().insert(addr, VecDeque::new());
        MemTransport { addr, boxes: self.boxes.clone() }
    }
}

pub struct MemTransport {
    addr: SocketAddr,
    boxes: Arc<Mutex<Mailboxes>>,
}

impl Transport for MemTransport {
    fn send_to(&mut self, data: &[u8], to: SocketAddr) -> io::Result<()> {
        if let Some(q) = self.boxes.lock().unwrap().get_mut(&to) {
            q.push_back((data.to_vec(), self.addr));
        }
        Ok(())
    }

    fn recv_from(&mut self, buf: &mut [u8]) -> io::Result<Option<(usize, SocketAddr)>> {
        let mut boxes = self.boxes.lock().unwrap();
        let Some((data, from)) = boxes.get_mut(&self.addr).and_then(|q| q.pop_front()) else {
            return Ok(None);
        };
        let n = data.len().min(buf.len());
        buf[..n].copy_from_slice(&data[..n]);
        Ok(Some((n, from)))
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.addr)
    }
}

impl Drop for MemTransport {
    fn drop(&mut self) {
        if let Ok(mut b) = self.boxes.lock() {
            b.remove(&self.addr);
        }
    }
}
