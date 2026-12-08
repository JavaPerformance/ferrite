//! Unit tests of the AY against a naive tick-by-tick reference model.

use super::*;

/// Records output changes at absolute CPU times.
struct Rec {
    base: u64,
    events: Vec<(u64, i32, i32)>,
}

impl Rec {
    fn new() -> Self {
        Rec {
            base: 0,
            events: Vec::new(),
        }
    }

    /// (time, left, right) after all changes at each time, without no-ops.
    fn timeline(&self) -> Vec<(u64, i32, i32)> {
        let (mut l, mut r) = (0, 0);
        let mut out: Vec<(u64, i32, i32)> = Vec::new();
        for &(t, dl, dr) in &self.events {
            l += dl;
            r += dr;
            match out.last_mut() {
                Some(last) if last.0 == t => {
                    last.1 = l;
                    last.2 = r;
                }
                _ => out.push((t, l, r)),
            }
        }
        dedup_levels(out)
    }
}

impl Sink for Rec {
    fn add(&mut self, t: u32, left: i32, right: i32) {
        self.events.push((self.base + t as u64, left, right));
    }
}

fn dedup_levels(v: Vec<(u64, i32, i32)>) -> Vec<(u64, i32, i32)> {
    let mut out = Vec::new();
    let (mut l, mut r) = (0, 0);
    for (t, nl, nr) in v {
        if nl != l || nr != r {
            out.push((t, nl, nr));
            l = nl;
            r = nr;
        }
    }
    out
}

/// Straightforward per-tick model, transcribing ayumi's update functions
/// (tone, noise, table-driven envelope segments).
struct Reference {
    chip: AyChip,
    regs: [u8; 16],
    tone_period: [u32; 3],
    tone_count: [u32; 3],
    tone: [u8; 3],
    noise_period: u32,
    noise_count: u32,
    lfsr: u32,
    env_period: u32,
    env_count: u32,
    env_segment: usize,
    envelope: i32,
    amp: [[[i32; 32]; 2]; 3],
}

#[derive(Clone, Copy, PartialEq)]
enum Seg {
    Down,
    Up,
    HoldTop,
    HoldBottom,
}

const SHAPES: [[Seg; 2]; 16] = {
    use Seg::*;
    [
        [Down, HoldBottom],
        [Down, HoldBottom],
        [Down, HoldBottom],
        [Down, HoldBottom],
        [Up, HoldBottom],
        [Up, HoldBottom],
        [Up, HoldBottom],
        [Up, HoldBottom],
        [Down, Down],
        [Down, HoldBottom],
        [Down, Up],
        [Down, HoldTop],
        [Up, Up],
        [Up, HoldTop],
        [Up, Down],
        [Up, HoldBottom],
    ]
};

impl Reference {
    fn new(ay: &Ay) -> Self {
        let mut r = Reference {
            chip: ay.chip,
            regs: [0; 16],
            tone_period: [1; 3],
            tone_count: [0; 3],
            tone: [0; 3],
            noise_period: 1,
            noise_count: 0,
            lfsr: 1,
            env_period: 1,
            env_count: 0,
            env_segment: 0,
            envelope: 0,
            amp: ay.amp,
        };
        r.write(13, 0);
        r
    }

    fn reset_segment(&mut self) {
        let s = SHAPES[(self.regs[13] & 15) as usize][self.env_segment];
        self.envelope = if s == Seg::Down || s == Seg::HoldTop {
            31
        } else {
            0
        };
    }

    fn write(&mut self, r: usize, v: u8) {
        let v = if self.chip == AyChip::Ay8912 {
            v & AY_MASK[r]
        } else {
            v
        };
        self.regs[r] = v;
        let tp = |regs: &[u8; 16], ch: usize| {
            let p = ((regs[ch * 2 + 1] as u32 & 15) << 8) | regs[ch * 2] as u32;
            p.max(1)
        };
        match r {
            0..=5 => self.tone_period[r / 2] = tp(&self.regs, r / 2),
            6 => self.noise_period = (self.regs[6] as u32 & 31).max(1),
            11 | 12 => {
                self.env_period = ((self.regs[11] as u32) | ((self.regs[12] as u32) << 8)).max(1)
            }
            13 => {
                self.env_count = 0;
                self.env_segment = 0;
                self.reset_segment();
            }
            _ => {}
        }
    }

