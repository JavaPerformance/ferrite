//! Blip: band-limited step synthesis through the public API.

mod common;

use common::*;
use std::f64::consts::PI;
use zx_sound::Blip;

const CLK48: f64 = 3_500_000.0;
const CLK128: f64 = 3_546_900.0;

/// The kernel delays output by 14.5 samples.
const DELAY: f64 = 14.5;

#[test]
fn single_step_settles_at_its_amplitude_and_time() {
    for (t, rate) in [
        (1000u32, 48_000.0),
        (1037, 48_000.0),
        (5, 44_100.0),
        (50_001, 96_000.0),
    ] {
        let mut b = blip(CLK48, rate);
        b.set_highpass(0.0);
        b.add_delta(t, 10_000);
        b.end_frame(69888);
        let mut out = Vec::new();
        drain(&mut b, &mut out);
        b.end_frame(69888);
        drain(&mut b, &mut out);
        let want = 10_000.0 / 32767.0;
        let pos = t as f64 * rate / CLK48 + DELAY;
        // Settled exactly once the kernel has passed.
        for (i, &v) in out.iter().enumerate() {
            if i as f64 > pos + 16.0 {
                assert!((v as f64 - want).abs() < 1e-6, "sample {i}: {v}");
            }
            if (i as f64) < pos - 16.0 {
                assert_eq!(v, 0.0, "sample {i} before the step");
            }
        }
        // Gibbs overshoot of a sharp low-pass, but bounded.
        let peak = out.iter().fold(0.0f32, |m, &v| m.max(v)) as f64;
        assert!(peak < want * 1.1, "overshoot {}", peak / want);
        // The step's centre is at its exact sub-sample time. For samples of
        // a band-limited unit step centred at p, sum(y[0..=N]) = N + 0.5 - p
        // (Poisson summation), which pins p down without interpolation.
        let last = out.len() - 1;
        let sum: f64 = out.iter().map(|&v| v as f64 / want).sum();
        let centre = last as f64 + 0.5 - sum;
        assert!(
            (centre - pos).abs() < 1e-3,
            "centre {centre} expected {pos}"
        );
    }
}

#[test]
fn pulse_area_is_preserved() {
    // Without the DC blocker the output's sum equals the pulse's area.
    let mut rng = Rng(7);
    for _ in 0..20 {
        let mut b = blip(CLK128, 48_000.0);
        b.set_highpass(0.0);
        let t0 = rng.below(30_000) as u32;
        let w = 1 + rng.below(20_000) as u32;
        let d = (rng.below(30_000) as i32) - 15_000;
        b.add_delta(t0, d);
        b.add_delta(t0 + w, -d);
        let mut out = Vec::new();
        for _ in 0..3 {
            b.end_frame(70908);
            drain(&mut b, &mut out);
        }
        let sum: f64 = out.iter().map(|&v| v as f64).sum();
        let area = d as f64 / 32767.0 * w as f64 * 48_000.0 / CLK128;
        assert!(
            (sum - area).abs() < 1e-4 * (1.0 + area.abs()),
            "sum {sum} area {area}"
        );
        assert!(out.last().unwrap().abs() < 1e-6);
    }
}

#[test]
fn dc_blocker_removes_dc() {
    let mut b = blip(CLK48, 48_000.0);
    b.add_delta(0, 16_000);
    let mut out = Vec::new();
    for _ in 0..100 {
        b.end_frame(70_000);
        drain(&mut b, &mut out);
    }
    let h = 16_000.0 / 32767.0;
    // One-pole decay with a 15 Hz corner: exp(-2 pi 15 t).
    let at = |secs: f64| out[(secs * 48_000.0) as usize + DELAY as usize] as f64;
    let want = h * (-2.0 * PI * 15.0 * 0.05).exp();
    assert!(
        (at(0.05) - want).abs() < 0.01 * want,
        "{} vs {want}",
        at(0.05)
    );
    assert!(at(1.5).abs() < 1e-6);
    // A square wave with a large DC offset ends up centred on 0.
    let mut b = blip(CLK48, 48_000.0);
    let mut out = Vec::new();
    let mut level = 0;
    for f in 0..150u32 {
        for k in 0..70 {
            let t = k * 1000;
            let new = if (f * 70 + k) % 2 == 0 { 12_000 } else { 4_000 };
            b.add_delta(t, new - level);
            level = new;
        }
        b.end_frame(70_000);
        drain(&mut b, &mut out);
    }
    let tail = &out[out.len() - 48_000..];
    let mean: f64 = tail.iter().map(|&v| v as f64).sum::<f64>() / tail.len() as f64;
    assert!(mean.abs() < 1e-4, "mean {mean}");
}

