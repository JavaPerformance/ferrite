//! Synthetic TZX images of every block type, played through the player and
//! checked edge by edge.

mod common;
use common::*;
use zx_tape::{Tape, TapeFormat};

fn run(blocks: &[Vec<u8>]) -> Vec<Edge> {
    let mut p = player(&tzx(blocks), "t.tzx", HZ48);
    edges(&mut p, u64::MAX)
}

/// (time, level) pairs, for compact expectations.
fn tl(e: &[Edge]) -> Vec<(u64, bool)> {
    e.iter().map(|x| (x.t, x.level)).collect()
}

const H: bool = true;
const L: bool = false;

#[test]
fn standard_header_exact_pulses() {
    let h = header(0, "HELLO", 100, 10, 100);
    let mut p = player(&tzx(&[b10(1000, &h)]), "t.tzx", HZ48);
    assert!(!p.level(), "a tape starts low");
    let e = edges(&mut p, u64::MAX);
    let w = widths(&e);
    let mut expect = rom_pulses(
        Turbo {
            pilot_count: 8063,
            ..ROM
        },
        &h,
    );
    assert_eq!(expect.len(), 8063 + 2 + 19 * 16);
    // The pause: the last pulse was low, so the level is high for 1 ms,
    // then low.
    expect.push(3500);
    assert_eq!(w, expect);
    assert!(e[0].level, "first edge goes high");
    for pair in e.windows(2) {
        assert_ne!(pair[0].level, pair[1].level);
    }
    assert!(!e.last().unwrap().level);
    let decoded = decode(&w, ROM_T, 0.02);
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].bytes, h);
    assert_eq!(decoded[0].pilot_pulses, 8063);
}

#[test]
fn pause_after_block_lasts_exactly_and_ends_tape() {
    let h = header(3, "screen", 6912, 16384, 32768);
    let pulses: u64 = rom_pulses(
        Turbo {
            pilot_count: 8063,
            ..ROM
        },
        &h,
    )
    .iter()
    .sum();
    let total = pulses + 3_500_000; // 1000 ms pause = 3.5M T at 3.5 MHz
    let mut p = player(&tzx(&[b10(1000, &h)]), "t.tzx", HZ48);
    p.play();
    let mut t = 0u64;
    while total - 1 - t > 1_000_000 {
        p.advance(1_000_000);
        t += 1_000_000;
    }
    p.advance((total - 1 - t) as u32);
    assert!(p.is_playing() && !p.at_end());
    assert!(!p.take_stop_event());
    assert_eq!(p.current_block(), 0);
    p.advance(1);
    assert!(!p.is_playing() && p.at_end());
    assert!(p.take_stop_event());
    assert!(!p.take_stop_event(), "reported once");
    assert_eq!(p.current_block(), 1);
    assert!(!p.level());
}

#[test]
fn tap_matches_tzx_standard_blocks() {
    let h = header(0, "PROG", 20, 10, 20);
    let data = rom_block(0xFF, &noise(20, 7));
    let mut a = player(&tap(&[h.clone(), data.clone()]), "x.tap", HZ48);
    let mut b = player(&tzx(&[b10(1000, &h), b10(1000, &data)]), "x.tzx", HZ48);
    assert_eq!(a.tape().format, TapeFormat::Tap);
    let ea = edges(&mut a, u64::MAX);
    let eb = edges(&mut b, u64::MAX);
    assert_eq!(ea, eb);
    // Second block: its first pilot pulse continues the low pause.
    let w = widths(&ea);
    let first = 8063 + 2 + 19 * 16 + 1;
    assert_eq!(w[first], 3_496_500 + 2168);
    assert_eq!(&w[first + 1..first + 3223], &[2168; 3222][..]);
    let d = decode(&w, ROM_T, 0.02);
    assert_eq!(d.len(), 2);
    assert_eq!(d[0].bytes, h);
    assert_eq!(d[1].bytes, data);
    assert_eq!(
        d[1].pilot_pulses, 3222,
        "first data pilot pulse merged with the pause"
    );
}