    fn tick(&mut self) {
        for ch in 0..3 {
            self.tone_count[ch] += 1;
            if self.tone_count[ch] >= self.tone_period[ch] {
                self.tone_count[ch] = 0;
                self.tone[ch] ^= 1;
            }
        }
        self.noise_count += 1;
        if self.noise_count >= self.noise_period * 2 {
            self.noise_count = 0;
            let b = (self.lfsr ^ (self.lfsr >> 3)) & 1;
            self.lfsr = (self.lfsr >> 1) | (b << 16);
        }
        self.env_count += 1;
        if self.env_count >= self.env_period {
            self.env_count = 0;
            match SHAPES[(self.regs[13] & 15) as usize][self.env_segment] {
                Seg::Up => {
                    self.envelope += 1;
                    if self.envelope > 31 {
                        self.env_segment ^= 1;
                        self.reset_segment();
                    }
                }
                Seg::Down => {
                    self.envelope -= 1;
                    if self.envelope < 0 {
                        self.env_segment ^= 1;
                        self.reset_segment();
                    }
                }
                _ => {}
            }
        }
    }

    fn output(&self) -> (i32, i32) {
        let mixer = self.regs[7];
        let noise = (self.lfsr & 1) as u8;
        let (mut l, mut r) = (0, 0);
        for ch in 0..3 {
            let t_off = (mixer >> ch) & 1;
            let n_off = (mixer >> (ch + 3)) & 1;
            let gate = (self.tone[ch] | t_off) & (noise | n_off);
            let a = self.regs[8 + ch];
            let idx = if a & 0x10 != 0 {
                self.envelope as usize
            } else {
                ((a as usize & 15) << 1) | 1
            };
            if gate != 0 {
                l += self.amp[ch][0][idx];
                r += self.amp[ch][1][idx];
            }
        }
        (l, r)
    }
}

/// Tiny deterministic PRNG.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// A random register value biased towards audible, event-rich settings.
fn random_write(rng: &mut Rng) -> (u8, u8) {
    let reg = match rng.below(20) {
        16 => rng.below(256) as u8, // anything, often >= 16 (ignored)
        r => (r % 16) as u8,
    };
    let v = match reg {
        0 | 2 | 4 => match rng.below(4) {
            0 => rng.below(4) as u8,
            _ => rng.below(256) as u8,
        },
        1 | 3 | 5 => {
            if rng.below(3) == 0 {
                rng.below(256) as u8
            } else {
                0
            }
        }
        7 => rng.below(256) as u8,
        8..=10 => match rng.below(3) {
            0 => 0x10 | rng.below(256) as u8,
            _ => rng.below(256) as u8,
        },
        11 => rng.below(40) as u8,
        12 => {
            if rng.below(4) == 0 {
                rng.below(3) as u8
            } else {
                0
            }
        }
        _ => rng.below(256) as u8,
    };
    (reg, v)
}