#[test]
fn no_samples_lost_or_duplicated_with_rate_changes() {
    let mut rng = Rng(42);
    for &(clock, nominal) in &[(CLK48, 48_000.0), (CLK128, 44_100.0), (CLK48, 96_000.0)] {
        let mut b = blip(clock, nominal);
        let mut exact = 0.0f64;
        let mut got = 0usize;
        let mut out = vec![0.0f32; 2048];
        let lens = [69888u32, 70908, 71680];
        for f in 0..5000 {
            let rate = nominal * (1.0 + 0.01 * rng.signed());
            b.set_rates(clock, rate);
            let len = lens[f % 3] + (rng.below(100) as u32);
            for _ in 0..rng.below(50) {
                b.add_delta(rng.below(len as u64) as u32, rng.below(2000) as i32 - 1000);
            }
            b.end_frame(len);
            exact += len as f64 * rate / clock;
            // Read in random chunks, sometimes leaving samples behind.
            loop {
                let avail = b.samples_avail();
                if avail == 0 || rng.below(8) == 0 {
                    break;
                }
                let n = (1 + rng.below(avail as u64) as usize).min(out.len());
                let read = b.read_samples(&mut out, n, 1);
                assert_eq!(read, n);
                assert_eq!(b.samples_avail(), avail - n);
                got += read;
            }
            // Whole samples only (floor), and the 32.32 fixed-point ratio
            // drifts by < 0.05 samples over this run.
            let total = (got + b.samples_avail()) as f64;
            assert!(
                total <= exact + 0.05 && total > exact - 1.05,
                "frame {f}: {total} vs {exact}"
            );
        }
    }
}

/// Renders a square wave of half period `half` clocks (levels +/-`amp`).
fn render_square(clock: f64, rate: f64, half: u32, amp: i32, frames: usize) -> Vec<f32> {
    let mut b = blip(clock, rate);
    let frame = 70_000u32;
    let mut out = Vec::new();
    let mut t = 0u64;
    let mut level = -amp;
    b.add_delta(0, level);
    for f in 0..frames as u64 {
        let end = (f + 1) * frame as u64;
        while t + half as u64 <= end {
            t += half as u64;
            b.add_delta((t - f * frame as u64) as u32, -2 * level);
            level = -level;
        }
        b.end_frame(frame);
        drain(&mut b, &mut out);
    }
    out
}

#[test]
fn aliasing_is_inaudible() {
    // Square waves whose harmonics lie above Nyquist: a naive sampler would
    // fold them back into the audio band. Everything except the
    // fundamental is aliasing; measure it as the residual of a sine fit.
    for &(clock, rate, half) in &[
        (CLK48, 48_000.0, 117u32), // 14957 Hz: 3rd harmonic 44.9 kHz -> 3.1 kHz
        (CLK48, 48_000.0, 151),    // 11589 Hz: 3rd -> 13.2 kHz
        (CLK128, 44_100.0, 133),   // 13334 Hz: 3rd 40.0 kHz -> 4.1 kHz
        (CLK128, 48_000.0, 400),   // 4434 Hz: harmonics 11..15 cross Nyquist
    ] {
        let out = render_square(clock, rate, half, 12_000, 40);
        let tail = &out[out.len() / 2..];
        let f0 = clock / (2.0 * half as f64) / rate;
        let max_harm = (0.5 / f0) as usize;
        // Fit and subtract the in-band harmonics, then measure the rest.
        // The fit refines the frequency: the 32.32 fixed-point clock ratio
        // is off by up to 1e-8, enough to matter at -80 dB over seconds.
        let mut resid: Vec<f32> = tail.to_vec();
        let mut fund = 0.0;
        let (_, _, w1) = fit_sine_refined(&resid, 2.0 * PI * f0);
        for k in (1..=max_harm).step_by(2) {
            // Harmonics below Nyquist are real content (those in the
            // transition band are partly attenuated); remove them all.
            let w = w1 * k as f64;
            let x = fit3(&resid, w, 0);
            if k == 1 {
                fund = (x[0] * x[0] + x[1] * x[1]).sqrt();
            }
            for (n, r) in resid.iter_mut().enumerate() {
                *r -= (x[0] * (w * n as f64).cos() + x[1] * (w * n as f64).sin() + x[2]) as f32;
            }
        }
        let rms: f64 =
            (resid.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / resid.len() as f64).sqrt();
        // Fundamental of a square: 4/pi of its amplitude.
        let expect_fund = 4.0 / PI * 12_000.0 / 32767.0;
        assert!(fund > 0.5 * expect_fund, "fundamental {fund}");
        let ratio = db(rms * 2f64.sqrt() / fund);
        eprintln!(
            "square {:.0} Hz at {rate} Hz: all aliasing {ratio:.1} dB re fundamental",
            f0 * rate
        );
        assert!(
            ratio < -100.0,
            "{clock} Hz clock, {rate} Hz, half {half}: aliasing {ratio:.1} dB"
        );
        // And specifically at the 3rd harmonic's alias.
        let alias = (1.0 - 3.0 * f0).abs();
        if alias < 0.45 {
            let g = goertzel(tail, alias);
            eprintln!(
                "  3rd harmonic alias at {:.0} Hz: {:.1} dB",
                alias * rate,
                db(g / fund)
            );
            assert!(
                db(g / fund) < -100.0,
                "3rd harmonic alias at {alias}: {:.1} dB",
                db(g / fund)
            );
        }
    }
}