#[test]
fn turbo_block_with_partial_last_byte() {
    let t = Turbo {
        pilot: 1500,
        sync1: 400,
        sync2: 500,
        zero: 500,
        one: 1000,
        pilot_count: 1000,
        used: 5,
        pause: 0,
    };
    let data = noise(50, 3);
    let e = run(&[b11(t, &data)]);
    let w = widths(&e);
    let expect = rom_pulses(t, &data);
    assert_eq!(expect.len(), 1000 + 2 + 49 * 16 + 10);
    // No pause: the end of the tape terminates the last pulse with an edge.
    assert_eq!(w, expect);
    assert!(!e.last().unwrap().level);
}

#[test]
fn pure_tone_and_pulse_sequence() {
    let e = run(&[b12(1000, 5), b13(&[100, 200, 300])]);
    assert_eq!(
        widths(&e),
        vec![1000, 1000, 1000, 1000, 1000, 100, 200, 300]
    );
    assert!(e[0].level);
    // A zero-length pulse still toggles: 100 + 0 + 100 merge into one.
    let e = run(&[b13(&[100, 0, 100, 200])]);
    assert_eq!(tl(&e), vec![(200, H), (400, L)]);
}

#[test]
fn pure_data_block() {
    let data = [0xA5, 0b1010_0000];
    let e = run(&[b14(600, 1200, 3, 0, &data)]);
    assert_eq!(widths(&e), bit_pulses(600, 1200, 3, &data));
    assert_eq!(e.len(), 22);
}

#[test]
fn direct_recording_levels() {
    // Samples 1,1,0,0,1,1,1,0, 1,0: high from the start (no edge reported:
    // the level is set when playing starts), last level low.
    let mut p = player(
        &tzx(&[b15(100, 0, 2, &[0b1100_1110, 0b1000_0000])]),
        "t.tzx",
        HZ48,
    );
    p.play();
    assert!(p.level());
    p.stop();
    let e = edges(&mut p, u64::MAX);
    assert_eq!(
        tl(&e),
        vec![(200, L), (400, H), (700, L), (800, H), (900, L)]
    );

    // Ends high: the pause holds high for 1 ms then goes low; the next pulse
    // continues the low level.
    let e = run(&[b15(100, 10, 2, &[0b1111_0000, 0b1100_0000]), b12(1000, 2)]);
    assert_eq!(
        tl(&e),
        vec![(400, L), (800, H), (4500, L), (37000, H), (38000, L)]
    );

    // Without a pause the level stays: the next pulse prolongs it. (The
    // tape then ends after a low pulse: 1 ms high finishes it.)
    let e = run(&[b15(100, 0, 8, &[0b0000_1111]), b12(1000, 2)]);
    assert_eq!(tl(&e), vec![(400, H), (1800, L), (2800, H), (6300, L)]);
}

#[test]
fn csw_recording_block_rle_and_zrle() {
    let pulses = [10u32, 20, 300, 5];
    for z in [false, true] {
        let tape = Tape::from_bytes(&tzx(&[b18(0, 44100, z, &pulses)]), "t.tzx").unwrap();
        assert_eq!(tape.blocks()[0].kind, "CSW recording");
        let mut p = zx_tape::TapePlayer::new(tape, HZ48);
        let e = edges(&mut p, u64::MAX);
        // Cumulative sample times scaled exactly: floor(s * 3.5M / 44100).
        let at = |s: u64| s * 3_500_000 / 44100;
        assert_eq!(
            tl(&e),
            vec![(at(10), H), (at(30), L), (at(330), H)],
            "z={z}"
        );
        assert!(
            e.last().unwrap().level,
            "CSW leaves the last level: no edge at the end"
        );
    }
}

#[test]
fn generalized_rom_block_matches_standard_block() {
    let h = header(0, "GDB", 5, 0x8000, 5);
    let a = run(&[b10(1000, &h)]);
    let b = run(&[b19_rom(1000, &h)]);
    let (wa, wb) = (widths(&a), widths(&b));
    // Same edges, opposite polarity (flag 0 makes an edge at the very
    // start); so the 0x19 block ends low and its pause has no 1 ms part.
    assert_eq!(&wa[..wa.len() - 1], &wb[..]);
    assert!(!b[0].level);
    assert_eq!(decode(&wb, ROM_T, 0.02)[0].bytes, h);
    let tape = Tape::from_bytes(&tzx(&[b19_rom(1000, &h)]), "t.tzx").unwrap();
    assert_eq!(
        tape.blocks()[0].description,
        "Program: \"GDB\", pause 1000 ms"
    );
    assert!(tape.blocks()[0].has_data);
    assert_eq!(tape.block_data(0), Some(&h[..]));
}

