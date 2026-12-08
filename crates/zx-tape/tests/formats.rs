//! TAP, CSW, PZX and WAV: synthetic files rendered in the test, parsed back
//! and decoded from the edge stream.

mod common;
use common::*;
use zx_tape::{Tape, TapeFormat, TapePlayer};

/// A header + data pair and its exact 3.5 MHz pulse train (with pauses).
fn program() -> (Vec<Vec<u8>>, Vec<u64>) {
    let h = header(0, "RENDER", 40, 10, 40);
    let d = rom_block(0xFF, &noise(40, 11));
    let mut pulses = rom_pulses(
        Turbo {
            pilot_count: 8063,
            ..ROM
        },
        &h,
    );
    // 1 s pause: the last pulse was low, so high for 1 ms, then low; the
    // next pilot pulse continues the low level.
    pulses.push(3500);
    let mut second = rom_pulses(ROM, &d);
    second[0] += 3_496_500;
    pulses.extend(second);
    pulses.push(3500);
    pulses.push(3_496_500);
    (vec![h, d], pulses)
}

fn check_decodes(p: &mut TapePlayer, blocks: &[Vec<u8>], tm: Timing, tol: f64) {
    let e = edges(p, u64::MAX);
    let d = decode(&widths(&e), tm, tol);
    let got: Vec<&Vec<u8>> = d.iter().map(|x| &x.bytes).collect();
    let want: Vec<&Vec<u8>> = blocks.iter().collect();
    assert_eq!(got, want);
}

#[test]
fn tap_descriptions() {
    let blocks = [
        header(0, "HORACE", 100, 10, 100),
        header(0, "NOAUTO", 100, 32768, 100),
        header(1, "nums", 50, 0x8100, 0),
        header(2, "chars", 50, 0xC100, 0),
        header(3, "screen", 6912, 16384, 32768),
        rom_block(0xFF, &[0; 6912]),
        {
            let mut b = rom_block(0xFF, &[1, 2, 3]);
            b[1] ^= 1;
            b
        },
    ];
    let tape = Tape::from_bytes(&tap(&blocks), "x.tap").unwrap();
    assert_eq!(tape.format, TapeFormat::Tap);
    let d: Vec<&str> = tape
        .blocks()
        .iter()
        .map(|b| b.description.as_str())
        .collect();
    assert_eq!(
        d,
        [
            "Program: \"HORACE\" LINE 10",
            "Program: \"NOAUTO\"",
            "Number array: \"nums\"",
            "Character array: \"chars\"",
            "Bytes: \"screen\" 16384,6912",
            "Data 6914 bytes",
            "Data 5 bytes (bad checksum)",
        ]
    );
    assert!(
        tape.blocks()
            .iter()
            .all(|b| b.kind == "Standard" && b.has_data)
    );
    assert_eq!(tape.block_data(5).map(|b| b.len()), Some(6914));
}

#[test]
fn format_detection() {
    let t = tap(&[rom_block(0xFF, &[1, 2])]);
    // Content wins over the name.
    assert_eq!(
        Tape::from_bytes(&t, "game.tzx").unwrap().format,
        TapeFormat::Tap
    );
    assert_eq!(
        Tape::from_bytes(&tzx(&[b12(100, 1)]), "game.tap")
            .unwrap()
            .format,
        TapeFormat::Tzx
    );
    // An empty file is an empty TAP.
    assert!(
        Tape::from_bytes(&[], "new.tap")
            .unwrap()
            .blocks()
            .is_empty()
    );
    // Garbage is an error.
    assert!(Tape::from_bytes(&[1, 2, 3], "x.bin").is_err());
    // A truncated last block is accepted only for a .tap name.
    let mut cut = t.clone();
    cut.pop();
    assert!(Tape::from_bytes(&cut, "x.bin").is_err());
    let lenient = Tape::from_bytes(&cut, "x.TAP").unwrap();
    assert_eq!(lenient.block_data(0), Some(&[0xFF, 1, 2][..]));
    // A TAP whose first block starts like a PZX signature: named .tap, it
    // falls back to TAP.
    let mut odd = b"PZXT".to_vec();
    odd.extend_from_slice(&[b'X'; 0x5A50 - 2]);
    assert!(Tape::from_bytes(&odd, "odd.bin").is_err());
    assert_eq!(
        Tape::from_bytes(&odd, "odd.tap").unwrap().format,
        TapeFormat::Tap
    );
}