#[test]
fn passband_is_flat() {
    // Fundamental of a square wave: 4/pi * amplitude, up to 0.4 fs.
    for half in [2000u32, 400, 150] {
        let out = render_square(CLK48, 48_000.0, half, 10_000, 30);
        let tail = &out[out.len() / 2..];
        let f0 = CLK48 / (2.0 * half as f64) / 48_000.0;
        let (a, _) = fit_sine(tail, 2.0 * PI * f0);
        let want = 4.0 / PI * 10_000.0 / 32767.0;
        // The DC blocker's gain at f: 1 / sqrt(1 + (15 / f)^2).
        let hz = f0 * 48_000.0;
        let hp = 1.0 / (1.0 + (15.0 / hz).powi(2)).sqrt();
        assert!(
            (db(a / (want * hp))).abs() < 0.05,
            "{hz} Hz: {:.3} dB",
            db(a / (want * hp))
        );
    }
}

#[test]
fn rate_changes_are_seamless() {
    // A 440 Hz sine built from small steps every 16 T-states; the sample
    // rate jumps randomly within +/-1 % every frame. A lost, duplicated or
    // misplaced sample would show as a spike in the second difference.
    let amp = 12_000.0;
    let f = 440.0;
    let mut b = blip(CLK128, 48_000.0);
    let mut rng = Rng(3);
    let mut out = Vec::new();
    let mut level = 0i32;
    let mut t_abs = 0u64;
    for frame in 0..400 {
        let rate = 48_000.0 * (1.0 + 0.01 * rng.signed());
        b.set_rates(CLK128, rate);
        let len = 70908u32;
        let mut t = 0;
        while t < len {
            let target =
                (amp * (2.0 * PI * f * (t_abs + t as u64) as f64 / CLK128).sin()).round() as i32;
            b.add_delta(t, target - level);
            level = target;
            t += 16;
        }
        t_abs += len as u64;
        b.end_frame(len);
        drain(&mut b, &mut out);
        let _ = frame;
    }
    let a = amp / 32767.0;
    // Largest possible second difference of a sine at the lowest rate.
    let w = 2.0 * PI * f / (48_000.0 * 0.99);
    let limit = a * w * w * 1.05 + 2e-5;
    let start = 4800; // DC-blocker settling
    let mut worst = 0.0f64;
    for i in start..out.len() - 1 {
        let d2 = (out[i + 1] as f64 - 2.0 * out[i] as f64 + out[i - 1] as f64).abs();
        worst = worst.max(d2);
    }
    assert!(worst < limit, "second difference {worst} > {limit}");
    // Peak level stays the sine's (no overshoot from glitches).
    let peak = out[start..].iter().fold(0.0f32, |m, &v| m.max(v.abs())) as f64;
    assert!(peak < a * 1.01 && peak > a * 0.98, "peak {peak} vs {a}");
}

#[test]
fn delta_order_within_a_frame_does_not_matter() {
    let mut rng = Rng(11);
    let deltas: Vec<(u32, i32)> = (0..3000)
        .map(|_| (rng.below(70908) as u32, rng.below(20_000) as i32 - 10_000))
        .collect();
    let mut sorted = deltas.clone();
    sorted.sort_by_key(|d| d.0);
    let render = |list: &[(u32, i32)]| {
        let mut b = blip(CLK128, 48_000.0);
        for &(t, d) in list {
            b.add_delta(t, d);
        }
        let mut out = Vec::new();
        b.end_frame(70908);
        drain(&mut b, &mut out);
        b.end_frame(70908);
        drain(&mut b, &mut out);
        out
    };
    let (a, b) = (render(&deltas), render(&sorted));
    for (x, y) in a.iter().zip(&b) {
        assert!((x - y).abs() < 2e-5, "{x} vs {y}");
    }
}

