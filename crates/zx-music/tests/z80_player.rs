//! The Z80 player on the emulated 128K against the Rust player: every AY
//! register write of every frame must be identical. Also measures the
//! player's size and T-states per call.
mod common;

use common::*;
use zx_music::z80player::PlayerConfig;
use zx_music::*;

#[test]
fn random_songs_match_rust_player() {
    let mut worst = 0;
    for seed in 1..=15u64 {
        let table = (seed % 4) as u8;
        let version = [3, 4, 5, 6, 7][(seed % 5) as usize];
        let song = random_song(seed, table, version);
        let module = to_pt3(&song).unwrap();
        let run = run_z80_player(&module, 600, true, None);
        compare_with_rust(&module, &run, true);
        let max = *run.tstates.iter().max().unwrap();
        worst = worst.max(max);
        eprintln!("seed {seed} (table {table}, 3.{version}): {} bytes, max {max} T", module.len());
    }
    eprintln!("random songs: worst {worst} T per play call");
}

#[test]
fn demo_song_matches_and_typical_cost() {
    let module = to_pt3(&demo_song()).unwrap();
    let frames = demo_song().duration_frames() as usize * 2 + 20;
    let run = run_z80_player(&module, frames, true, None);
    compare_with_rust(&module, &run, true);
    let max = *run.tstates.iter().max().unwrap();
    let avg = run.tstates.iter().map(|&t| t as u64).sum::<u64>() / run.tstates.len() as u64;
    let min = *run.tstates.iter().min().unwrap();
    eprintln!(
        "demo song: {frames} frames, play call min {min} / average {avg} / max {max} T; init {} T; player {} bytes",
        run.init_tstates, run.code_size
    );
}

#[test]
fn stopping_at_the_end() {
    let module = to_pt3(&demo_song()).unwrap();
    let len = demo_song().duration_frames() as usize;
    let run = run_z80_player(&module, len + 30, false, None);
    compare_with_rust(&module, &run, false);
    let setup = run.machine.peek(run.machine_symbol_setup);
    assert_eq!(setup, 0x81, "pt3_setup: no-loop bit kept, end flag set");
}

/// Every row of every channel busy with the most expensive commands, one
/// frame per row: the practical worst case.
fn stress_song(version: u8) -> Song {
    let mut s = random_song(99, 2, version);
    s.speed = 1;
    let mut r = Rng(12345);
    for p in &mut s.patterns {
        for (i, row) in p.rows.iter_mut().enumerate() {
            row.noise = Some((i % 32) as u8);
            row.envelope_period = 0x100 + i as u16;
            for (c, cell) in row.cells.iter_mut().enumerate() {
                *cell = Cell {
                    note: Note::On(r.below(96) as u8),
                    sample: Some(1 + ((i + c) % 3) as u8),
                    ornament: Some(1 + ((i + c) % 2) as u8),
                    envelope: Some(if (i + c) % 2 == 0 { EnvelopeCmd::ShapeOnly(10) } else { EnvelopeCmd::Shape(8) }),
                    volume: Some(1 + ((i + c) % 15) as u8),
                    effect: Some(Effect::Portamento { delay: 1, step: 7 }),
                };
            }
        }
    }
    s
}

#[test]
fn worst_case_timing() {
    let mut report = Vec::new();
    for version in [5, 6, 7] {
        let module = to_pt3(&stress_song(version)).unwrap();
        let run = run_z80_player(&module, 700, true, None);
        compare_with_rust(&module, &run, true);
        let max = *run.tstates.iter().max().unwrap();
        report.push(max);
        assert!(max < 15_000, "worst case {max} T");
    }
    eprintln!("stress songs (every channel: note, sample, ornament, envelope, volume, portamento, noise; speed 1): max {report:?} T");
}

#[test]
fn all_tables_and_sizes() {
    // The generic player (all seven note tables) on modules of every table
    // and version.
    let mut sizes = Vec::new();
    for (table, version) in [(0, 3), (0, 6), (1, 4), (2, 3), (2, 7), (3, 3), (3, 5)] {
        let song = random_song(40 + table as u64 * 10 + version as u64, table, version);
        let module = to_pt3(&song).unwrap();
        let run = run_z80_player(&module, 250, true, Some(PlayerConfig::default()));
        compare_with_rust(&module, &run, true);
        let one = run_z80_player(&module, 1, true, None);
        sizes.push((table, version, run.code_size, one.code_size));
    }
    let all = sizes[0].2;
    let single = sizes[0].3;
    assert!(sizes.iter().all(|s| s.2 == all && s.3 == single));
    eprintln!(
        "player size: {all} bytes with all 7 note tables, {single} with one; plus {} bytes of variables",
        zx_music::z80player::VARS_SIZE
    );
}

#[test]
fn note_table_fallback() {
    // A player built for table 2 plays a table-0 module with table 2.
    let song = random_song(77, 0, 6);
    let module = to_pt3(&song).unwrap();
    let cfg = PlayerConfig { tables: vec![tables::ToneTableVariant::AsmPsc], ..PlayerConfig::default() };
    let run = run_z80_player(&module, 100, true, Some(cfg));
    let mut patched = module.clone();
    patched[99] = 2;
    compare_with_rust(&patched, &run, true);
}

#[test]
fn relocated_module_and_variables() {
    // Module at an odd address, variables in their own area.
    let module = to_pt3(&random_song(8, 1, 6)).unwrap();
    let cfg = PlayerConfig { vars: Some(0xE003), ..PlayerConfig::for_modules(&[&module]) };
    let run = run_z80_player_at(&module, 300, true, Some(cfg), 0x9123);
    compare_with_rust(&module, &run, true);
}