/// Runs a register write schedule (absolute time, register as selected,
/// value) through `Ay` and `Reference` over `frames` frames and compares
/// the complete output timelines.
fn compare_schedule(
    chip: AyChip,
    stereo: StereoMode,
    log: &[(u64, u8, u8)],
    frames: usize,
    what: &str,
) {
    let frame_len: u64 = 70908;
    let mut ay = Ay::new(chip);
    ay.set_stereo(stereo);
    let mut reference = Reference::new(&ay);
    let mut rec = Rec::new();
    let mut w = 0;
    for f in 0..frames as u64 {
        while w < log.len() && log[w].0 < (f + 1) * frame_len {
            ay.select(log[w].1);
            ay.write_to((log[w].0 - f * frame_len) as u32, log[w].2, &mut rec);
            w += 1;
        }
        ay.end_frame_to(frame_len as u32, &mut rec);
        rec.base += frame_len;
    }
    // Reference: ticks at multiples of 16; a write at t comes before a tick
    // at t.
    let end = frames as u64 * frame_len;
    let mut timeline = Vec::new();
    let mut w = 0;
    let mut level = (0, 0);
    let mut tick = 0u64;
    loop {
        while w < log.len() && log[w].0 <= tick && log[w].0 < end {
            if log[w].1 < 16 {
                reference.write(log[w].1 as usize, log[w].2);
            }
            let o = reference.output();
            if o != level {
                timeline.push((log[w].0, o.0, o.1));
                level = o;
            }
            w += 1;
        }
        if tick >= end {
            break;
        }
        reference.tick();
        let o = reference.output();
        if o != level {
            timeline.push((tick, o.0, o.1));
            level = o;
        }
        tick += 16;
    }
    let mut merged: Vec<(u64, i32, i32)> = Vec::new();
    for e in timeline {
        match merged.last_mut() {
            Some(last) if last.0 == e.0 => *last = e,
            _ => merged.push(e),
        }
    }
    let expected = dedup_levels(merged);
    let got = rec.timeline();
    let n = expected.len().min(got.len());
    for i in 0..n {
        assert_eq!(
            got[i],
            expected[i],
            "{what} {chip:?}: event {i} of {}",
            expected.len()
        );
    }
    assert_eq!(got.len(), expected.len(), "{what} {chip:?}: event count");
}

/// Random register stream: `writes` per frame at random times.
fn differential(chip: AyChip, stereo: StereoMode, seed: u64, frames: usize, writes: usize) {
    let mut rng = Rng(seed);
    let frame_len = 70908u64;
    let mut log = Vec::new();
    for f in 0..frames as u64 {
        let mut times: Vec<u64> = (0..writes).map(|_| rng.below(frame_len)).collect();
        times.sort_unstable();
        for t in times {
            let (reg, v) = random_write(&mut rng);
            log.push((f * frame_len + t, reg, v));
        }
    }
    compare_schedule(chip, stereo, &log, frames, &format!("seed {seed}"));
}

#[test]
fn envelope_runs_unheard_then_becomes_audible() {
    // The envelope advances in bulk while no channel uses it; switching a
    // channel to envelope mode later must find it at the right position.
    let mut rng = Rng(77);
    for shape in 0..16u8 {
        for _ in 0..12 {
            let ep = 1 + rng.below(12) as u8;
            let t0 = rng.below(5000);
            let t1 = t0 + 1 + rng.below(140_000);
            let log = [
                (0, 7, 0x3F),
                (0, 11, ep),
                (t0, 13, shape),
                (t1, 8, 0x10),
                (t1 + 1 + rng.below(30_000), 8, 0),
                (t1 + 40_000 + rng.below(30_000), 9, 0x10),
            ];
            let mut log = log.to_vec();
            log.sort_by_key(|e| e.0);
            for chip in [AyChip::Ay8912, AyChip::Ym2149] {
                compare_schedule(
                    chip,
                    StereoMode::Abc,
                    &log,
                    4,
                    &format!("shape {shape} EP {ep}"),
                );
            }
        }
    }
}

#[test]
fn generators_run_unheard_then_become_audible() {
    // Same for tones and noise: long silent stretches, then audible.
    let mut rng = Rng(78);
    for _ in 0..200 {
        let t1 = 1 + rng.below(200_000);
        let log = vec![
            (0, 0, rng.below(256) as u8),
            (0, 2, rng.below(8) as u8),
            (0, 6, rng.below(32) as u8),
            (0, 7, rng.below(64) as u8),
            (t1, 8, 15),
            (t1 + rng.below(50_000), 9, 12),
            (t1 + 1 + rng.below(1000), 0, rng.below(256) as u8),
        ];
        let mut log = log;
        log.sort_by_key(|e| e.0);
        compare_schedule(AyChip::Ay8912, StereoMode::Mono, &log, 4, "silent stretch");
    }
}

