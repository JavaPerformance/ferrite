//! standard_block() / skip_block(): what a ROM LD-BYTES trap sees.

mod common;
use common::*;
use zx_tape::{TapWriter, Tape, TapePlayer};

#[test]
fn tap_blocks_one_by_one() {
    let blocks = [
        header(0, "A", 3, 10, 3),
        rom_block(0xFF, &[1, 2, 3]),
        rom_block(0xFF, &noise(100, 4)),
    ];
    let mut p = player(&tap(&blocks), "a.tap", HZ48);
    for (i, b) in blocks.iter().enumerate() {
        assert_eq!(p.current_block(), i);
        assert_eq!(p.standard_block(), Some(&b[..]));
        p.skip_block();
    }
    assert_eq!(p.standard_block(), None);
    assert!(p.at_end());
    assert_eq!(p.current_block(), 3);
    assert!(!p.take_stop_event(), "skipping is not a stop by the tape");
}

#[test]
fn only_at_a_block_start() {
    let blocks = [header(0, "A", 3, 10, 3), rom_block(0xFF, &[1, 2, 3])];
    let mut p = player(&tap(&blocks), "a.tap", HZ48);
    p.play();
    assert_eq!(
        p.standard_block(),
        Some(&blocks[0][..]),
        "nothing played yet"
    );
    // In the pilot tone the ROM still finds the block while more than its
    // 1 s wait and 256 leader cycles are left (5.2 million T here).
    p.advance(1);
    assert_eq!(p.standard_block(), Some(&blocks[0][..]), "pilot started");
    p.advance(2168 * (8063 - 2400));
    assert_eq!(p.standard_block(), Some(&blocks[0][..]), "2400 pilot pulses left");
    p.advance(2168 * 2);
    assert_eq!(p.standard_block(), None, "2398 pilot pulses left: too few for the ROM");
    p.advance(2168 * 2397);
    assert_eq!(p.standard_block(), None, "in the sync");
    let first: u64 = rom_pulses(
        Turbo {
            pilot_count: 8063,
            ..ROM
        },
        &blocks[0],
    )
    .iter()
    .sum();
    p.advance((first - 1 - 2168 * 8062 + 100) as u32);
    assert_eq!(p.current_block(), 0);
    assert_eq!(
        p.standard_block(),
        Some(&blocks[1][..]),
        "in the pause before block 1"
    );
    // Skipping from the pause skips block 1, not the rest of block 0.
    p.skip_block();
    assert!(p.at_end() && !p.is_playing());
    assert!(p.take_stop_event(), "playing on to the end is a stop");
}

#[test]
fn skip_while_playing_continues_with_next_block() {
    let blocks = [header(0, "A", 3, 10, 3), rom_block(0xFF, &[1, 2, 3])];
    let mut p = player(&tap(&blocks), "a.tap", HZ48);
    p.play();
    p.advance(50_000);
    p.skip_block();
    assert!(p.is_playing());
    assert_eq!(p.current_block(), 1);
    assert!(!p.level());
    let e = edges(&mut p, u64::MAX);
    let d = decode(&widths(&e), ROM_T, 0.02);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].bytes, blocks[1]);
    assert_eq!(d[0].pilot_pulses, 3223);
}

