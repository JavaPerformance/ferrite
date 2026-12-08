//! When to emulate the next frame, and how much sound it should produce.
//!
//! The emulation is paced by the amount of queued sound:
//!
//! * Frames are due on a steady frame clock (1 / `Model::frame_hz()`), so
//!   they come out evenly spaced however the audio driver sizes its
//!   callbacks.
//! * The audio queue overrides the clock: whenever it drops below the low
//!   watermark (a fraction of the target), a frame runs at once; when it is
//!   far above the target, the frame's sound is dropped.
//!   After a gap (pause, fast-forward, underrun) the queue is refilled with
//!   silence up to the target, which restarts playback without a burst of
//!   emulated frames.
//! * Dynamic rate control keeps the queue at the target in between: the
//!   sample rate given to the machine is nudged by at most ±0.5 %,
//!   proportionally to the (smoothed) queue error plus a slow integral trim.
//!   It converges to the ratio between the sound card's clock and the system
//!   clock, so the queue neither drains nor grows and the guards above stay
//!   idle in steady state.
//!
//! Without a sound device the frame clock alone paces the emulation.
//! Everything here is plain arithmetic on seconds and sample frames so it can
//! be tested with a simulated clock.

/// Largest rate correction (±0.5 %).
pub const MAX_CORRECTION: f64 = 0.005;
/// Proportional gain: full correction at 50 % queue error.
const KP: f64 = MAX_CORRECTION / 0.5;
/// Integral gain per frame.
const KI: f64 = 2.0e-5;
/// Smoothing of the measured queue level (per frame).
const ALPHA: f64 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision {
    /// Emulate a frame now.
    Run,
    /// Nothing to do for this many seconds (or until a command arrives).
    Wait(f64),
    /// The audio queue ran dry: push this many frames of silence, then poll again.
    Refill(usize),
}

/// Counters for diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PacerStats {
    /// Frames run on the clock.
    pub clock: u64,
    /// Frames run early because the queue was below the low watermark.
    pub guard: u64,
    /// Silence refills after the device ran dry.
    pub refills: u64,
    /// Stalls dropped from the clock.
    pub resyncs: u64,
    /// Frames run on a display vertical blank (display sync).
    pub vblank: u64,
}

#[derive(Clone, Debug)]
pub struct Pacer {
    pub stats: PacerStats,
    frame_period: f64,
    next_due: f64,
    /// Target queue level, sample frames.
    target: f64,
    /// Device rate, sample frames per second.
    rate: f64,
    q_avg: Option<f64>,
    integral: f64,
    correction: f64,
}

impl Pacer {
    pub fn new(frame_hz: f64, device_rate: f64, latency_s: f64) -> Pacer {
        Pacer {
            stats: PacerStats::default(),
            frame_period: 1.0 / frame_hz,
            next_due: 0.0,
            target: (latency_s * device_rate).max(1.0),
            rate: device_rate,
            q_avg: None,
            integral: 0.0,
            correction: 0.0,
        }
    }

    pub fn set_frame_hz(&mut self, hz: f64) {
        self.frame_period = 1.0 / hz;
    }

    pub fn set_latency(&mut self, latency_s: f64) {
        self.target = (latency_s * self.rate).max(1.0);
        self.q_avg = None;
    }

    pub fn frame_period(&self) -> f64 {
        self.frame_period
    }

    pub fn target_frames(&self) -> f64 {
        self.target
    }

    /// Below this the next frame runs immediately.
    pub fn low_watermark(&self) -> f64 {
        self.target * 0.35
    }

    /// Above this a frame's sound is dropped.
    pub fn high_watermark(&self) -> f64 {
        self.target * 1.5 + self.rate * self.frame_period
    }

    /// The current rate correction factor (1.0 = none).
    pub fn ratio(&self) -> f64 {
        1.0 + self.correction
    }

    /// Smoothed queue level (sample frames).
    pub fn queue_avg(&self) -> Option<f64> {
        self.q_avg
    }

    /// Restart the frame clock at `now` (after a pause or fast-forward).
    pub fn resync(&mut self, now: f64) {
        self.next_due = now;
        self.q_avg = None;
    }

