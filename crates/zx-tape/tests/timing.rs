//! Clock scaling exactness and advance/next_edge consistency.

mod common;
use common::*;
use zx_tape::{Tape, TapePlayer};

#[test]
fn scaling_is_exact_over_a_long_tape() {
    // 20 x 65535 pilot pulses: about 13 minutes of tone.
    let blocks: Vec<Vec<u8>> = (0..20).map(|_| b12(2168, 65535)).collect();
    let mut p = player(&tzx(&blocks), "t.tzx", HZ128);
    let e = edges(&mut p, u64::MAX);
    assert_eq!(e.len(), 20 * 65535);
    for (k, edge) in e.iter().enumerate() {
        let k = k as u128 + 1;
        let ideal = k * 2168 * 3_546_900 / 3_500_000;
        assert_eq!(edge.t as u128, ideal, "edge {k}");
    }
}

#[test]
fn scaling_mixed_time_bases_stays_within_one_tstate() {
    let csw: Vec<u32> = (0..5000).map(|i| 7 + (i % 13)).collect();
    let dr: Vec<u8> = noise(2000, 9);
    let img = tzx(&[
        b12(2168, 3001),
        b18(0, 44100, true, &csw),
        b15(79, 0, 8, &dr),
        b12(855, 4001),
    ]);
    for hz in [HZ48, HZ128, 3_528_000.0, 7_000_000.0] {
        let mut p = player(&img, "t.tzx", hz);
        let got = edges(&mut p, u64::MAX);
        // Ideal level-change times as exact fractions of a second.
        let mut ideal: Vec<f64> = Vec::new();
        let mut t = 0.0f64; // seconds
        let mut level = false;
        let mut segs: Vec<(bool, f64)> = Vec::new();
        for _ in 0..3001 {
            segs.push((level, 2168.0 / 3.5e6));
            level = !level;
        }
        for &c in &csw {
            segs.push((level, c as f64 / 44100.0));
            level = !level;
        }
        // The DR sets its own levels; afterwards the level is its last one.
        for i in 0..dr.len() * 8 {
            segs.push((dr[i / 8] & (0x80 >> (i % 8)) != 0, 79.0 / 3.5e6));
        }
        level = segs.last().unwrap().0;
        for _ in 0..4001 {
            segs.push((level, 855.0 / 3.5e6));
            level = !level;
        }
        let mut prev = segs[0].0;
        for &(l, d) in &segs {
            if l != prev {
                ideal.push(t * hz);
                prev = l;
            }
            t += d;
        }
        if level != prev {
            ideal.push(t * hz);
        }
        assert_eq!(got.len(), ideal.len(), "hz={hz}");
        for (g, i) in got.iter().zip(&ideal) {
            let g = g.t as f64;
            assert!(
                g <= i + 1e-3 && g > i - 1.0,
                "hz={hz}: edge at {g}, ideal {i}"
            );
        }
    }
}

/// A tape that exercises every kind of segment.
fn mixed_tape() -> Vec<u8> {
    let fast = Turbo {
        pilot: 1000,
        sync1: 300,
        sync2: 400,
        zero: 350,
        one: 700,
        pilot_count: 500,
        used: 6,
        pause: 3,
    };
    tzx(&[
        b30("mixed"),
        b10(2, &rom_block(0xFF, &noise(30, 5))),
        b11(fast, &noise(40, 1)),
        b2b(true),
        b12(1500, 7),
        b13(&[100, 0, 250, 1, 999]),
        b24(2),
        b14(300, 600, 4, 1, &noise(5, 2)),
        b25(),
        b15(79, 2, 5, &noise(30, 3)),
        b18(1, 22050, false, &[3, 9, 1, 300, 2, 2, 50]),
        b19(
            1,
            &[sym(0, &[900]), sym(1, &[400, 450])],
            &[(0, 50), (1, 1)],
            &[sym(0, &[300, 300]), sym(2, &[600]), sym(3, &[700, 0, 900])],
            &[0, 1, 2, 2, 1, 0, 0, 2],
        ),
        b20(1),
        b12(2000, 3),
    ])
}