#[test]
fn tzx_turbo_tolerance_and_silence_between() {
    let h = header(3, "code", 4, 32768, 0);
    let rom_like = rom_block(0xFF, &[9, 8, 7, 6]);
    let near_rom = Turbo {
        pilot: 2300,
        sync1: 600,
        sync2: 800,
        zero: 900,
        one: 1650,
        pilot_count: 1000,
        used: 8,
        pause: 0,
    };
    let fast = Turbo {
        pilot: 2168,
        sync1: 667,
        sync2: 735,
        zero: 600,
        one: 1200,
        pilot_count: 3223,
        used: 8,
        pause: 0,
    };
    let partial = Turbo { used: 7, ..ROM };
    let last = rom_block(0xFF, &[5]);
    let img = tzx(&[
        b30("loader"),
        b10(1000, &h),
        b20(2000),
        b11(near_rom, &rom_like),
        b11(fast, &rom_like),
        b11(partial, &rom_like),
        b21("group"),
        b10(0, &last),
        b22(),
    ]);
    let tape = Tape::from_bytes(&img, "t.tzx").unwrap();
    assert!(tape.is_rom_loadable(1) && tape.is_rom_loadable(3) && tape.is_rom_loadable(7));
    assert!(!tape.is_rom_loadable(4) && !tape.is_rom_loadable(5) && !tape.is_rom_loadable(0));
    assert!(tape.blocks()[4].description.contains("bits 600/1200"));
    let mut p = TapePlayer::new(tape, HZ48);
    assert_eq!(p.standard_block(), Some(&h[..]), "through the text block");
    p.skip_block();
    assert_eq!(p.current_block(), 2);
    assert_eq!(
        p.standard_block(),
        Some(&rom_like[..]),
        "through the pause block"
    );
    p.skip_block();
    assert_eq!(p.current_block(), 4);
    assert_eq!(p.standard_block(), None, "turbo timings");
    p.skip_block();
    assert_eq!(p.standard_block(), None, "7 bits in the last byte");
    p.skip_block();
    assert_eq!(p.current_block(), 6);
    assert_eq!(
        p.standard_block(),
        Some(&last[..]),
        "through the group start"
    );
    p.skip_block();
    assert_eq!(p.standard_block(), None);
    assert_eq!(p.current_block(), 8);
    assert!(!p.at_end(), "the group end is still ahead");
}

#[test]
fn not_through_signal() {
    // A pure tone before the data block is signal, not silence.
    let b = rom_block(0xFF, &[1]);
    let mut p = player(&tzx(&[b12(2168, 100), b10(1000, &b)]), "t.tzx", HZ48);
    assert_eq!(p.standard_block(), None);
    p.skip_block();
    assert_eq!(p.standard_block(), Some(&b[..]));
}

#[test]
fn pzx_rom_blocks_are_trap_loadable() {
    let h = header(0, "PZX", 2, 1, 2);
    let d = rom_block(0xFF, &[0x55, 0xAA]);
    let unit = |b: &[u8]| {
        [
            pzx_puls(&[
                (if b[0] < 128 { 8063 } else { 3223 }, 2168),
                (1, 667),
                (1, 735),
            ]),
            pzx_data(true, b.len() as u32 * 8, 945, &[855, 855], &[1710, 1710], b),
            pzx_paus(3_500_000, false),
        ]
        .concat()
    };
    let img = [
        pzx_header("Test", &[]),
        unit(&h),
        pzx_brws("data"),
        unit(&d),
    ]
    .concat();
    let mut p = player(&img, "t.pzx", HZ48);
    assert_eq!(p.standard_block(), Some(&h[..]));
    p.skip_block();
    assert_eq!(p.current_block(), 4, "PULS + DATA + PAUS skipped");
    assert_eq!(p.standard_block(), Some(&d[..]));
    p.skip_block();
    assert!(p.at_end());
}

#[test]
fn tap_writer_round_trip() {
    let blocks = [
        header(3, "saved", 5, 30000, 0),
        rom_block(0xFF, &[1, 2, 3, 4, 5]),
    ];
    let mut w = TapWriter::new();
    assert!(w.is_empty());
    for b in &blocks {
        w.add_block(b);
    }
    let tape = Tape::from_bytes(w.as_bytes(), "saved.tap").unwrap();
    assert_eq!(tape.blocks()[0].description, "Bytes: \"saved\" 30000,5");
    assert_eq!(tape.blocks()[1].description, "Data 7 bytes");
    let mut p = TapePlayer::new(tape, HZ128);
    for b in &blocks {
        assert_eq!(p.standard_block(), Some(&b[..]));
        p.skip_block();
    }
}
