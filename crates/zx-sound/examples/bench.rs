//! Cost per emulated frame of the AY and the blips.
//!
//! cargo run -p zx-sound --release --example bench

use std::hint::black_box;
use std::time::Instant;
use zx_sound::{Ay, AyChip, Blip};

const CLOCK: f64 = 3_546_900.0;
const FRAME: u32 = 70908;
const FRAMES: usize = 3000;

fn blips() -> (Blip, Blip) {
    let mut l = Blip::new();
    let mut r = Blip::new();
    l.set_rates(CLOCK, 48_000.0);
    r.set_rates(CLOCK, 48_000.0);
    (l, r)
}

fn write(ay: &mut Ay, l: &mut Blip, r: &mut Blip, t: u32, reg: u8, v: u8) {
    ay.select(reg);
    ay.write(t, v, l, r);
}

/// Runs `FRAMES` frames; `music` does the frame's register writes. Returns
/// (ns per frame for the AY incl. its deltas, ns per frame for both blips'
/// end_frame + read, deltas per frame).
fn run(setup: &[(u8, u8)], music: impl Fn(usize, &mut Ay, &mut Blip, &mut Blip)) -> (f64, f64) {
    let (mut l, mut r) = blips();
    let mut ay = Ay::new(AyChip::Ay8912);
    for &(reg, v) in setup {
        write(&mut ay, &mut l, &mut r, 0, reg, v);
    }
    let mut out = vec![0.0f32; 4096];
    let (mut t_ay, mut t_blip) = (0u128, 0u128);
    for f in 0..FRAMES {
        let a = Instant::now();
        music(f, &mut ay, &mut l, &mut r);
        ay.end_frame(FRAME, &mut l, &mut r);
        let b = Instant::now();
        l.end_frame(FRAME);
        r.end_frame(FRAME);
        let n = l.samples_avail();
        l.read_samples(&mut out, n, 2);
        r.read_samples(&mut out[1..], n, 2);
        black_box(&out);
        let c = Instant::now();
        t_ay += (b - a).as_nanos();
        t_blip += (c - b).as_nanos();
    }
    (t_ay as f64 / FRAMES as f64, t_blip as f64 / FRAMES as f64)
}

fn report(name: &str, (ay, blip): (f64, f64)) {
    let total = ay + blip;
    println!(
        "{name:<50} AY {ay:>9.0} ns  blips {blip:>7.0} ns  = {:>6.1} us/frame ({:>5.0}x real time)",
        total / 1000.0,
        20e6 / total
    );
}

fn main() {
    println!("per 128K frame (70908 T-states), 48 kHz stereo output\n");
    report(
        "silent (power-on: all on, volume 0)",
        run(&[], |_, _, _, _| {}),
    );
    report(
        "fixed volumes, mixer off (digi idle)",
        run(&[(7, 0x3F), (8, 15), (9, 15), (10, 15)], |_, _, _, _| {}),
    );
    // A typical tune: three tones, noise on C, envelope bass on A, a
    // player writing 14 registers per frame.
    report(
        "busy tune: 3 tones + noise + envelope, 14 writes",
        run(
            &[(7, 0b0001_1000), (6, 4), (8, 0x10), (13, 8)],
            |f, ay, l, r| {
                let mut t = 200;
                let p = [300 + (f % 7) * 30, 450 - (f % 5) * 20, 220 + (f % 3) * 11];
                for (ch, &p) in p.iter().enumerate() {
                    write(ay, l, r, t, 2 * ch as u8, p as u8);
                    write(ay, l, r, t + 40, 2 * ch as u8 + 1, (p >> 8) as u8);
                    t += 80;
                }
                write(ay, l, r, t, 9, 12);
                write(ay, l, r, t + 40, 10, (f % 16) as u8);
                write(ay, l, r, t + 80, 11, 30);
                write(ay, l, r, t + 120, 12, 0);
                write(ay, l, r, t + 160, 6, (f % 31) as u8 + 1);
                write(ay, l, r, t + 200, 7, 0b0001_1000);
                if f % 6 == 0 {
                    write(ay, l, r, t + 240, 13, 8);
                }
                write(ay, l, r, t + 280, 8, 0x10);
            },
        ),
    );
    report(
        "worst: 3 tones at period 1 (110 kHz), vol 15",
        run(
            &[
                (0, 1),
                (2, 1),
                (4, 1),
                (7, 0x38),
                (8, 15),
                (9, 15),
                (10, 15),
            ],
            |_, _, _, _| {},
        ),
    );
    report(
        "worst: periods 1/2/3, noise 1, envelope 1",
        run(
            &[
                (0, 1),
                (2, 2),
                (4, 3),
                (6, 1),
                (7, 0),
                (8, 0x10),
                (9, 15),
                (10, 0x10),
                (11, 1),
                (13, 14),
            ],
            |_, _, _, _| {},
        ),
    );
    // Beeper: deltas straight into both blips.
    for per_frame in [100usize, 2000] {
        let (mut l, mut r) = blips();
        let mut out = vec![0.0f32; 4096];
        let step = FRAME / per_frame as u32;
        let a = Instant::now();
        for f in 0..FRAMES {
            for k in 0..per_frame as u32 {
                let d = if (k + f as u32).is_multiple_of(2) {
                    12_000
                } else {
                    -12_000
                };
                l.add_delta(k * step + (f as u32 % 7), d);
                r.add_delta(k * step + (f as u32 % 7), d);
            }
            l.end_frame(FRAME);
            r.end_frame(FRAME);
            let n = l.samples_avail();
            l.read_samples(&mut out, n, 2);
            r.read_samples(&mut out[1..], n, 2);
            black_box(&out);
        }
        let ns = a.elapsed().as_nanos() as f64 / FRAMES as f64;
        println!(
            "beeper, {per_frame:>4} edges/frame                             {:>9.1} us/frame ({:.1} ns per add_delta incl. reads)",
            ns / 1000.0,
            ns / (2.0 * per_frame as f64)
        );
    }
}