#[test]
fn generalized_polarity_flags() {
    let syms = [
        sym(3, &[1000]),
        sym(2, &[500, 500]),
        sym(1, &[700]),
        sym(0, &[300]),
    ];
    let blk = b19(
        0,
        &syms,
        &[(0, 1), (1, 1), (2, 1), (3, 1), (0, 2)],
        &[],
        &[],
    );
    let mut p = player(&tzx(&[blk]), "t.tzx", HZ48);
    p.play();
    assert!(p.level(), "forced high from the start");
    p.stop();
    let e = edges(&mut p, u64::MAX);
    // high 1000 | low 500 | high 500+700 (flag 1 prolongs) | low 300 |
    // high 1000+1000 (forced high twice) | end: low.
    assert_eq!(
        tl(&e),
        vec![(1000, L), (1500, H), (2700, L), (3000, H), (5000, L)]
    );
}

#[test]
fn generalized_multi_bit_symbols() {
    let syms = [
        sym(0, &[100]),
        sym(0, &[200, 200]),
        sym(0, &[300, 300, 300]),
        sym(3, &[400]),
    ];
    let blk = b19(0, &[], &[], &syms, &[0, 1, 2, 3, 3, 2, 1, 0]);
    let e = run(&[blk]);
    assert_eq!(
        widths(&e),
        vec![
            100, 200, 200, 300, 300, 300, 800, 300, 300, 300, 200, 200, 100
        ]
    );
    assert!(!e.last().unwrap().level);
    // Alphabet of 3: still 2 bits per symbol.
    let syms = [sym(0, &[100]), sym(0, &[200]), sym(0, &[300])];
    let e = run(&[b19(0, &[], &[], &syms, &[2, 0, 1, 2])]);
    assert_eq!(tl(&e), vec![(300, L), (400, H), (600, L), (900, H), (4400, L)]);
}

#[test]
fn pause_block_level_rules() {
    // Odd pulse count: the level is high after the tone, so the pause
    // holds high for 1 ms and then goes low.
    let e = run(&[b12(1000, 3), b20(100), b12(1000, 2)]);
    assert_eq!(
        tl(&e),
        vec![
            (1000, H),
            (2000, L),
            (3000, H),
            (6500, L),
            (354_000, H),
            (355_000, L)
        ]
    );
    // Even count: already low, the pause is low throughout. (The tape ends
    // after a low pulse: 1 ms high finishes it.)
    let e = run(&[b12(1000, 2), b20(100), b12(1000, 1)]);
    assert_eq!(tl(&e), vec![(1000, H), (2000, L), (353_000, H), (356_500, L)]);
    // 1 ms pause while high: all of it high.
    let e = run(&[b12(1000, 1), b20(1), b12(1000, 1)]);
    assert_eq!(tl(&e), vec![(1000, H), (4500, L), (5500, H), (9000, L)]);
}

#[test]
fn stop_the_tape_block() {
    let tape = Tape::from_bytes(&tzx(&[b12(1000, 1), b20(0), b12(500, 2)]), "t.tzx").unwrap();
    assert_eq!(tape.blocks()[1].kind, "Stop");
    let mut p = zx_tape::TapePlayer::new(tape, HZ48);
    p.play();
    assert_eq!(
        p.next_edge(),
        Some(1000),
        "the stop terminates the (low) pulse with an edge"
    );
    // ... held high for 1 ms, then the stopped tape is low.
    p.advance(1000);
    assert_eq!(p.next_edge(), Some(3500));
    assert!(!p.advance(4000));
    assert!(!p.is_playing() && !p.at_end());
    assert!(p.take_stop_event());
    assert_eq!(p.current_block(), 2);
    assert_eq!(p.next_edge(), None);
    p.play();
    assert_eq!(
        p.next_edge(),
        Some(500),
        "the next pulse continues the low level"
    );
    p.advance(500);
    assert_eq!(p.next_edge(), Some(500));
    p.advance(500);
    assert!(!p.level() && !p.is_playing() && p.at_end());
    assert!(p.take_stop_event());
    // Seeking onto the stop block and pressing play goes past it.
    p.seek(1);
    p.play();
    assert!(p.is_playing());
    assert_eq!(p.current_block(), 2);
}