    /// What to do at time `now` (seconds). `queued` is the number of sample
    /// frames waiting in the audio queue, `None` without a sound device;
    /// `starved` is true while the device is outputting silence for lack of data.
    pub fn poll(&mut self, now: f64, queued: Option<f64>, starved: bool) -> Decision {
        if let Some(q) = queued {
            if starved {
                if q < self.target * 0.5 {
                    // Nothing playing: top up with silence so playback
                    // restarts at the target latency, and restart the clock.
                    self.next_due = now;
                    self.q_avg = None;
                    self.stats.refills += 1;
                    return Decision::Refill((self.target - q).ceil().max(1.0) as usize);
                }
                if q >= self.target {
                    // The device has not started (or has stalled): running
                    // ahead would only add latency.
                    self.next_due = now;
                    return Decision::Wait(0.002);
                }
            }
            if q < self.low_watermark() {
                self.next_due = now + self.frame_period;
                self.stats.guard += 1;
                return Decision::Run;
            }
        }
        let late = now - self.next_due;
        if late >= 0.0 {
            // A stall (window drag, disk, debugger) must not be caught up
            // with a burst of frames: drop the lost time.
            if late > 3.0 * self.frame_period {
                self.next_due = now;
                self.stats.resyncs += 1;
            }
            self.next_due += self.frame_period;
            self.stats.clock += 1;
            return Decision::Run;
        }
        Decision::Wait((-late).min(0.010))
    }

    /// Display-synchronised pacing: `ready` says the display has reached the
    /// vertical blank that should show a new frame. The audio guards still
    /// apply; rate control absorbs the difference between the display's
    /// refresh (e.g. 50.00 Hz) and the machine's (50.08 Hz on a 48K).
    pub fn poll_synced(&mut self, now: f64, queued: Option<f64>, starved: bool, ready: bool) -> Decision {
        if let Some(q) = queued {
            if starved {
                if q < self.target * 0.5 {
                    self.q_avg = None;
                    self.stats.refills += 1;
                    return Decision::Refill((self.target - q).ceil().max(1.0) as usize);
                }
                if q >= self.target && !ready {
                    return Decision::Wait(0.002);
                }
            }
            if q < self.low_watermark() {
                self.next_due = now + self.frame_period;
                self.stats.guard += 1;
                return Decision::Run;
            }
        }
        if ready {
            self.next_due = now + self.frame_period;
            self.stats.vblank += 1;
            return Decision::Run;
        }
        // The next vertical blank arrives as a command and wakes the thread.
        Decision::Wait(0.004)
    }

    /// True if this frame's sound should be discarded (queue far too full).
    pub fn overfull(&self, queued: f64) -> bool {
        queued > self.high_watermark()
    }

    /// Feed the queue level measured just before a frame ran; returns the
    /// rate correction factor for the next frame.
    pub fn frame_done(&mut self, queued: f64) -> f64 {
        let avg = match self.q_avg {
            None => queued,
            Some(a) => a + (queued - a) * ALPHA,
        };
        self.q_avg = Some(avg);
        let err = (avg - self.target) / self.target;
        // Integrate only near the target: large errors (start-up, after a
        // stall) are the proportional term's and the watermarks' job, and
        // integrating them would wind up and overshoot.
        if err.abs() < 0.25 {
            self.integral = (self.integral - KI * err).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        }
        self.correction = (self.integral - KP * err).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        self.ratio()
    }
}

