//! U6.1, the music studio's core: songs on emulated machines through the
//! real Z80 player, the meters, mute / solo, the tuning table, PT3 round
//! trips and MIDI import. Every song here is written for these tests.

mod common;

use zx::StereoMode;
use zx_music::analysis::{mono, peak_hz, spectrum};
use zx_music::midi::{MidiImportOptions, import_midi, write_midi};
use zx_music::studio::{Mute, RunOptions, Target, render_mix, run_song, run_turbosound};
use zx_music::tables::ToneTableVariant;
use zx_music::tuning::{AyClock, table_tuning};
use zx_music::*;

/// A short original tune: a held A-4 on channel A (for pitch checks),
/// an arpeggiated figure on B, a bass line on C.
fn test_tune() -> Song {
    let text = "\
[song]
title = U6.1 test tune
author = Ferrite tests
tone_table = 2
speed = 4
order = 0
loop = 0

[sample 1]
loop = 0
Tne +0000_ +00_ F_

[sample 2]
loop = 3
Tne +0000_ +00_ D_
Tne +0000_ +00_ B_
Tne +0000_ +00_ 9_
Tne +0000_ +00_ 8_

[ornament 1]
loop = 0
offsets = 0 4 7

[pattern 0]
";
    let mut s = text.to_string();
    let bass = ["A-2", "A-2", "F-2", "F-2", "C-3", "C-3", "G-2", "G-2"];
    for r in 0..32 {
        let a = if r == 0 { "A-4 1..F" } else { "--- ...." };
        let b = if r % 4 == 0 { "E-5 2.1C" } else { "--- ...." };
        let c = if r % 4 == 0 { format!("{} 2..F", bass[r / 4]) } else { "--- ....".into() };
        s.push_str(&format!("....|..|{a} ....|{b} ....|{c} ....\n"));
    }
    text::from_text(&s).expect("the test tune parses")
}

/// The test tune with only channel `c` playing.
fn only(song: &Song, c: usize) -> Song {
    let mut s = song.clone();
    for p in &mut s.patterns {
        for r in &mut p.rows {
            for (k, cell) in r.cells.iter_mut().enumerate() {
                if k != c {
                    *cell = Cell::default();
                }
            }
        }
    }
    s
}

fn opts(frames: usize) -> RunOptions {
    RunOptions { frames, ..RunOptions::default() }
}

/// WAV export is the machine's own audio: the register writes the
/// machine made, played again through its AY and synthesis, give the
/// machine's samples exactly; the WAV holds those samples.
#[test]
fn wav_export_equals_the_machines_audio() {
    let song = test_tune();
    for target in [Target::Ay128k, Target::Ay48k, Target::Pentagon] {
        let run = run_song(&song, target, &opts(120)).unwrap();
        assert_eq!(run.tstates.len(), 120);
        let again = render_mix(&run, Mute::NONE, run.stereo);
        assert_eq!(again.len(), run.audio.len(), "{target:?}");
        let diff = again.iter().zip(&run.audio).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(diff == 0.0, "{target:?}: largest difference {diff}");
        let (peak, _) = render::levels(&run.audio);
        assert!(peak > 0.05, "{target:?} is silent");
        // The WAV: 16-bit PCM of exactly these samples.
        let wav = render::wav(&run.audio, 2, run.sample_rate);
        assert_eq!(wav.len(), 44 + run.audio.len() * 2);
        for (i, &s) in run.audio.iter().enumerate().step_by(97) {
            let v = i16::from_le_bytes([wav[44 + 2 * i], wav[45 + 2 * i]]);
            assert_eq!(v, (s.clamp(-1.0, 1.0) * 32767.0).round() as i16);
        }
    }
}

/// The meter's T-states per frame are those of the breakpoint harness the
/// player's own tests use (an independent measurement), frame by frame,
/// and the register writes are the Rust reference player's.
#[test]
fn tstates_per_frame_match_the_player_harness() {
    let song = demo_song();
    let module = to_pt3(&song).unwrap();
    let frames = 400;
    let run = run_song(&song, Target::Ay128k, &opts(frames)).unwrap();
    let reference = common::run_z80_player(&module, frames, true, None);
    assert_eq!(run.tstates, reference.tstates);
    assert_eq!(run.init_frames, 1);
    for (i, f) in run.writes[1..].iter().enumerate() {
        let w: Vec<(u8, u8)> = f.iter().map(|w| (w.reg, w.value)).collect();
        assert_eq!(w, reference.frames[i], "frame {i}");
    }
    let (min, avg, max) = run.cost();
    eprintln!(
        "demo song, 128K: pt3_play min {min} / avg {avg} / max {max} T; init {} T; player {} + {} bytes; module {} (ZX0 {}); {}",
        run.init_tstates,
        run.player_bytes,
        run.vars_bytes,
        run.song_bytes,
        run.song_zx0_bytes,
        run.bank()
    );
    // zx-music's README and the Kit's README document this player's cost
    // (pt3_play, demo song: min 3549, max 9329 T over a whole pass).
    assert!(min >= 3000 && max <= 10_000, "{min}..{max}");
    assert_eq!(run.song_bytes, module.len());
    assert!(run.song_zx0_bytes < run.song_bytes);
}