#[test]
fn csw_files() {
    let (blocks, pulses) = program();
    for rate in [44100u32, 22050, 96000] {
        let samples = to_samples(&pulses, rate);
        let mut files = vec![
            ("v2 rle", csw_v2(rate, false, false, &samples)),
            ("v2 zrle", csw_v2(rate, true, false, &samples)),
        ];
        if rate <= 65535 {
            files.push(("v1", csw_v1(rate as u16, false, &samples)));
        }
        for (what, f) in files {
            eprintln!("CSW {what} at {rate} Hz");
            let tape = Tape::from_bytes(&f, "x.csw").unwrap();
            assert_eq!(tape.format, TapeFormat::Csw, "{what}");
            assert_eq!(tape.blocks().len(), 1);
            assert_eq!(tape.blocks()[0].kind, "CSW recording");
            for hz in [HZ48, HZ128] {
                let mut p = TapePlayer::new(tape.clone(), hz);
                check_decodes(&mut p, &blocks, ROM_T.scaled(hz / HZ48), sampled_tol(rate));
            }
            // Exact edge times: cumulative sample counts scaled by
            // 3.5 MHz / rate, rounded down.
            let mut p = TapePlayer::new(tape.clone(), HZ48);
            let e = edges(&mut p, u64::MAX);
            let mut s = 0u64;
            for (edge, &n) in e.iter().zip(&samples) {
                s += n as u64;
                assert_eq!(edge.t, s * 3_500_000 / rate as u64);
            }
        }
    }
    // Initial polarity.
    let mut p = player(&csw_v2(44100, true, true, &[100, 100]), "x.csw", HZ48);
    p.play();
    assert!(p.level());
    // Bad files.
    assert!(Tape::from_bytes(&csw_v2(0, false, false, &[1]), "x.csw").is_err());
    let mut bad = csw_v2(44100, true, false, &[1, 2, 3]);
    let n = bad.len();
    bad[n - 3] ^= 0xFF;
    bad.truncate(n - 2);
    assert!(Tape::from_bytes(&bad, "x.csw").is_err());
}

#[test]
fn pzx_file() {
    let (blocks, _) = program();
    let [h, d] = [&blocks[0], &blocks[1]];
    let img = [
        pzx_header(
            "Render test",
            &[
                ("Author", "Someone"),
                ("Year", "2026"),
                ("Edition", "first"),
            ],
        ),
        pzx_puls(&[(8063, 2168), (1, 667), (1, 735)]),
        pzx_data(true, h.len() as u32 * 8, 945, &[855, 855], &[1710, 1710], h),
        pzx_paus(3_500_000, false),
        pzx_brws("Data block"),
        pzx_puls(&[(3223, 2168), (1, 667), (1, 735)]),
        pzx_data(true, d.len() as u32 * 8, 945, &[855, 855], &[1710, 1710], d),
        pzx_paus(3_500_000, false),
        pzx_block(b"XTRA", &[1, 2, 3]),
    ]
    .concat();
    let tape = Tape::from_bytes(&img, "x.pzx").unwrap();
    assert_eq!(tape.format, TapeFormat::Pzx);
    let kinds: Vec<&str> = tape.blocks().iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "Header", "Pulses", "Data", "Pause", "Browse", "Pulses", "Data", "Pause", "Unknown"
        ]
    );
    assert_eq!(tape.blocks()[0].description, "Render test");
    assert_eq!(tape.blocks()[1].description, "8065 pulses");
    assert_eq!(tape.blocks()[2].description, "Program: \"RENDER\" LINE 10");
    assert_eq!(tape.blocks()[3].description, "Pause 1000 ms");
    let a = tape.archive_info();
    assert_eq!(a.title.as_deref(), Some("Render test"));
    assert_eq!(a.authors.as_deref(), Some("Someone"));
    assert_eq!(a.year.as_deref(), Some("2026"));
    assert_eq!(a.other, vec![("Edition".to_string(), "first".to_string())]);

    let mut p = TapePlayer::new(tape.clone(), HZ48);
    let e = edges(&mut p, u64::MAX);
    let w = widths(&e);
    let mut expect = rom_pulses(
        Turbo {
            pilot_count: 8063,
            ..ROM
        },
        h,
    );
    expect.push(945); // tail pulse (high), then the PAUS goes low
    let mut second = rom_pulses(ROM, d);
    second[0] += 3_500_000;
    expect.extend(second);
    expect.push(945);
    assert_eq!(w, expect);
    let mut p = TapePlayer::new(tape, HZ128);
    check_decodes(&mut p, &blocks, ROM_T.scaled(HZ128 / HZ48), 0.01);
}