/// Level-change times seen when advancing 1 T-state at a time.
fn edges_by_single_steps(img: &[u8], hz: f64) -> Vec<Edge> {
    let mut p = player(img, "t.tzx", hz);
    p.play();
    let mut out = Vec::new();
    let mut t = 0u64;
    let mut level = p.level();
    while p.is_playing() {
        p.advance(1);
        t += 1;
        if p.level() != level {
            level = p.level();
            out.push(Edge { t, level });
        }
    }
    assert!(p.at_end());
    out
}

fn level_at(e: &[Edge], initial: bool, t: u64) -> bool {
    match e.partition_point(|x| x.t <= t) {
        0 => initial,
        i => e[i - 1].level,
    }
}

#[test]
fn single_steps_and_jumps_agree() {
    let img = mixed_tape();
    for hz in [HZ48, HZ128] {
        let a = edges_by_single_steps(&img, hz);
        let mut p = player(&img, "t.tzx", hz);
        let b = edges(&mut p, u64::MAX);
        assert_eq!(a, b, "hz={hz}");
        assert!(a.len() > 1000);

        // Random step sizes, ignoring next_edge: the level must follow the
        // same function of time, and next_edge must predict it.
        let mut p = player(&img, "t.tzx", hz);
        p.play();
        let initial = p.level();
        let mut t = 0u64;
        let mut x = 0x1234_5678u32;
        while p.is_playing() {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let step = match x % 10 {
                0 => x % 200_000,
                1..=3 => x % 5,
                _ => x % 3000,
            }
            .max(1);
            if let Some(d) = p.next_edge() {
                let expect = a[a.partition_point(|e| e.t <= t)].t;
                assert_eq!(t + d as u64, expect, "next_edge at {t}");
            }
            p.advance(step);
            t += step as u64;
            if p.is_playing() {
                assert_eq!(p.level(), level_at(&a, initial, t), "level at {t}");
            }
        }
        assert!(t >= a.last().unwrap().t);
    }
}

#[test]
fn huge_advance_crosses_everything() {
    let img = mixed_tape();
    let a = edges_by_single_steps(&img, HZ48);
    let mut p = player(&img, "t.tzx", HZ48);
    p.play();
    let end = a.last().unwrap().t;
    p.advance((end - 1) as u32);
    assert!(p.is_playing());
    assert_eq!(p.level(), level_at(&a, false, end - 1));
    p.advance(u32::MAX);
    assert!(p.at_end() && p.take_stop_event());
    assert_eq!(p.level(), a.last().unwrap().level);

    // Hours of silence in one call.
    let blocks: Vec<Vec<u8>> = (0..1000).map(|_| b20(65535)).chain([b12(100, 1)]).collect();
    let mut p = player(&tzx(&blocks), "t.tzx", HZ48);
    p.play();
    assert_eq!(p.next_edge(), None, "too far away to report");
    for _ in 0..53 {
        p.advance(u32::MAX);
    }
    assert!(p.is_playing());
    let total = 1000u64 * 65535 * 3500;
    let done = 53 * u32::MAX as u64;
    assert_eq!(p.next_edge(), Some((total - done + 100) as u32));
}

#[test]
fn changing_the_clock_mid_tape() {
    let img = tzx(&[b12(2000, 100)]);
    let mut p = player(&img, "t.tzx", HZ48);
    p.play();
    p.advance(1000);
    assert_eq!(p.next_edge(), Some(1000));
    p.set_cpu_hz(7_000_000.0);
    assert_eq!(p.next_edge(), Some(2000));
    p.advance(2000);
    assert_eq!(p.next_edge(), Some(4000));
    p.set_cpu_hz(7_000_000.0);
    assert_eq!(p.next_edge(), Some(4000));
}

#[test]
fn stopped_player_does_not_move() {
    let mut p = TapePlayer::new(
        Tape::from_bytes(&tzx(&[b12(1000, 4)]), "t.tzx").unwrap(),
        HZ48,
    );
    assert_eq!(p.next_edge(), None);
    p.advance(5000);
    assert!(!p.level() && p.current_block() == 0);
    p.play();
    p.advance(500);
    p.stop();
    assert_eq!(p.next_edge(), None);
    p.advance(10_000);
    p.play();
    assert_eq!(p.next_edge(), Some(500));
}
