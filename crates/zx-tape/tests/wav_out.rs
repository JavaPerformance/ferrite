//! `Tape::to_wav`: tapes rendered as audio and read back by the WAV
//! reader. The edges of the audio must be the tape's (to within two
//! samples after the lead-in: the reader's Schmitt trigger fires a little
//! early on the first edge after a silence, when its hysteresis has shrunk
//! to the minimum; within one sample otherwise), and the reference decoder must find the same bytes,
//! at 44.1 and 48 kHz, 8 and 16 bits, on the 48K and 128K clocks.

mod common;
use common::*;
use zx_tape::{Tape, TapeFormat, TapePlayer, WavOptions};

/// A header + data pair as a TAP.
fn program() -> (Vec<Vec<u8>>, Vec<u8>) {
    let h = header(3, "WAVTEST", 300, 32768, 32768);
    let d = rom_block(0xFF, &noise(300, 7));
    let t = tap(&[h.clone(), d.clone()]);
    (vec![h, d], t)
}

/// The edges of `data` played at `hz`.
fn tape_edges(data: &[u8], name: &str, hz: f64) -> Vec<Edge> {
    edges(&mut player(data, name, hz), u64::MAX)
}

/// The WAV's samples as numbers (8-bit unsigned or 16-bit signed).
fn samples(wav: &[u8]) -> Vec<i32> {
    let bits = u16::from_le_bytes([wav[34], wav[35]]);
    let data = &wav[44..];
    if bits == 8 { data.iter().map(|&b| b as i32).collect() } else { data.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as i32).collect() }
}

/// Every edge of the WAV within `tol` T-states of the tape's (shifted by
/// the lead-in), same count, same levels.
fn same_edges(tape: &[Edge], wav: &[Edge], lead: u64, tol: u64, what: &str) {
    assert_eq!(tape.len(), wav.len(), "{what}: edge count");
    let mut worst = 0;
    for (a, b) in tape.iter().zip(wav) {
        assert_eq!(a.level, b.level, "{what}: level at {}", a.t);
        let d = (a.t + lead).abs_diff(b.t);
        worst = worst.max(d);
        assert!(d <= tol, "{what}: edge at {} came at {} ({d} T off)", a.t + lead, b.t);
    }
    eprintln!("{what}: {} edges, worst {worst} T off", tape.len());
}

#[test]
fn tap_round_trip() {
    let (blocks, t) = program();
    for (rate, bits) in [(44_100, 8), (44_100, 16), (48_000, 8), (48_000, 16)] {
        let o = WavOptions { rate, bits, ..Default::default() };
        let tape = Tape::from_bytes(&t, "p.tap").unwrap();
        let w = tape.to_wav(&o).unwrap();
        // The header: PCM, mono, the rate and size asked for.
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([w[20], w[21]]), 1);
        assert_eq!(u16::from_le_bytes([w[22], w[23]]), 1);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), rate);
        assert_eq!(u16::from_le_bytes([w[34], w[35]]), bits);
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
        // Low at the start and at the end; the levels used are symmetric.
        let s = samples(&w);
        let (lo, hi) = (*s.iter().min().unwrap(), *s.iter().max().unwrap());
        assert_eq!(s[0], lo);
        assert_eq!(*s.last().unwrap(), lo);
        if bits == 8 {
            assert_eq!((lo, hi), (128 - 114, 128 + 114));
        } else {
            assert_eq!((lo, hi), (-29490, 29490));
        }
        // The length: lead-in, the tape, the tail.
        let secs = s.len() as f64 / rate as f64;
        let tape_s = tape_edges(&t, "p.tap", HZ48).last().unwrap().t as f64 / 3.5e6;
        assert!((secs - (tape_s + 1.0)).abs() < 1.01, "{secs} s for a {tape_s} s tape");
        let back = Tape::from_bytes(&w, "p.wav").unwrap();
        assert_eq!(back.format, TapeFormat::Wav);
        for hz in [HZ48, HZ128] {
            let what = format!("{rate} Hz {bits}-bit at {hz} Hz");
            let lead = (0.5 * hz) as u64;
            let sample = (2.0 * hz / rate as f64).ceil() as u64;
            same_edges(&tape_edges(&t, "p.tap", hz), &edges(&mut TapePlayer::new(back.clone(), hz), u64::MAX), lead, sample, &what);
            let mut p = TapePlayer::new(back.clone(), hz);
            let d = decode(&widths(&edges(&mut p, u64::MAX)), ROM_T.scaled(hz / HZ48), sampled_tol(rate));
            let got: Vec<&Vec<u8>> = d.iter().map(|x| &x.bytes).collect();
            assert_eq!(got, blocks.iter().collect::<Vec<_>>(), "{what}");
        }
    }
}