#[test]
fn pzx_levels_and_encodings() {
    let hdr = pzx_header("", &[]);
    // PULS starts low; a leading zero-length pulse makes it start high.
    for (lead, start_high) in [(vec![], false), (vec![(1, 0)], true)] {
        let mut pulses = lead.clone();
        pulses.extend([(3, 1000), (1, 100_000), (3, 0), (1, 500)]);
        let img = [hdr.clone(), pzx_puls(&pulses)].concat();
        let mut p = player(&img, "x.pzx", HZ48);
        p.play();
        assert_eq!(p.level(), start_high);
        p.stop();
        let e = edges(&mut p, u64::MAX);
        // 1000 x3, 100000 (long encoding), three zero pulses (one net
        // toggle) so the 500 merges with the 100000; at the end the last
        // pulse ends with an edge: to low when it was high, else to high
        // for 1 ms (a stopped tape is low, the edge must not get lost).
        let mut expect = vec![1000, 1000, 1000, 100_500];
        if start_high {
            expect.push(3500);
        }
        assert_eq!(widths(&e), expect);
        assert_eq!(e[0].level, !start_high);
    }
    // DATA initial level, sequences of any length, no tail.
    let img = [
        hdr.clone(),
        pzx_data(true, 4, 0, &[300], &[400, 500, 600], &[0b0110_0000]),
    ]
    .concat();
    let mut p = player(&img, "x.pzx", HZ48);
    p.play();
    assert!(p.level());
    p.stop();
    let e = edges(&mut p, u64::MAX);
    // The last pulse is low: the end of the tape finishes it with 1 ms high.
    assert_eq!(widths(&e), vec![300, 400, 500, 600, 400, 500, 600, 300, 3500]);
    // PAUS keeps its level; STOP and STOP-if-48K.
    let img = [
        hdr.clone(),
        pzx_paus(1000, true),
        pzx_stop(1),
        pzx_paus(2000, false),
        pzx_stop(0),
        pzx_paus(500, true),
    ]
    .concat();
    let mut p = player(&img, "x.pzx", HZ48);
    p.set_48k_mode(false);
    p.play();
    assert!(p.level());
    p.advance(1500);
    assert!(
        p.is_playing() && !p.level(),
        "STOP flag 1 ignored in 128K mode"
    );
    p.advance(1500);
    assert!(!p.is_playing() && p.take_stop_event() && !p.at_end());
    p.play();
    assert!(p.level());
    let mut p = player(&img, "x.pzx", HZ48);
    p.set_48k_mode(true);
    p.play();
    p.advance(1500);
    assert!(!p.is_playing() && p.take_stop_event());
    // Bad files.
    assert!(
        Tape::from_bytes(&[b"PZXT".as_slice(), &[2, 0, 0, 0, 2, 0]].concat(), "x.pzx").is_err()
    );
    assert!(Tape::from_bytes(&[hdr, pzx_block(b"PULS", &[0x00])].concat(), "x.pzx").is_err());
}

/// Render pulses as a square wave (levels alternate, starting low).
fn square(pulses: &[u64], rate: u32, amp: f64, offset: f64, noise_amp: f64) -> Vec<f64> {
    let s = to_samples(pulses, rate);
    let mut out = Vec::new();
    let mut level = false;
    let mut x = 99u32;
    for n in s {
        for _ in 0..n {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let r = (x as f64 / u32::MAX as f64 - 0.5) * 2.0 * noise_amp;
            out.push(offset + if level { amp } else { -amp } + r);
        }
        level = !level;
    }
    out
}