#[test]
fn set_signal_level() {
    let mut p = player(&tzx(&[b2b(true), b12(1000, 2)]), "t.tzx", HZ48);
    p.play();
    assert!(p.level());
    p.stop();
    assert_eq!(tl(&edges(&mut p, u64::MAX)), vec![(1000, L), (2000, H), (5500, L)]);
    // Forcing the level the last pulse had prolongs it.
    let e = run(&[b12(1000, 1), b2b(false), b12(1000, 1)]);
    assert_eq!(tl(&e), vec![(2000, H), (5500, L)]);
}

#[test]
fn loops() {
    let e = run(&[b24(3), b12(1000, 5), b25(), b12(3000, 1)]);
    let mut expect = vec![1000; 15];
    expect.push(3000);
    assert_eq!(widths(&e), expect);
}

#[test]
fn calls_returns_and_jumps() {
    let blocks = [
        b26(&[2, 4]), // 0: call blocks 2 and 4
        b23(5),       // 1: jump to 6
        b12(1000, 1), // 2
        b27(),        // 3
        b12(2000, 1), // 4
        b27(),        // 5
        b12(3000, 1), // 6
    ];
    let tape = Tape::from_bytes(&tzx(&blocks), "t.tzx").unwrap();
    assert_eq!(tape.blocks()[0].description, "Call blocks 2, 4");
    assert_eq!(tape.blocks()[1].description, "Jump to block 6 (+5)");
    let mut p = zx_tape::TapePlayer::new(tape, HZ48);
    p.play();
    assert_eq!(p.current_block(), 2);
    p.advance(1000);
    assert_eq!(p.current_block(), 4);
    p.advance(2000);
    assert_eq!(p.current_block(), 6);
    p.rewind();
    // The last pulse is low: the end of the tape finishes it (1 ms high).
    assert_eq!(widths(&edges(&mut p, u64::MAX)), vec![1000, 2000, 3000, 3500]);

    // A call inside a loop.
    let blocks = [
        b24(2),
        b26(&[3]),
        b25(),
        b23(3),
        b12(500, 1),
        b27(),
        b12(700, 1),
    ];
    assert_eq!(widths(&run(&blocks)), vec![500, 500, 700, 3500]);
    // Backward jump.
    let blocks = [b23(2), b12(300, 1), b12(100, 1), b23(-2), b12(200, 1)];
    // 0 -> 2 (100) -> 3 jumps to 1 (300) -> 2 (100) -> 3 ... endless; cut.
    let mut p = player(&tzx(&blocks), "t.tzx", HZ48);
    let e = edges(&mut p, 2000);
    assert_eq!(&widths(&e)[..5], &[100, 300, 100, 300, 100]);
}

#[test]
fn endless_zero_time_loop_ends_the_tape() {
    let mut p = player(
        &tzx(&[b12(1000, 1), b23(0), b30("x"), b23(-1)]),
        "t.tzx",
        HZ48,
    );
    let e = edges(&mut p, u64::MAX);
    assert_eq!(tl(&e), vec![(1000, H)]);
    assert!(p.at_end());
}

#[test]
fn glue_block_from_concatenated_files() {
    let mut img = tzx(&[b30("first"), b12(1000, 2)]);
    img.extend_from_slice(&tzx(&[b12(500, 2)]));
    let tape = Tape::from_bytes(&img, "t.tzx").unwrap();
    let kinds: Vec<&str> = tape.blocks().iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(kinds, ["Text", "Pure tone", "Glue", "Pure tone"]);
    let mut p = zx_tape::TapePlayer::new(tape, HZ48);
    assert_eq!(widths(&edges(&mut p, u64::MAX)), vec![1000, 1000, 500, 500]);
}