/// Queue level between device callbacks: the ring (`ring_frames`) plus the
/// part of the last callback's `chunk_frames` still being played, assuming
/// the device plays it at `rate` from the callback time. Removes the
/// callback sawtooth that would otherwise alias into the rate control.
pub fn queued_estimate(ring_frames: f64, chunk_frames: f64, since_callback_s: f64, rate: f64) -> f64 {
    ring_frames + (chunk_frames - since_callback_s.max(0.0) * rate).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A simulated sound card that consumes `chunk` frames per callback at
    /// `rate * (1 + skew)` frames per second of system time, and an emulator
    /// producing `sample_rate / frame_hz` frames per emulated frame.
    struct Sim {
        pacer: Pacer,
        t: f64,
        queue: f64,
        next_cb: f64,
        cb_base: f64,
        chunk: f64,
        cb_period: f64,
        frac: f64,
        frames: u64,
        underruns: u32,
        starved: bool,
        max_q: f64,
        min_q: f64,
        jitter_seed: u32,
        last_cb: f64,
    }

    const RATE: f64 = 48_000.0;
    const HZ: f64 = 3_500_000.0 / 69_888.0;

    impl Sim {
        fn new(skew: f64, chunk: f64, latency: f64) -> Sim {
            Sim {
                pacer: Pacer::new(HZ, RATE, latency),
                t: 0.0,
                queue: 0.0,
                next_cb: 0.005,
                cb_base: 0.005,
                chunk,
                cb_period: chunk / (RATE * (1.0 + skew)),
                frac: 0.0,
                frames: 0,
                underruns: 0,
                starved: true,
                max_q: 0.0,
                min_q: f64::MAX,
                jitter_seed: 12345,
                last_cb: 0.0,
            }
        }

        fn jitter(&mut self) -> f64 {
            // Small deterministic pseudo-random callback jitter (±1 ms).
            self.jitter_seed = self.jitter_seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((self.jitter_seed >> 16) as f64 / 65_536.0 - 0.5) * 0.002
        }

        /// What the emulation thread measures: the ring plus the part of the
        /// last callback's chunk the device has not played yet.
        fn measured(&self) -> f64 {
            queued_estimate(self.queue, self.chunk, self.t - self.last_cb, RATE)
        }

        fn callback(&mut self) {
            self.last_cb = self.t;
            if self.starved {
                if self.queue >= self.pacer.target_frames() * 0.5 {
                    self.starved = false;
                } else {
                    return;
                }
            }
            if self.queue < self.chunk {
                self.underruns += 1;
                self.queue = 0.0;
                self.starved = true;
            } else {
                self.queue -= self.chunk;
            }
        }

        fn run(&mut self, seconds: f64, measure_after: f64) {
            let end = self.t + seconds;
            while self.t < end {
                // Device callbacks that are due.
                while self.next_cb <= self.t {
                    self.callback();
                    // Callbacks on a steady device clock, each delivered
                    // with up to ±1 ms of scheduling jitter.
                    self.cb_base += self.cb_period;
                    let j = self.jitter();
                    self.next_cb = (self.cb_base + j).max(self.next_cb);
                }
                match self.pacer.poll(self.t, Some(self.measured()), self.starved) {
                    Decision::Run => {
                        let q = self.measured();
                        let ratio = self.pacer.frame_done(q);
                        let n = RATE * ratio / HZ + self.frac;
                        self.frac = n - n.floor();
                        if !self.pacer.overfull(q) {
                            self.queue += n.floor();
                        }
                        self.frames += 1;
                        if self.t > measure_after {
                            self.max_q = self.max_q.max(self.queue);
                            self.min_q = self.min_q.min(q);
                        }
                        // An emulated frame takes about 1 ms.
                        self.t += 0.001;
                    }
                    Decision::Wait(d) => self.t += d.min(self.next_cb - self.t).max(1e-5),
                    Decision::Refill(n) => self.queue += n as f64,
                }
            }
        }
    }

    #[test]
    fn queue_stable_and_correction_converges() {
        for &(skew, chunk) in &[(0.0, 512.0), (0.002, 480.0), (-0.003, 1024.0), (0.001, 2048.0)] {
            let mut sim = Sim::new(skew, chunk, 0.050);
            sim.run(120.0, 20.0);
            let target = sim.pacer.target_frames();
            let avg = sim.pacer.queue_avg().unwrap();
            // The correction compensates the clock skew...
            let corr = sim.pacer.ratio() - 1.0;
            assert!((corr - skew).abs() < 0.0004, "skew {skew} chunk {chunk}: correction {corr:.5}");
            // ...so the queue settles at the target and stays bounded.
            assert!((avg - target).abs() < 0.1 * target, "skew {skew}: avg {avg:.0} target {target:.0}");
            assert!(sim.min_q > 0.0, "skew {skew}: queue drained");
            assert!(sim.max_q < sim.pacer.high_watermark(), "skew {skew}: queue grew to {}", sim.max_q);
            assert_eq!(sim.underruns, 0, "skew {skew} chunk {chunk}: underruns");
            // Frames stay on the steady clock (no extra or dropped frames
            // from the watermark guards).
            let fps = sim.frames as f64 / sim.t;
            assert!((fps - HZ).abs() / HZ < 0.001, "fps {fps:.3} expected {HZ:.3}");
        }
    }

    #[test]
    #[ignore]
    fn trace() {
        let mut sim = Sim::new(0.002, 480.0, 0.050);
        for i in 0..60 {
            sim.run(2.0, 0.0);
            eprintln!(
                "t={:4} ratio={:.5} avg={:.0} q={:.0} frames={} under={}",
                i * 2,
                sim.pacer.ratio(),
                sim.pacer.queue_avg().unwrap_or(0.0),
                sim.queue,
                sim.frames,
                sim.underruns
            );
        }
    }

    #[test]
    fn correction_is_bounded() {
        // A device 2 % fast cannot be followed by rate control alone; the
        // watermark guard keeps the queue from draining anyway.
        let mut sim = Sim::new(0.02, 512.0, 0.050);
        sim.run(30.0, 5.0);
        assert!((sim.pacer.ratio() - 1.0).abs() <= MAX_CORRECTION + 1e-12);
        assert!(sim.underruns <= 1, "underruns {}", sim.underruns);
    }

    /// Display sync: vertical blanks at `refresh` Hz, a frame every `k` of
    /// them; returns (pacer, frames, vblanks, underruns, max queue).
    fn run_synced(refresh: f64, k: u32, seconds: f64) -> (Pacer, u64, u64, u32, f64) {
        let mut sim = Sim::new(0.0, 480.0, 0.040);
        let vb_period = 1.0 / refresh;
        let mut next_vb = 0.0;
        let mut vblanks = 0u64;
        let mut pending = 0u32;
        let mut max_q: f64 = 0.0;
        while sim.t < seconds {
            while sim.next_cb <= sim.t {
                sim.callback();
                sim.cb_base += sim.cb_period;
                let j = sim.jitter();
                sim.next_cb = (sim.cb_base + j).max(sim.next_cb);
            }
            while next_vb <= sim.t {
                vblanks += 1;
                pending += 1;
                next_vb += vb_period;
            }
            let q = sim.measured();
            let ready = pending >= k;
            match sim.pacer.poll_synced(sim.t, Some(q), sim.starved, ready) {
                Decision::Run => {
                    if ready {
                        pending -= k;
                    }
                    let ratio = sim.pacer.frame_done(q);
                    let n = RATE * ratio / HZ + sim.frac;
                    sim.frac = n - n.floor();
                    if !sim.pacer.overfull(q) {
                        sim.queue += n.floor();
                    }
                    sim.frames += 1;
                    if sim.t > 10.0 {
                        max_q = max_q.max(sim.queue);
                    }
                    sim.t += 0.0005;
                }
                Decision::Wait(d) => sim.t += d.min(next_vb - sim.t).min(sim.next_cb - sim.t).max(1e-5),
                Decision::Refill(n) => sim.queue += n as f64,
            }
        }
        (sim.pacer, sim.frames, vblanks, sim.underruns, max_q)
    }

    #[test]
    fn display_sync_locks_to_a_50hz_display() {
        for (refresh, k) in [(50.0, 1), (49.92, 1), (100.0, 2)] {
            let (p, frames, vblanks, underruns, max_q) = run_synced(refresh, k, 120.0);
            // One emulated frame per k vertical blanks, none from the guards.
            assert!(p.stats.guard <= 2, "{refresh} Hz: {} guard frames", p.stats.guard);
            assert!(
                (frames as i64 - (vblanks / k as u64) as i64).abs() <= 3,
                "{refresh} Hz: {frames} frames, {vblanks} vblanks"
            );
            // Rate control makes up the difference to 50.08 Hz.
            let need = HZ / (refresh / k as f64) - 1.0;
            let corr = p.ratio() - 1.0;
            assert!((corr - need).abs() < 0.0004, "{refresh} Hz: correction {corr:.5}, need {need:.5}");
            assert_eq!(underruns, 0, "{refresh} Hz");
            assert!(max_q < p.high_watermark(), "{refresh} Hz: queue {max_q}");
        }
    }

    #[test]
    fn late_device_start_does_not_build_latency() {
        // The sound card starts consuming 200 ms after the emulation.
        let mut sim = Sim::new(0.0, 512.0, 0.050);
        sim.next_cb = 0.2;
        sim.cb_base = 0.2;
        sim.run(20.0, 0.0);
        let target = sim.pacer.target_frames();
        assert!(sim.max_q < target * 1.6, "queue reached {:.0} (target {target:.0})", sim.max_q);
        let avg = sim.pacer.queue_avg().unwrap();
        assert!((avg - target).abs() < 0.1 * target, "avg {avg:.0}");
        assert!((sim.pacer.ratio() - 1.0).abs() < 0.0005, "ratio {}", sim.pacer.ratio());
    }

    #[test]
    fn stall_is_not_caught_up_with_a_burst() {
        let mut p = Pacer::new(50.0, RATE, 0.05);
        p.resync(0.0);
        assert_eq!(p.poll(0.0, None, false), Decision::Run);
        // One second stall: one frame, then back on a regular clock.
        assert_eq!(p.poll(1.0, None, false), Decision::Run);
        match p.poll(1.0005, None, false) {
            Decision::Wait(d) => assert!(d > 0.009),
            other => panic!("expected wait, got {other:?}"),
        }
    }

    #[test]
    fn starved_queue_is_refilled_with_silence() {
        let mut p = Pacer::new(50.0, RATE, 0.05);
        match p.poll(0.0, Some(0.0), true) {
            Decision::Refill(n) => assert_eq!(n, 2400),
            other => panic!("expected refill, got {other:?}"),
        }
    }

    #[test]
    fn timer_pacing_without_audio() {
        let mut p = Pacer::new(HZ, RATE, 0.05);
        let mut t = 0.0;
        let mut frames = 0;
        while t < 10.0 {
            match p.poll(t, None, false) {
                Decision::Run => {
                    frames += 1;
                    t += 0.0005;
                }
                Decision::Wait(d) => t += d,
                Decision::Refill(_) => unreachable!(),
            }
        }
        assert!((frames as f64 - 10.0 * HZ).abs() <= 1.0, "frames {frames}");
    }
}