#[test]
fn matches_reference_model() {
    for seed in 1..=40u64 {
        differential(AyChip::Ay8912, StereoMode::Abc, seed * 7919, 3, 60);
        differential(AyChip::Ym2149, StereoMode::Acb, seed * 104729, 3, 60);
    }
}

#[test]
fn matches_reference_model_sparse_writes() {
    // Few writes: long free-running stretches exercise the skip-ahead.
    for seed in 1..=40u64 {
        differential(AyChip::Ay8912, StereoMode::Mono, seed * 31337, 6, 4);
        differential(AyChip::Ym2149, StereoMode::Abc, seed * 65537, 6, 4);
    }
}

// --------------------------------------------------------------------------

fn ay_with(chip: AyChip, writes: &[(u8, u8)]) -> (Ay, Rec) {
    let mut ay = Ay::new(chip);
    ay.set_stereo(StereoMode::Mono);
    let mut rec = Rec::new();
    for &(r, v) in writes {
        ay.select(r);
        ay.write_to(0, v, &mut rec);
    }
    (ay, rec)
}

fn run_frames(ay: &mut Ay, rec: &mut Rec, frames: usize, frame_len: u32) {
    for _ in 0..frames {
        ay.end_frame_to(frame_len, rec);
        rec.base += frame_len as u64;
    }
}

#[test]
fn tone_period_and_frequency() {
    for &(period, ticks) in &[
        (1u16, 1u64),
        (0, 1),
        (2, 2),
        (100, 100),
        (0x123, 0x123),
        (4095, 4095),
    ] {
        let (mut ay, mut rec) = ay_with(
            AyChip::Ay8912,
            &[
                (0, period as u8),
                (1, (period >> 8) as u8),
                (7, 0x3E),
                (8, 15),
            ],
        );
        run_frames(&mut ay, &mut rec, 60, 70908);
        let tl = rec.timeline();
        assert!(tl.len() > 4);
        // Every toggle exactly `ticks` * 16 T-states apart.
        for w in tl.windows(2).skip(1) {
            assert_eq!(w[1].0 - w[0].0, ticks * 16, "period {period}");
        }
        // f = AY clock / (16 * period): 1.7734 MHz AY over 60 frames.
        let cpu = 60.0 * 70908.0;
        let expect_toggles = cpu / (16.0 * ticks as f64);
        assert!(
            (tl.len() as f64 - expect_toggles).abs() <= 2.0,
            "{} vs {expect_toggles}",
            tl.len()
        );
    }
}

#[test]
fn tone_divider() {
    let (mut ay, mut rec) = ay_with(AyChip::Ay8912, &[(0, 10), (7, 0x3E), (8, 15)]);
    ay.set_clock_divider(1);
    run_frames(&mut ay, &mut rec, 2, 69888);
    let tl = rec.timeline();
    for w in tl.windows(2).skip(1) {
        assert_eq!(w[1].0 - w[0].0, 80);
    }
}

#[test]
fn lowering_period_below_count_toggles_next_tick() {
    let mut ay = Ay::new(AyChip::Ay8912);
    let mut rec = Rec::new();
    for (r, v) in [(0u8, 200u8), (7, 0x3E), (8, 15)] {
        ay.select(r);
        ay.write_to(0, v, &mut rec);
    }
    // Tone A count reaches 100 ticks (1600 T), then the period drops to 10.
    ay.select(0);
    ay.write_to(1600, 10, &mut rec);
    ay.end_frame_to(4000, &mut rec);
    let tl = rec.timeline();
    // Ticks at 0, 16, ...; after the write at 1600 the next tick (1600)
    // toggles, then every 10 ticks.
    let toggles: Vec<u64> = tl.iter().map(|e| e.0).collect();
    assert!(toggles.contains(&1600), "{toggles:?}");
    assert!(toggles.contains(&1760));
}