#[test]
fn frame_length_does_not_matter() {
    // The same deltas in one long frame, many short ones, and frames of
    // length 0.
    let mut rng = Rng(5);
    let total = 10 * 70908u32;
    let deltas: Vec<(u32, i32)> = (0..5000)
        .map(|_| {
            (
                rng.below(total as u64) as u32,
                rng.below(20_000) as i32 - 10_000,
            )
        })
        .collect();
    let mut long = blip(CLK128, 48_000.0);
    for &(t, d) in &deltas {
        long.add_delta(t, d);
    }
    long.end_frame(total);
    let mut a = Vec::new();
    drain(&mut long, &mut a);

    let mut short = blip(CLK128, 48_000.0);
    let mut b = Vec::new();
    let mut start = 0u32;
    let mut sorted = deltas.clone();
    sorted.sort_by_key(|d| d.0);
    let mut i = 0;
    while start < total {
        let len = (1 + rng.below(20_000) as u32).min(total - start);
        while i < sorted.len() && sorted[i].0 < start + len {
            short.add_delta(sorted[i].0 - start, sorted[i].1);
            i += 1;
        }
        short.end_frame(len);
        short.end_frame(0);
        drain(&mut short, &mut b);
        start += len;
    }
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert!((x - y).abs() < 2e-5, "{x} vs {y}");
    }
}

#[test]
fn huge_frame() {
    // Ten seconds in one frame with deltas only at the start.
    let mut b = blip(CLK48, 48_000.0);
    b.add_delta(10, 5000);
    b.end_frame(35_000_000);
    assert_eq!(b.samples_avail(), 480_000);
    let mut out = vec![0.0f32; 480_000];
    assert_eq!(b.read_samples(&mut out, 480_000, 1), 480_000);
    assert!(out[100] > 0.1);
    assert!(out[479_999].abs() < 1e-9);
}

#[test]
fn stride_and_short_output() {
    let mut l = blip(CLK48, 48_000.0);
    let mut r = blip(CLK48, 48_000.0);
    l.add_delta(0, 10_000);
    r.add_delta(0, -10_000);
    l.end_frame(70_000);
    r.end_frame(70_000);
    let n = l.samples_avail();
    assert_eq!(n, 960);
    let mut out = vec![9.0f32; 2 * n];
    assert_eq!(l.read_samples(&mut out, n, 2), n);
    assert_eq!(r.read_samples(&mut out[1..], n, 2), n);
    // 10000 / 32767 = 0.305, less the DC blocker's droop by sample 200.
    assert!(
        out[200] > 0.18 && out[201] < -0.18,
        "{} {}",
        out[200],
        out[201]
    );
    assert_eq!(out[200], -out[201]);
    assert!(out.iter().all(|&v| v != 9.0));
    // Limited by the output slice.
    l.end_frame(70_000);
    let mut small = [0.0f32; 7];
    assert_eq!(l.read_samples(&mut small, 100, 2), 4);
    assert_eq!(l.read_samples(&mut small, 100, 0), 7);
    assert_eq!(l.read_samples(&mut [], 100, 1), 0);
    assert_eq!(l.samples_avail(), 960 - 11);
}

#[test]
fn clear_drops_everything() {
    let mut b = blip(CLK48, 48_000.0);
    b.add_delta(100, 10_000);
    b.end_frame(70_000);
    b.add_delta(500, 10_000); // pending in the next frame
    b.clear();
    assert_eq!(b.samples_avail(), 0);
    b.end_frame(70_000);
    let mut out = Vec::new();
    drain(&mut b, &mut out);
    assert!(out.iter().all(|&v| v == 0.0));
}

#[test]
fn default_and_accessors() {
    let mut b = Blip::default();
    assert_eq!(b.clock_rate(), 3_500_000.0);
    assert_eq!(b.sample_rate(), 48_000.0);
    // Invalid rates are ignored.
    b.set_rates(0.0, 48_000.0);
    b.set_rates(3_500_000.0, f64::NAN);
    assert_eq!(b.clock_rate(), 3_500_000.0);
    assert_eq!(b.sample_rate(), 48_000.0);
    b.set_rates(3_546_900.0, 44_100.0);
    assert_eq!(b.sample_rate(), 44_100.0);
}