#[test]
fn stop_if_48k() {
    let img = tzx(&[b12(1000, 1), b2a(), b12(1000, 1)]);
    // 128K: plays through.
    let mut p = player(&img, "t.tzx", HZ48);
    p.set_48k_mode(false);
    p.play();
    p.advance(1500);
    assert!(p.is_playing() && !p.take_stop_event());
    p.advance(1000);
    assert!(p.at_end() && p.take_stop_event());
    // 48K: stops at the block, after finishing the low pulse with 1 ms high.
    let mut p = player(&img, "t.tzx", HZ48);
    p.set_48k_mode(true);
    p.play();
    assert_eq!(p.next_edge(), Some(1000));
    p.advance(1500);
    assert!(p.is_playing() && p.level());
    p.advance(3000);
    assert!(!p.is_playing() && !p.at_end());
    assert!(p.take_stop_event());
    assert!(!p.level());
    assert_eq!(p.current_block(), 2);
    p.play();
    assert_eq!(p.next_edge(), Some(1000));
    // Switching the mode while playing changes the prediction.
    let mut p = player(&img, "t.tzx", HZ48);
    p.play();
    p.set_48k_mode(true);
    p.advance(999);
    assert_eq!(p.next_edge(), Some(1));
    p.set_48k_mode(false);
    assert_eq!(p.next_edge(), Some(1));
    p.advance(1);
    assert!(p.is_playing());
}

#[test]
fn info_blocks_and_skipped_blocks() {
    let mut deprecated = vec![0x16, 4, 0, 0, 0, 1, 2, 3, 4];
    deprecated.extend_from_slice(&[0x17, 2, 0, 0, 0, 9, 9]);
    deprecated.extend_from_slice(&[0x34, 1, 2, 3, 4, 5, 6, 7, 8]);
    deprecated.extend_from_slice(&[0x40, 0, 3, 0, 0, 1, 2, 3]);
    deprecated.extend_from_slice(&[0x4B, 2, 0, 0, 0, 0xAA, 0xBB]);
    let img = tzx(&[
        b21("Level 1"),
        b30("Hello\rworld"),
        b31(5, "Insert tape 2"),
        b32(&[
            (0, "Some Game"),
            (1, "Pub Co"),
            (2, "A. Author"),
            (3, "1984"),
            (0xFF, "Note"),
            (0x20, "odd"),
        ]),
        b33(&[(0, 1, 0), (0, 3, 3)]),
        b35("POKEs", &[1, 2, 3]),
        b28(&[(1, "Part 1"), (2, "Part 2")]),
        deprecated,
        b22(),
        b12(1000, 1),
    ]);
    let tape = Tape::from_bytes(&img, "x.tzx").unwrap();
    let rows: Vec<(String, String)> = tape
        .blocks()
        .iter()
        .map(|b| (b.kind.clone(), b.description.clone()))
        .collect();
    let expect = [
        ("Group", "Level 1"),
        ("Text", "Hello\nworld"),
        ("Message", "Insert tape 2 (5 s)"),
        ("Archive info", "Some Game - Pub Co (1984)"),
        (
            "Hardware",
            "ZX Spectrum 48K/Plus: runs; ZX Spectrum 128K: does not run",
        ),
        ("Custom info", "POKEs (3 bytes)"),
        ("Select", "Part 1 (block 7) | Part 2 (block 8)"),
        ("Deprecated", "C64 ROM data (ignored)"),
        ("Deprecated", "C64 turbo data (ignored)"),
        ("Deprecated", "Emulation info (ignored)"),
        ("Deprecated", "Snapshot .Z80, 3 bytes (ignored)"),
        ("Unknown", "Block ID 0x4B, 2 bytes (ignored)"),
        ("Group end", ""),
        ("Pure tone", "1 x 1000 T"),
    ];
    let expect: Vec<(String, String)> = expect
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    assert_eq!(rows, expect);
    let a = tape.archive_info();
    assert_eq!(a.title.as_deref(), Some("Some Game"));
    assert_eq!(a.publisher.as_deref(), Some("Pub Co"));
    assert_eq!(a.authors.as_deref(), Some("A. Author"));
    assert_eq!(a.year.as_deref(), Some("1984"));
    assert_eq!(a.comments.as_deref(), Some("Note"));
    assert_eq!(a.other, vec![("Info 0x20".to_string(), "odd".to_string())]);
    assert_eq!(a.fields()[0], ("Title", "Some Game"));
    assert_eq!(tape.hardware().len(), 2);
    assert_eq!(tape.hardware()[1].info, 3);
    let mut p = zx_tape::TapePlayer::new(tape, HZ48);
    assert_eq!(widths(&edges(&mut p, u64::MAX)), vec![1000, 3500]);
}