#[test]
fn lfsr_sequence() {
    // Independent formulation: s[n+17] = s[n] ^ s[n+3], seed s[0] = 1.
    let n = 200_000;
    let mut s = vec![0u8; n + 17];
    s[0] = 1;
    for i in 0..n {
        s[i + 17] = s[i] ^ s[i + 3];
    }
    let mut lfsr = 1u32;
    for (i, &bit) in s.iter().take(n).enumerate() {
        assert_eq!((lfsr & 1) as u8, bit, "bit {i}");
        // MAME's formulation: rng ^= (bit0 ^ bit3) << 17; rng >>= 1.
        let mut mame = lfsr;
        mame ^= ((mame & 1) ^ ((mame >> 3) & 1)) << 17;
        mame >>= 1;
        lfsr = lfsr_step(lfsr);
        assert_eq!(lfsr, mame);
    }
    // Maximal length.
    let mut x = 1u32;
    let mut period = 0u64;
    loop {
        x = lfsr_step(x);
        period += 1;
        if x == 1 {
            break;
        }
    }
    assert_eq!(period, LFSR_PERIOD);
    // Jumps equal single steps.
    let mut rng = Rng(99);
    for _ in 0..200 {
        let start = (rng.below(LFSR_PERIOD) + 1) as u32;
        let k = rng.below(400);
        let mut a = start;
        for _ in 0..k {
            a = lfsr_step(a);
        }
        assert_eq!(lfsr_advance(start, k), a);
        assert_eq!(lfsr_advance(start, k + LFSR_PERIOD), a);
    }
}

#[test]
fn noise_clocking() {
    for np in [0u8, 1, 5, 31] {
        let (mut ay, mut rec) = ay_with(AyChip::Ay8912, &[(6, np), (7, 0x37), (8, 15)]);
        run_frames(&mut ay, &mut rec, 4, 70908);
        let ticks = 2 * (np.max(1) as u64);
        let tl = rec.timeline();
        // The output follows bit 0 of the LFSR, sampled every 32 * NP
        // T-states: reconstruct it.
        let mut lfsr = 1u32;
        let hi = ay.amp[0][0][31];
        let mut expected = vec![(0u64, if lfsr & 1 != 0 { hi } else { 0 })];
        // Shift k happens on tick k * 2NP - 1, at 16 * (k * 2NP - 1).
        let mut k = 1;
        while 16 * (k * ticks - 1) < 4 * 70908 {
            lfsr = lfsr_step(lfsr);
            expected.push((16 * (k * ticks - 1), if lfsr & 1 != 0 { hi } else { 0 }));
            k += 1;
        }
        let expected: Vec<(u64, i32, i32)> = expected.into_iter().map(|(t, v)| (t, v, v)).collect();
        let expected = dedup_levels(expected);
        let got: Vec<_> = tl.into_iter().filter(|e| e.0 < 4 * 70908).collect();
        assert_eq!(
            got,
            expected
                .into_iter()
                .filter(|e| e.0 < 4 * 70908)
                .collect::<Vec<_>>(),
            "NP {np}"
        );
    }
}

#[derive(Clone, Copy)]
enum After {
    Hold0,
    Hold31,
    Repeat,
    Alternate,
}

/// Expected 5-bit envelope level `k` steps after an R13 write, from the
/// datasheet's shape diagrams.
fn expected_envelope(shape: u8, k: u64) -> u32 {
    let (up, after) = match shape {
        0..=3 => (false, After::Hold0),
        4..=7 => (true, After::Hold0),
        8 => (false, After::Repeat),
        9 => (false, After::Hold0),
        10 => (false, After::Alternate),
        11 => (false, After::Hold31),
        12 => (true, After::Repeat),
        13 => (true, After::Hold31),
        14 => (true, After::Alternate),
        _ => (true, After::Hold0),
    };
    let seg = k / 32;
    let pos = (k % 32) as u32;
    let ramp = |up: bool| if up { pos } else { 31 - pos };
    if seg == 0 {
        return ramp(up);
    }
    match after {
        After::Hold0 => 0,
        After::Hold31 => 31,
        After::Repeat => ramp(up),
        After::Alternate => ramp(up ^ (seg % 2 == 1)),
    }
}

