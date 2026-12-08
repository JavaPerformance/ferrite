//! Real tape files from the workspace (read-only). Each one is parsed,
//! listed, played through the edge stream and decoded with the reference
//! decoder; the decoded bytes must equal the stored bytes, with valid
//! checksums. Skipped (with a note) when a file is not present.

mod common;
use common::*;
use zx_tape::{Tape, TapeFormat, TapePlayer};

const FILES: &[&str] = &[
    "/root/thingy/spectrum/examples/hello.tap",
    "/root/thingy/spectrum/games/lighthouse-of-doom/lihouse.tap",
    "/root/thingy/spectrum/games/wonky-one-key/wonky_latest.tap",
    "/root/thingy/spectrum/games/horace-goes-to-the-tower/horace.tzx",
];

fn load(path: &str) -> Option<Tape> {
    match std::fs::read(path) {
        Ok(data) => Some(Tape::from_bytes(&data, path).unwrap_or_else(|e| panic!("{path}: {e}"))),
        Err(e) => {
            eprintln!("skipping {path}: {e}");
            None
        }
    }
}

#[test]
fn real_files_decode_through_the_edge_stream() {
    for path in FILES {
        let Some(tape) = load(path) else { continue };
        let expected_format = if path.ends_with(".tzx") {
            TapeFormat::Tzx
        } else {
            TapeFormat::Tap
        };
        assert_eq!(tape.format, expected_format, "{path}");
        assert!(!tape.blocks().is_empty());
        println!("{path}:");
        let mut stored = Vec::new();
        for (i, b) in tape.blocks().iter().enumerate() {
            println!("  {i:2} {:<10} {}", b.kind, b.description);
            assert_eq!(b.kind, "Standard", "{path}: block {i}");
            assert!(!b.description.contains("bad checksum"), "{path}: block {i}");
            let data = tape.block_data(i).unwrap().to_vec();
            assert_eq!(checksum(&data), 0, "{path}: block {i} checksum");
            assert!(tape.is_rom_loadable(i));
            stored.push(data);
        }
        for hz in [HZ48, HZ128] {
            let mut p = TapePlayer::new(tape.clone(), hz);
            let e = edges(&mut p, u64::MAX);
            assert!(p.at_end());
            let w = widths(&e);
            // Exact pulse widths at 3.5 MHz; the clock ratio at 128K (each
            // edge rounded down to a whole T-state).
            let tol = if hz == HZ48 { 0.0 } else { 1.5 / 667.0 };
            let d = decode(&w, ROM_T.scaled(hz / HZ48), tol);
            let got: Vec<Vec<u8>> = d.iter().map(|x| x.bytes.clone()).collect();
            assert_eq!(got, stored, "{path} at {hz} Hz");
            for (i, x) in d.iter().enumerate() {
                let full = if stored[i][0] < 128 { 8063 } else { 3223 };
                // After a pause the first pilot pulse merges with the silence.
                let expect = if i == 0 { full } else { full - 1 };
                assert_eq!(x.pilot_pulses, expect, "{path}: block {i} pilot");
            }
        }
        // The trap path delivers the same bytes.
        let mut p = TapePlayer::new(tape, HZ48);
        for (i, b) in stored.iter().enumerate() {
            assert_eq!(p.standard_block(), Some(&b[..]), "{path}: trap block {i}");
            p.skip_block();
        }
        assert!(p.at_end());
    }
}

#[test]
fn real_file_descriptions() {
    if let Some(t) = load(FILES[0]) {
        assert_eq!(t.blocks()[0].description, "Program: \"hello\" LINE 10");
        assert_eq!(t.blocks()[1].description, "Data 565 bytes");
    }
    if let Some(t) = load(FILES[3]) {
        assert!(
            t.blocks()[0].description.starts_with("Program: "),
            "{:?}",
            t.blocks()[0]
        );
        assert_eq!(t.blocks().len(), 6);
        assert!(t.archive_info().is_empty());
    }
}