/// The same song on each machine: cost, sizes, and pitch by the clock.
#[test]
fn each_machine_plays_at_its_clock() {
    let lead = only(&test_tune(), 0);
    let mut hz = Vec::new();
    for target in [Target::Ay128k, Target::Ay48k, Target::Pentagon] {
        let run = run_song(&lead, target, &opts(100)).unwrap();
        let m = mono(&run.audio);
        let f = peak_hz(&spectrum(&m, m.len() / 2, 16384), run.sample_rate, 300.0, 600.0);
        let (min, avg, max) = run.cost();
        eprintln!("{target:?}: A-4 at {f:.1} Hz; pt3_play {min}/{avg}/{max} T; {}", run.bank());
        hz.push(f);
    }
    // A-4 is period 249 in the ASM table: 1773450/16/249 = 445.1 Hz on the
    // 128K, 1750000/16/249 = 439.3 Hz on the Pentagon and the 48K's AY.
    assert!((hz[0] - 445.1).abs() < 1.0, "{hz:?}");
    assert!((hz[1] - 439.3).abs() < 1.0, "{hz:?}");
    assert!((hz[2] - 439.3).abs() < 1.0, "{hz:?}");
}

/// Mute and solo silence exactly the channels they name.
#[test]
fn mute_and_solo_silence_the_right_channels() {
    let song = only(&test_tune(), 1);
    let run = run_song(&song, Target::Ay128k, &opts(80)).unwrap();
    let loud = |m: Mute| render::levels(&render_mix(&run, m, StereoMode::Abc)).0;
    assert!(loud(Mute::NONE) > 0.01);
    assert_eq!(loud(Mute(0b010)), 0.0, "B muted: silence");
    assert_eq!(loud(Mute::solo(0)), 0.0, "A solo: silence");
    assert_eq!(loud(Mute::solo(2)), 0.0, "C solo: silence");
    assert!(loud(Mute::solo(1)) > 0.01, "B solo: sound");
    let all = render_mix(&run, Mute::NONE, StereoMode::Abc);
    assert_eq!(render_mix(&run, Mute(0b101), StereoMode::Abc), all, "A and C muted change nothing");
    // Switches: a solo wins over mutes.
    assert_eq!(Mute::from_switches(&[false, true, false], &[false, false, false]), Mute(0b010));
    assert_eq!(Mute::from_switches(&[false, true, false], &[false, true, false]), Mute(0b101));
    // Stereo: ABC puts B in the centre, ACB on the right.
    let lr = |s: &[f32]| {
        let l: f32 = s.iter().step_by(2).map(|v| v.abs()).sum();
        let r: f32 = s.iter().skip(1).step_by(2).map(|v| v.abs()).sum();
        (l, r)
    };
    let (l, r) = lr(&all);
    assert!((l - r).abs() / (l + r) < 0.01, "ABC: B centred ({l} / {r})");
    let (l, r) = lr(&render_mix(&run, Mute::NONE, StereoMode::Acb));
    assert!(r > 1.5 * l, "ACB: B right ({l} / {r})");
}

/// TurboSound: two AYs, six voices; the second AY's channels mute apart.
#[test]
fn turbosound_plays_six_voices() {
    let a = test_tune();
    let mut b = only(&test_tune(), 0);
    // AY 2: the lead an octave up on its channel C.
    for p in &mut b.patterns {
        for r in &mut p.rows {
            let c = r.cells[0];
            r.cells[0] = Cell::default();
            r.cells[2] = Cell { note: if let Note::On(n) = c.note { Note::On(n + 12) } else { c.note }, ..c };
        }
    }
    let run = run_turbosound(&a, &b, &opts(80)).unwrap();
    assert!(run.writes.iter().flatten().any(|w| w.chip == 1));
    assert!(run.regs2.iter().any(|r| r[10] & 15 > 0), "AY 2's channel C sounds");
    let only_ay2_c = render_mix(&run, Mute::solo(5), StereoMode::Abc);
    let m = mono(&only_ay2_c);
    let f = peak_hz(&spectrum(&m, m.len() / 2, 16384), run.sample_rate, 600.0, 1200.0);
    // A-5 is period 124: 1773450 / 16 / 124 = 893.9 Hz.
    assert!((f - 893.9).abs() < 2.0, "AY 2 C plays A-5: {f}");
    assert_eq!(render::levels(&render_mix(&run, Mute(0b111111), StereoMode::Abc)).0, 0.0);
    let one = run_song(&a, Target::Ay128k, &opts(80)).unwrap();
    eprintln!("TurboSound: {:?} T per frame (one AY: {:?})", run.cost(), one.cost());
    assert!(run.cost().2 > one.cost().2);
    // Folded to one AY: AY 1's C plays the bass all along, so AY 2's
    // lead is lost, and the report says so.
    let (_, rep) = turbosound::fold(&a, &b);
    assert_eq!((rep.moved, rep.lost), (0, 1), "{rep:?}");
    assert!(rep.warnings.iter().any(|w| w.contains("lost")));
    // With AY 1's C free (the lead alone), it moves there.
    let (folded, rep) = turbosound::fold(&only(&a, 0), &b);
    assert_eq!((rep.moved, rep.lost), (1, 0), "{rep:?}");
    assert_eq!(folded.patterns[0].rows[0].cells[2].note, Note::On(57));
    assert!(folded.validate().is_empty());
}