#[test]
fn all_envelope_shapes() {
    for chip in [AyChip::Ay8912, AyChip::Ym2149] {
        for shape in 0..16u8 {
            for ep in [1u16, 3, 300] {
                let (mut ay, mut rec) = ay_with(
                    chip,
                    &[(11, ep as u8), (12, (ep >> 8) as u8), (7, 0x3F), (8, 0x10)],
                );
                // Restart at a tick boundary with the shape under test.
                ay.select(13);
                ay.write_to(160, shape, &mut rec);
                let steps = 150u64;
                let frame = (steps * ep as u64 * 16 + 400) as u32;
                ay.end_frame_to(frame, &mut rec);
                // Level at each step from the timeline.
                let tl = rec.timeline();
                let level_at = |t: u64| {
                    tl.iter()
                        .take_while(|e| e.0 <= t)
                        .last()
                        .map(|e| e.1)
                        .unwrap_or(0)
                };
                for k in 0..steps {
                    // The write at 160 comes before the tick at 160; step k
                    // happens on the tick at 160 + 16 * (k * EP - 1), so
                    // with EP = 1 step 0 lasts no time at all.
                    if k == 0 && ep == 1 {
                        continue;
                    }
                    let t = if k == 0 {
                        168
                    } else {
                        160 + 16 * (k * ep as u64 - 1) + 8
                    };
                    let want = ay.amp[0][0][expected_envelope(shape, k) as usize];
                    assert_eq!(level_at(t), want, "{chip:?} shape {shape} EP {ep} step {k}");
                }
                // Changes only on step boundaries: tick times
                // 160 + 16 * (j*ep - 1).
                for e in tl.iter().filter(|e| e.0 > 160) {
                    assert_eq!(
                        (e.0 - 160 + 16) % (16 * ep as u64),
                        0,
                        "shape {shape} EP {ep}"
                    );
                }
            }
        }
    }
}

#[test]
fn envelope_restart_on_r13_write() {
    let (mut ay, mut rec) = ay_with(AyChip::Ym2149, &[(11, 2), (7, 0x3F), (8, 0x10), (13, 13)]);
    ay.end_frame_to(10_000, &mut rec);
    rec.base = 10_000;
    assert!(ay.env_holding);
    assert_eq!(ay.env_level, 31);
    // Same value again restarts: level back to 0 immediately.
    ay.select(13);
    ay.write_to(100, 13, &mut rec);
    assert_eq!(ay.env_level, 0);
    assert!(!ay.env_holding);
    assert_eq!(rec.timeline().last().unwrap(), &(10_100, 0, 0));
}

#[test]
fn level_counts_ay_vs_ym() {
    for (chip, fixed, env) in [(AyChip::Ay8912, 16, 16), (AyChip::Ym2149, 16, 31)] {
        let mut ay = Ay::new(chip);
        let mut rec = Rec::new();
        ay.select(7);
        ay.write_to(0, 0x3F, &mut rec);
        let mut levels = std::collections::BTreeSet::new();
        for v in 0..16u8 {
            ay.select(8);
            ay.write_to(0, v, &mut rec);
            levels.insert(ay.output().0);
        }
        assert_eq!(levels.len(), fixed, "{chip:?} fixed volumes");
        // Envelope sawtooth: distinct levels and change count per ramp.
        let mut ay = Ay::new(chip);
        let mut rec = Rec::new();
        for (r, v) in [(7u8, 0x3Fu8), (8, 0x10), (11, 1), (13, 12)] {
            ay.select(r);
            ay.write_to(0, v, &mut rec);
        }
        ay.end_frame_to(16 * 64, &mut rec);
        let tl = rec.timeline();
        let distinct: std::collections::BTreeSet<i32> = tl.iter().map(|e| e.1).collect();
        // Includes silence (the YM's two lowest levels are both silent).
        assert_eq!(distinct.len(), env, "{chip:?} envelope levels");
        // AY: one change every 2 steps; YM: every step (plus the wrap).
        let per_ramp = tl.iter().filter(|e| e.0 > 0 && e.0 < 16 * 32).count();
        let want = if chip == AyChip::Ay8912 { 16 } else { 31 };
        assert_eq!(per_ramp, want, "{chip:?}: changes per ramp");
    }
}

