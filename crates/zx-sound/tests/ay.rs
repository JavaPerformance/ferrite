//! The AY through real blips, via the public API only.

mod common;

use common::*;
use std::f64::consts::PI;
use zx_sound::{Ay, AyChip, Blip, StereoMode};

const CLK128: f64 = 3_546_900.0;
const FRAME128: u32 = 70908;

struct Machine {
    ay: Ay,
    l: Blip,
    r: Blip,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Machine {
    fn new(chip: AyChip, rate: f64) -> Self {
        Machine {
            ay: Ay::new(chip),
            l: blip(CLK128, rate),
            r: blip(CLK128, rate),
            left: Vec::new(),
            right: Vec::new(),
        }
    }

    fn write(&mut self, t: u32, reg: u8, v: u8) {
        self.ay.select(reg);
        self.ay.write(t, v, &mut self.l, &mut self.r);
    }

    fn frame(&mut self) {
        self.ay.end_frame(FRAME128, &mut self.l, &mut self.r);
        self.l.end_frame(FRAME128);
        self.r.end_frame(FRAME128);
        drain(&mut self.l, &mut self.left);
        drain(&mut self.r, &mut self.right);
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }
}

fn rms(y: &[f32]) -> f64 {
    (y.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / y.len() as f64).sqrt()
}

#[test]
fn tone_frequency() {
    for period in [100u16, 254, 1000, 3000] {
        let mut m = Machine::new(AyChip::Ay8912, 48_000.0);
        m.write(0, 0, period as u8);
        m.write(0, 1, (period >> 8) as u8);
        m.write(0, 7, 0x3E);
        m.write(0, 8, 15);
        m.frames(100);
        let tail = &m.left[24_000..];
        let want = CLK128 / 2.0 / (16.0 * period as f64);
        let (_, _, w) = fit_sine_refined(tail, 2.0 * PI * want / 48_000.0);
        let got = w / (2.0 * PI) * 48_000.0;
        // An off-by-one period would be >= 3e-4 out; the fit itself is
        // good to ~2e-6 on a square wave.
        assert!(
            (got / want - 1.0).abs() < 1e-5,
            "period {period}: {got} Hz vs {want} Hz"
        );
    }
}

#[test]
fn envelope_buzzer_frequency() {
    // Triangle envelope (shape 14) as a waveform: 64 steps of EP ticks.
    let mut m = Machine::new(AyChip::Ym2149, 48_000.0);
    m.write(0, 7, 0x3F);
    m.write(0, 8, 0x10);
    m.write(0, 11, 10);
    m.write(0, 13, 14);
    m.frames(100);
    let want = CLK128 / 2.0 / (8.0 * 64.0 * 10.0);
    let (a, _, w) = fit_sine_refined(&m.left[24_000..], 2.0 * PI * want / 48_000.0);
    let got = w / (2.0 * PI) * 48_000.0;
    assert!((got / want - 1.0).abs() < 1e-6, "{got} Hz vs {want} Hz");
    assert!(a > 0.05);
}

#[test]
fn ultrasonic_tone_averages_out() {
    // Period 1: 110.8 kHz. Band-limited it is its average, half the level.
    let mut m = Machine::new(AyChip::Ay8912, 48_000.0);
    m.l.set_highpass(0.0);
    m.ay.set_stereo(StereoMode::Mono);
    m.write(0, 0, 1);
    m.write(0, 7, 0x3E);
    m.write(0, 8, 15);
    m.frames(10);
    let full = 0.5 / 3.0; // one channel at maximum in mono
    let tail = &m.left[2_000..];
    let lo = tail.iter().fold(1.0f32, |a, &b| a.min(b)) as f64;
    let hi = tail.iter().fold(-1.0f32, |a, &b| a.max(b)) as f64;
    assert!(
        (lo - full / 2.0).abs() < 1e-4 && (hi - full / 2.0).abs() < 1e-4,
        "{lo}..{hi}"
    );
}

#[test]
fn stereo_placement_through_blips() {
    for (mode, ch, side) in [
        (StereoMode::Abc, 0, -1),
        (StereoMode::Abc, 1, 0),
        (StereoMode::Abc, 2, 1),
        (StereoMode::Acb, 0, -1),
        (StereoMode::Acb, 1, 1),
        (StereoMode::Acb, 2, 0),
        (StereoMode::Mono, 0, 0),
        (StereoMode::Mono, 2, 0),
    ] {
        let mut m = Machine::new(AyChip::Ay8912, 48_000.0);
        m.ay.set_stereo(mode);
        m.write(0, 2 * ch, 200);
        m.write(0, 7, !(1u8 << ch) & 0x3F);
        m.write(0, 8 + ch, 15);
        m.frames(20);
        let (l, r) = (rms(&m.left[9600..]), rms(&m.right[9600..]));
        match side {
            -1 => assert!(l > 2.5 * r && r > 0.0, "{mode:?} ch {ch}: {l} {r}"),
            1 => assert!(r > 2.5 * l && l > 0.0, "{mode:?} ch {ch}: {l} {r}"),
            _ => assert!((l / r - 1.0).abs() < 1e-3, "{mode:?} ch {ch}: {l} {r}"),
        }
    }
}

#[test]
fn beeper_plus_ay_does_not_clip() {
    // Worst case at default volume: all three channels at maximum with
    // tones in phase and the beeper swinging +/-8000 in phase with them,
    // including the onsets (before the DC blocker has settled).
    let mut m = Machine::new(AyChip::Ay8912, 48_000.0);
    let mut beeper = 0i32;
    for f in 0..50u32 {
        if f == 1 {
            for ch in 0..3 {
                m.write(0, 2 * ch, 0);
                m.write(0, 2 * ch + 1, 2); // 512: 216 Hz
                m.write(0, 8 + ch, 15);
            }
            m.write(0, 7, 0x38);
        }
        // Beeper at the same frequency (half period 512 * 16 T-states).
        let mut t = 0;
        while t < FRAME128 {
            let abs = f as u64 * FRAME128 as u64 + t as u64;
            let level = if (abs / 8192).is_multiple_of(2) {
                8000
            } else {
                -8000
            };
            if level != beeper {
                m.l.add_delta(t, level - beeper);
                m.r.add_delta(t, level - beeper);
                beeper = level;
            }
            t += 16;
        }
        m.frame();
    }
    let peak = m
        .left
        .iter()
        .chain(&m.right)
        .fold(0.0f32, |a, &b| a.max(b.abs()));
    assert!(peak < 0.95, "peak {peak}");
    assert!(peak > 0.5);
}

#[test]
fn rate_nudges_keep_the_ay_in_tune() {
    // Dynamic rate control: +/-1 % nudges change only the output rate.
    let mut m = Machine::new(AyChip::Ay8912, 48_000.0);
    m.write(0, 0, 100);
    m.write(0, 7, 0x3E);
    m.write(0, 8, 15);
    let mut rng = Rng(1);
    let mut produced = 0.0;
    for _ in 0..200 {
        let rate = 48_000.0 * (1.0 + 0.01 * rng.signed());
        m.l.set_rates(CLK128, rate);
        m.r.set_rates(CLK128, rate);
        produced += FRAME128 as f64 * rate / CLK128;
        m.frame();
    }
    assert!((m.left.len() as f64 - produced).abs() <= 1.05);
    assert_eq!(m.left.len(), m.right.len());
}

#[test]
fn reset_and_registers() {
    let mut m = Machine::new(AyChip::Ay8912, 48_000.0);
    m.write(100, 8, 15);
    m.write(200, 7, 0x3F);
    m.frame();
    let regs = m.ay.registers();
    assert_eq!(regs[8], 15);
    assert_eq!(regs[7], 0x3F);
    m.ay.reset();
    assert_eq!(m.ay.registers(), [0; 16]);
    m.l.clear();
    m.r.clear();
    m.frames(5);
    let tail = &m.left[m.left.len() - 960..];
    assert!(tail.iter().all(|&v| v.abs() < 1e-6));
    let mut other = Ay::new(AyChip::Ym2149);
    other.set_registers(&regs);
    assert_eq!(other.registers(), regs);
    other.select(8);
    assert_eq!(other.read(), 15);
    other.select(20);
    assert_eq!(other.read(), 0xFF);
}