/// TZX turbo, pure tone, pulse sequence and pure data blocks as written;
/// a stop point becomes silence and the tape goes on.
#[test]
fn tzx_blocks_as_written() {
    let fast = Turbo { pilot: 1200, sync1: 400, sync2: 400, zero: 400, one: 800, pilot_count: 1500, used: 8, pause: 200 };
    let a = rom_block(0xFF, &noise(64, 3));
    let b = rom_block(0xFF, &noise(64, 4));
    let mut stop = b12(1000, 300);
    stop.extend(b13(&[300, 600, 900]));
    let file = tzx(&[b11(fast, &a), stop, b20(0), b11(ROM, &b)]);
    let tape = Tape::from_bytes(&file, "t.tzx").unwrap();
    let o = WavOptions { stop_ms: 1500, ..Default::default() };
    let w = tape.to_wav(&o).unwrap();
    let back = Tape::from_bytes(&w, "t.wav").unwrap();
    let e_tape = tape_edges(&file, "t.tzx", HZ48);
    let e_wav = edges(&mut TapePlayer::new(back, HZ48), u64::MAX);
    // Up to the stop point the edges are the tape's; after it they are
    // 1.5 s later (the player waits for play() there, the file does not).
    let lead = 1_750_000;
    assert_eq!(e_tape.len(), e_wav.len());
    let n_first = (0..e_tape.len()).find(|&i| (e_tape[i].t + lead).abs_diff(e_wav[i].t) > 10_000).expect("the stop's silence");
    same_edges(&e_tape[..n_first], &e_wav[..n_first], lead, 160, "before the stop");
    let gap = e_wav[n_first].t - (e_tape[n_first].t + lead);
    assert!(gap.abs_diff(1500 * 3500) <= 160, "the stop's silence: {gap} T");
    same_edges(&e_tape[n_first..], &e_wav[n_first..], lead + gap, 160, "after the stop");
    let d = decode(&widths(&e_wav), ROM_T, sampled_tol(44_100));
    assert_eq!(d.len(), 1, "the ROM-speed block");
    assert_eq!(d[0].bytes, b);
    let t = Timing { pilot: 1200.0, sync1: 400.0, sync2: 400.0, zero: 400.0, one: 800.0 };
    let d = decode(&widths(&e_wav), t, sampled_tol(44_100));
    assert_eq!(d[0].bytes, a, "the turbo block");
}

/// A PZX (pulses, data and pauses) renders as its edges and decodes to
/// the same blocks.
#[test]
fn pzx_as_written() {
    let (blocks, _) = program();
    let [h, d] = [&blocks[0], &blocks[1]];
    let file = [
        pzx_header("WAV test", &[]),
        pzx_puls(&[(8063, 2168), (1, 667), (1, 735)]),
        pzx_data(true, h.len() as u32 * 8, 945, &[855, 855], &[1710, 1710], h),
        pzx_paus(3_500_000, false),
        pzx_puls(&[(3223, 2168), (1, 667), (1, 735)]),
        pzx_data(true, d.len() as u32 * 8, 945, &[855, 855], &[1710, 1710], d),
        pzx_paus(3_500_000, false),
    ]
    .concat();
    let tape = Tape::from_bytes(&file, "p.pzx").unwrap();
    assert_eq!(tape.format, TapeFormat::Pzx);
    let back = Tape::from_bytes(&tape.to_wav(&WavOptions::default()).unwrap(), "p.wav").unwrap();
    let wav = edges(&mut TapePlayer::new(back, HZ48), u64::MAX);
    let sample = (2.0 * HZ48 / 44_100.0).ceil() as u64;
    same_edges(&tape_edges(&file, "p.pzx", HZ48), &wav, (0.5 * HZ48) as u64, sample, "pzx");
    let d = decode(&widths(&wav), ROM_T, sampled_tol(44_100));
    let got: Vec<&Vec<u8>> = d.iter().map(|x| &x.bytes).collect();
    assert_eq!(got, blocks.iter().collect::<Vec<_>>());
}

#[test]
fn options_are_checked() {
    let (_, t) = program();
    let tape = Tape::from_bytes(&t, "p.tap").unwrap();
    for o in [
        WavOptions { rate: 4000, ..Default::default() },
        WavOptions { bits: 24, ..Default::default() },
        WavOptions { level: 1.5, ..Default::default() },
        WavOptions { level: f32::NAN, ..Default::default() },
    ] {
        assert!(tape.to_wav(&o).is_err(), "{o:?}");
    }
    // An endless loop is refused rather than rendered for ever.
    let file = tzx(&[b12(2168, 65535), vec![0x23, 0xFF, 0xFF]]); // jump back to it
    let e = Tape::from_bytes(&file, "l.tzx").unwrap().to_wav(&WavOptions::default()).unwrap_err();
    assert!(e.to_string().contains("hours"), "{e}");
}