#[test]
fn register_masks_and_read() {
    let mut ay = Ay::new(AyChip::Ay8912);
    let mut rec = Rec::new();
    for r in 0..16u8 {
        ay.select(r);
        ay.write_to(0, 0xFF, &mut rec);
        assert_eq!(ay.read(), AY_MASK[r as usize], "AY R{r}");
    }
    assert_eq!(ay.registers(), AY_MASK);
    let mut ym = Ay::new(AyChip::Ym2149);
    for r in 0..16u8 {
        ym.select(r);
        ym.write_to(0, 0xFF, &mut rec);
        assert_eq!(ym.read(), 0xFF, "YM R{r}");
    }
    // Nothing selected: writes ignored, bus floats.
    ay.select(16);
    assert_eq!(ay.selected(), 16);
    let before = ay.registers();
    ay.write_to(10, 0x00, &mut rec);
    assert_eq!(ay.read(), 0xFF);
    assert_eq!(ay.registers(), before);
    ay.select(0xFF);
    ay.write_to(20, 0x12, &mut rec);
    assert_eq!(ay.registers(), before);
    // Switching YM -> AY drops the unused bits.
    ym.set_chip(AyChip::Ay8912);
    assert_eq!(ym.registers(), AY_MASK);
}

#[test]
fn registers_round_trip() {
    let mut rng = Rng(12345);
    for _ in 0..100 {
        let mut regs = [0u8; 16];
        for r in &mut regs {
            *r = rng.below(256) as u8;
        }
        let mut ym = Ay::new(AyChip::Ym2149);
        ym.set_registers(&regs);
        assert_eq!(ym.registers(), regs);
        let mut ay = Ay::new(AyChip::Ay8912);
        ay.set_registers(&regs);
        let masked: Vec<u8> = regs.iter().zip(AY_MASK).map(|(&v, m)| v & m).collect();
        assert_eq!(ay.registers().to_vec(), masked);
        let mut again = Ay::new(AyChip::Ay8912);
        again.set_registers(&ay.registers());
        assert_eq!(again.registers(), ay.registers());
        // Derived state follows the registers.
        for ch in 0..3 {
            assert_eq!(ay.tone[ch].period, ay.tone_period(ch).max(1));
        }
        assert_eq!(ay.noise.period, ay.noise_period());
        assert_eq!(ay.env.period, ay.env_period());
    }
}

#[test]
fn set_registers_holds_one_shot_envelopes() {
    for shape in 0..16u8 {
        let mut regs = [0u8; 16];
        regs[7] = 0x3F;
        regs[8] = 0x10;
        regs[13] = shape;
        let mut ay = Ay::new(AyChip::Ay8912);
        ay.set_registers(&regs);
        let repeating = shape & 0x08 != 0 && shape & 0x01 == 0;
        assert_eq!(ay.env_holding, !repeating, "shape {shape}");
        if !repeating {
            assert_eq!(
                ay.env_level,
                expected_envelope(shape, 1000),
                "shape {shape}"
            );
        }
    }
}