#[test]
fn truncated_and_bad_images_are_errors() {
    let mut img = tzx(&[b10(1000, &header(0, "X", 1, 0, 0))]);
    img.truncate(img.len() - 3);
    let e = Tape::from_bytes(&img, "x.tzx").unwrap_err();
    assert!(e.0.contains("truncated"), "{e}");
    // Another major version is read when the blocks parse (see
    // `other_major_versions_are_read_with_a_note`), and named when not.
    let mut v2 = tzx(&[vec![0x99, 1, 2, 3]]);
    v2[8] = 2;
    let e = Tape::from_bytes(&v2, "x.tzx").unwrap_err();
    assert!(e.0.contains("version 2.20"), "{e}");
    let empty = Tape::from_bytes(&tzx(&[]), "x.tzx").unwrap();
    assert!(empty.blocks().is_empty());
    let mut p = zx_tape::TapePlayer::new(empty, HZ48);
    assert!(p.at_end());
    p.play();
    assert!(!p.is_playing());
}

#[test]
fn malformed_info_bodies_only_spoil_the_description() {
    // Archive info claiming 3 entries but holding 1; select with a short body.
    let ai = vec![0x32, 7, 0, 3, 0x00, 4, b'G', b'a', b'm', b'e'];
    let sel = vec![0x28, 2, 0, 5, 1];
    let tape = Tape::from_bytes(&tzx(&[ai, sel, b12(100, 1)]), "x.tzx").unwrap();
    assert_eq!(tape.blocks()[0].description, "Game");
    assert_eq!(tape.archive_info().title.as_deref(), Some("Game"));
    assert_eq!(tape.blocks()[1].description, "(malformed)");
    assert_eq!(tape.blocks()[2].kind, "Pure tone");
}

/// Files with major version 10 (H.A.T.E., Legend of Avalon, Murder!,
/// Paranoid Pete) or a $00 end-of-text byte and "x1" as the version
/// (Apocalyptic Asteroid Bombardment Death 2, Len's Chuntey Challenge) were
/// refused although their blocks are sound (docs/compat/SWEEP.md, bug 4).
/// They are read as 1.x, with a note for the log; a clean file has none.
#[test]
fn other_major_versions_are_read_with_a_note() {
    let blocks = [b10(1000, &header(0, "X", 1, 0, 0)), b10(1000, &rom_block(0xFF, &[7]))];
    let clean = Tape::from_bytes(&tzx(&blocks), "x.tzx").unwrap();
    assert!(clean.notes().is_empty());
    let mut v10 = tzx(&blocks);
    v10[8] = 10;
    v10[9] = 1;
    let mut x1 = tzx(&blocks);
    x1[7..10].copy_from_slice(b"\0x1");
    for (img, says) in [(v10, "version 10.1"), (x1, "version 120.49, signature byte 7 is $00")] {
        let t = Tape::from_bytes(&img, "x.tzx").unwrap();
        assert_eq!(t.format, TapeFormat::Tzx);
        assert_eq!(t.blocks().len(), 2);
        assert_eq!(t.block_data(1), Some(&rom_block(0xFF, &[7])[..]));
        assert_eq!(t.notes().len(), 1, "{:?}", t.notes());
        assert!(t.notes()[0].contains(says), "{:?}", t.notes());
        // The signal is the clean file's.
        let mut a = zx_tape::TapePlayer::new(clean.clone(), HZ48);
        let mut b = zx_tape::TapePlayer::new(t, HZ48);
        assert_eq!(edges(&mut a, u64::MAX), edges(&mut b, u64::MAX));
    }
}