/// The 48K beeper version runs on the 48K and makes sound.
#[test]
fn beeper_version_plays() {
    let run = run_song(&demo_song(), Target::Beeper48k, &opts(60)).unwrap();
    assert!(render::levels(&run.audio).0 > 0.05);
    assert!(run.song_bytes > 0 && run.song_zx0_bytes > 0);
    eprintln!("beeper: song {} bytes (ZX0 {}), engine {} bytes", run.song_bytes, run.song_zx0_bytes, run.player_bytes);
}

/// The tuning table's cents, against the formula, on every clock.
#[test]
fn tuning_cents_follow_the_formula() {
    for clock in [AyClock::Spectrum128k, AyClock::Pentagon, AyClock::Ay48k(1_750_000.0), AyClock::Ay48k(2_000_000.0)] {
        for table in ToneTableVariant::ALL {
            let t = table_tuning(table, clock.hz());
            for (n, nt) in t.iter().enumerate() {
                // MIDI note n + 24; A4 = MIDI 69 = 440 Hz.
                let ideal = 440.0 * 2f64.powf((n as f64 + 24.0 - 69.0) / 12.0);
                let played = clock.hz() / 16.0 / table.periods()[n] as f64;
                let want = 1200.0 * (played / ideal).ln() / 2f64.ln();
                assert!((nt.cents - want).abs() < 1e-9, "{clock:?} {table:?} note {n}");
            }
        }
        let asm = table_tuning(ToneTableVariant::AsmPsc, clock.hz());
        let (lo, hi) = zx_music::tuning::error_range(&asm, 0, 95);
        eprintln!("{}: ASM table error {lo:+.1} .. {hi:+.1} cents", clock.name());
    }
}

/// PT3 round trip, byte-exact: a module read back and written again is the
/// same bytes (the tests' tune, the demo song, and random songs).
#[test]
fn pt3_round_trip_is_byte_exact() {
    let mut songs = vec![test_tune(), demo_song()];
    songs.extend((0..6).map(|s| common::random_song(600 + s, (s % 4) as u8, 6)));
    for song in songs {
        let m = to_pt3(&song).unwrap();
        let (back, _) = from_pt3(&m).unwrap();
        assert_eq!(to_pt3(&back).unwrap(), m, "{}", song.title);
    }
}

/// MIDI import: a file written here gives known notes; a four-note chord
/// loses one note, and says so.
#[test]
fn midi_import_gives_known_notes() {
    // 96 ticks a quarter, 125 BPM (480 000 us): 4 rows a beat at speed 6.
    let lead = vec![(0, 96, 72, 100), (96, 96, 76, 100), (192, 192, 79, 64)];
    let bass = vec![(0, 384, 48, 127)];
    let chord = vec![(384, 96, 60, 90), (384, 96, 64, 90), (384, 96, 67, 90), (384, 96, 71, 90)];
    let file = write_midi(96, 480_000, &[("Lead", 0, lead), ("Bass", 1, bass), ("Chord", 2, chord)]);
    let imp = import_midi(&file, &MidiImportOptions::default()).unwrap();
    assert_eq!(imp.file.notes.len(), 8);
    assert_eq!(imp.song.speed, 6);
    let p = &imp.song.patterns[0];
    let n = |r: usize, c: usize| p.rows[r].cells[c].note;
    // Lead on A: C-5 (MIDI 72 = note 48), E-5, G-5; bass on B: C-3.
    assert_eq!(n(0, 0), Note::On(48));
    assert_eq!(n(4, 0), Note::On(52));
    assert_eq!(n(8, 0), Note::On(55));
    assert_eq!(n(0, 1), Note::On(24));
    // The chord's part has channel C as its home: its top note goes there,
    // the next ones to the free A and B.
    assert_eq!(n(16, 2), Note::On(47));
    assert_eq!(n(16, 0), Note::On(43));
    assert_eq!(n(16, 1), Note::On(40));
    assert_eq!(n(20, 0), Note::Off);
    assert_eq!(p.rows[8].cells[0].volume, Some(8), "velocity 64 -> volume 8");
    assert_eq!(imp.lost, 1);
    let lost = imp.placed.iter().find(|p| p.chan.is_none()).unwrap();
    assert_eq!((lost.note, lost.row), (36, 16), "the chord's lowest note is lost");
    assert!(imp.warnings.iter().any(|w| w.contains("1 notes lost")), "{:?}", imp.warnings);
    assert!(imp.song.validate().is_empty());
    assert!(to_pt3(&imp.song).is_ok());
}