#[test]
fn stereo_placement() {
    let solo = |mode: StereoMode, ch: usize| {
        let mut ay = Ay::new(AyChip::Ay8912);
        ay.set_stereo(mode);
        let mut rec = Rec::new();
        ay.select(7);
        ay.write_to(0, 0x3F, &mut rec);
        ay.select(8 + ch as u8);
        ay.write_to(0, 15, &mut rec);
        ay.output()
    };
    for ch in 0..3 {
        let (l, r) = solo(StereoMode::Mono, ch);
        assert_eq!(l, r);
    }
    let a = solo(StereoMode::Abc, 0);
    let b = solo(StereoMode::Abc, 1);
    let c = solo(StereoMode::Abc, 2);
    assert!(
        a.0 > 2 * a.1 && a.1 > 0,
        "A left with some crosstalk: {a:?}"
    );
    assert_eq!(b.0, b.1);
    assert!(c.1 > 2 * c.0 && c.0 > 0);
    let a = solo(StereoMode::Acb, 0);
    let b = solo(StereoMode::Acb, 1);
    let c = solo(StereoMode::Acb, 2);
    assert!(a.0 > 2 * a.1);
    assert!(b.1 > 2 * b.0);
    assert_eq!(c.0, c.1);
    // Constant power: each channel has the same power in every position.
    let p = |x: (i32, i32)| (x.0 as f64).powi(2) + (x.1 as f64).powi(2);
    assert!((p(a) / p(c) - 1.0).abs() < 1e-3);
    // Hard separation: no crosstalk.
    let mut ay = Ay::new(AyChip::Ay8912);
    ay.set_separation(1.0);
    assert_eq!(ay.amp[0][1][31], 0);
    assert_eq!(ay.amp[2][0][31], 0);
    ay.set_separation(0.0);
    assert_eq!(ay.amp[0][0][31], ay.amp[0][1][31]);
}

#[test]
fn volume_normalisation() {
    let mut ay = Ay::new(AyChip::Ay8912);
    let mut rec = Rec::new();
    ay.set_stereo(StereoMode::Mono);
    for (r, v) in [(7u8, 0x3Fu8), (8, 15), (9, 15), (10, 15)] {
        ay.select(r);
        ay.write_to(0, v, &mut rec);
    }
    let (l, r) = ay.output();
    assert!((l - 16384).abs() <= 2 && l == r, "{l} {r}");
    ay.set_stereo(StereoMode::Abc);
    let (l, r) = ay.output();
    assert!(l <= 16384 && r <= 16384 && l > 14000, "{l} {r}");
    ay.set_volume(0.5);
    assert!((ay.output().0 - l / 2).abs() <= 2);
}

#[test]
fn writes_take_effect_at_their_t_state() {
    let mut ay = Ay::new(AyChip::Ay8912);
    let mut rec = Rec::new();
    ay.select(7);
    ay.write_to(3, 0x3F, &mut rec);
    ay.select(8);
    ay.write_to(12345, 9, &mut rec);
    ay.write_to(12346, 0, &mut rec);
    ay.end_frame_to(70908, &mut rec);
    let hi = ay.amp[0][0][19];
    assert_eq!(
        rec.timeline(),
        vec![(12345, hi, ay.amp[0][1][19]), (12346, 0, 0)]
    );
}

#[test]
fn silent_chip_skips_ahead() {
    // Power-on state: all tones and noise enabled at period 1, volume 0.
    let mut ay = Ay::new(AyChip::Ay8912);
    let mut rec = Rec::new();
    let mut probe = ay.clone();
    probe.update_flags();
    assert!(!probe.rel_tone.iter().any(|&r| r) && !probe.rel_noise && !probe.rel_env);
    run_frames(&mut ay, &mut rec, 100, 70908);
    assert!(rec.events.is_empty());
    // Counters kept running: the tone phase is where 100 frames put it.
    let ticks = (100 * 70908u64).div_ceil(16);
    assert_eq!(ay.tone_out & 1, (ticks & 1) as u8);
}

#[test]
fn state_load_restarts_frame_time() {
    // A snapshot can resume mid-frame at a T-state before the one the chip
    // had reached; its writes must not be pushed back.
    let mut ay = Ay::new(AyChip::Ay8912);
    let mut rec = Rec::new();
    ay.select(7);
    ay.write_to(60_000, 0x3F, &mut rec);
    let mut regs = [0u8; 16];
    regs[7] = 0x3F;
    ay.set_registers(&regs);
    ay.select(8);
    ay.write_to(100, 15, &mut rec);
    assert_eq!(rec.events.last().unwrap().0, 100);
    ay.reset();
    ay.select(7);
    ay.write_to(50, 0x3F, &mut rec);
    ay.select(9);
    ay.write_to(60, 15, &mut rec);
    assert_eq!(rec.events.last().unwrap().0, 60);
}