#[test]
fn wav_files() {
    let (blocks, pulses) = program();
    let cases = [
        (
            "8-bit mono",
            44100,
            8,
            1,
            square(&pulses, 44100, 0.7, 0.0, 0.0),
        ),
        (
            "16-bit stereo, offset, noise",
            44100,
            16,
            2,
            square(&pulses, 44100, 0.5, 0.1, 0.02),
        ),
        (
            "24-bit 48 kHz quiet",
            48000,
            24,
            1,
            square(&pulses, 48000, 0.05, 0.0, 0.002),
        ),
        ("float", 22050, 0, 1, square(&pulses, 22050, 0.9, 0.0, 0.0)),
        (
            "unipolar",
            44100,
            16,
            1,
            square(&pulses, 44100, 0.4, 0.4, 0.0),
        ),
    ];
    for (what, rate, bits, ch, samples) in cases {
        let f = wav(rate, bits, ch, &samples);
        let tape = Tape::from_bytes(&f, "x.wav").unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(tape.format, TapeFormat::Wav);
        assert_eq!(tape.blocks()[0].kind, "WAV recording");
        for hz in [HZ48, HZ128] {
            let mut p = TapePlayer::new(tape.clone(), hz);
            let e = edges(&mut p, u64::MAX);
            let d = decode(
                &widths(&e),
                ROM_T.scaled(hz / HZ48),
                sampled_tol(rate) + 0.03,
            );
            let got: Vec<&Vec<u8>> = d.iter().map(|x| &x.bytes).collect();
            assert_eq!(got, blocks.iter().collect::<Vec<_>>(), "{what} at {hz}");
        }
    }
    // A sine-ish recording: one cycle per bit pair at the 1-bit rate.
    let mut s = Vec::new();
    let data = rom_block(0xFF, &noise(30, 5));
    let tone = |half: f64, n: usize, s: &mut Vec<f64>| {
        let rate = 44100.0;
        let len = (half / 3.5e6 * rate * 2.0 * n as f64).round() as usize;
        let start = s.len();
        for i in 0..len {
            s.push(0.6 * (std::f64::consts::PI * (i as f64) / (half / 3.5e6 * rate)).sin());
        }
        let _ = start;
    };
    for _ in 0..1600 {
        tone(2168.0, 1, &mut s);
    }
    tone(700.0, 1, &mut s);
    for &b in &data {
        for k in (0..8).rev() {
            tone(if b >> k & 1 == 1 { 1710.0 } else { 855.0 }, 1, &mut s);
        }
    }
    tone(945.0, 1, &mut s); // ends the last bit with an edge
    s.extend(std::iter::repeat_n(0.0, 4410));
    let mut p = player(&wav(44100, 16, 1, &s), "sine.wav", HZ48);
    let e = edges(&mut p, u64::MAX);
    let d = decode(
        &widths(&e),
        Timing {
            sync1: 700.0,
            sync2: 700.0,
            ..ROM_T
        },
        0.2,
    );
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].bytes, data);
    // Unsupported encodings.
    let mut bad = wav(44100, 16, 1, &[0.0; 10]);
    bad[20] = 2; // ADPCM
    assert!(Tape::from_bytes(&bad, "x.wav").is_err());
}

#[test]
fn wav_chunks_and_padding() {
    let samples: Vec<f64> = (0..2000)
        .map(|i| if (i / 50) % 2 == 0 { -0.5 } else { 0.5 })
        .collect();
    let plain = wav(44100, 16, 1, &samples);
    // Insert an odd-sized LIST chunk (with its pad byte) before "fmt ".
    let mut v = plain[..12].to_vec();
    v.extend_from_slice(b"LIST\x03\x00\x00\x00abc\x00");
    v.extend_from_slice(&plain[12..]);
    let a = edges(&mut player(&plain, "a.wav", HZ48), u64::MAX);
    let b = edges(&mut player(&v, "b.wav", HZ48), u64::MAX);
    assert_eq!(a, b);
    // 50-sample half periods: 50 * 3.5M / 44100 = 3968.25 T (the first
    // edge comes early, before the envelope has seen a full swing).
    assert_eq!(a.len(), 39);
    for &w in &widths(&a)[2..] {
        assert!((3967..=3970).contains(&w), "{w}");
    }
}
