//! The song model and PT3 files: exact encoding, round trips, the text
//! format, tolerant import of odd and real modules.
mod common;

use common::*;
use zx_music::*;

fn frames(module: &[u8], n: usize) -> Vec<AyFrame> {
    Pt3Player::new(module).frames(n)
}

fn stream(module: &[u8], pattern: usize, ch: usize, len: usize) -> Vec<u8> {
    let table = u16::from_le_bytes([module[103], module[104]]) as usize + 6 * pattern + 2 * ch;
    let at = u16::from_le_bytes([module[table], module[table + 1]]) as usize;
    module[at..at + len].to_vec()
}

fn assert_same_frames(a: &[AyFrame], b: &[AyFrame], what: &str) {
    assert_eq!(a.len(), b.len());
    if let Some(i) = a.iter().zip(b).position(|(x, y)| x != y) {
        panic!("{what}: frame {i} differs:\n  {:?}\n  {:?}", a[i].regs, b[i].regs);
    }
}

fn small_song() -> Song {
    let mut s = Song { title: "Golden".into(), author: "Tests".into(), speed: 4, ..Song::default() };
    s.samples[1] = Some(Sample::constant(SampleTick::tone(15)));
    s.samples[2] = Some(Sample { loop_start: 1, ticks: vec![SampleTick::silent(), SampleTick { envelope_on: true, ..SampleTick::tone(12) }] });
    s.ornaments[1] = Some(Ornament::arpeggio(&[0, 4, 7]));
    s.ornaments[2] = Some(Ornament::arpeggio(&[0, 12]));
    let mut p = Pattern::new(4);
    p.rows[0].cells[0] = Cell { ornament: Some(1), volume: Some(15), ..Cell::note(36, 1) };
    p.rows[0].noise = Some(5);
    p.rows[1].cells[0].effect = Some(Effect::Glissando { delay: 1, step: 16 });
    p.rows[1].cells[1].note = Note::Off;
    p.rows[2].cells[0] = Cell { envelope: Some(EnvelopeCmd::Shape(8)), sample: Some(2), ..Cell::default() };
    p.rows[2].envelope_period = 0x123;
    p.rows[3].cells[0] = Cell { envelope: Some(EnvelopeCmd::Off), ornament: Some(2), sample: Some(1), ..Cell::default() };
    s.patterns = vec![p];
    s
}

#[test]
fn golden_encoding() {
    let m = to_pt3(&small_song()).unwrap();
    assert_eq!(&m[..30], b"ProTracker 3.6 compilation of ");
    assert_eq!(&m[30..36], b"Golden");
    assert_eq!(&m[62..71], b" by Tests");
    assert_eq!((m[98], m[99], m[100], m[101], m[102]), (b' ', 2, 4, 1, 0));
    assert_eq!(&m[201..203], &[0, 0xFF]);
    assert_eq!(u16::from_le_bytes([m[103], m[104]]), 203);
    #[rustfmt::skip]
    assert_eq!(stream(&m, 0, 0, 20), [
        0xD1, 0x41, 0xCF, 0xB1, 1, 0x50 + 36,   // sample 1, ornament 1, volume 15, 1 row, C-4
        0x01, 0xD0, 1, 16, 0,                   // glissando (params after the note)
        0x18, 0x01, 0x23, 4, 0xD0,              // envelope 8 + period + sample 2
        0xF2, 2, 0xD0,                          // ornament 2 + envelope off + sample 1
        0,
    ]);
    assert_eq!(stream(&m, 0, 1, 8), [0x25, 0xB1, 1, 0xD0, 0xB1, 3, 0xC0, 0]);
    assert_eq!(stream(&m, 0, 2, 4), [0xB1, 4, 0xD0, 0]);
    // Samples 1 and 2 and ornaments 0, 1, 2 follow, in that order.
    let sp = |n: usize| u16::from_le_bytes([m[105 + 2 * n], m[106 + 2 * n]]) as usize;
    assert_eq!(&m[sp(1)..sp(1) + 6], &[0, 1, 0x01, 0x8F, 0, 0]);
    assert_eq!(&m[sp(2)..sp(2) + 10], &[1, 2, 0x01, 0x90, 0, 0, 0x00, 0x8C, 0, 0]);
    let op = |n: usize| u16::from_le_bytes([m[169 + 2 * n], m[170 + 2 * n]]) as usize;
    assert_eq!(&m[op(0)..op(0) + 3], &[0, 1, 0]);
    assert_eq!(&m[op(1)..op(1) + 5], &[0, 3, 0, 4, 7]);
    assert_eq!(m.len(), op(2) + 4);
    assert_eq!(sp(3), 0);
    // Playback of the first rows: C-4 (ASM table 0x1A2) + arpeggio.
    let f = frames(&m, 5);
    assert_eq!(u16::from_le_bytes([f[0].regs[0], f[0].regs[1]]), 0x1A2);
    assert_eq!(u16::from_le_bytes([f[1].regs[0], f[1].regs[1]]), tables::note_period(2, 6, 40));
    assert_eq!(f[0].regs[8], 15);
    assert_eq!(f[0].regs[6], 5);
    // Mixer: A tone on, noise off; B and C are silent channels, which
    // players leave with tone and noise on (at volume 0).
    assert_eq!(f[0].regs[7], 0b00_1000);
}

#[test]
fn round_trip_is_byte_exact() {
    let mut n = 0;
    for seed in 0..60u64 {
        let table = (seed % 4) as u8;
        let version = [3, 4, 5, 6, 7][(seed / 4 % 5) as usize];
        let mut song = random_song(seed, table, version);
        if seed % 7 == 0 {
            song.vortex_header = true;
            song.version = 6;
        }
        let bytes = to_pt3(&song).unwrap();
        let (back, warnings) = from_pt3(&bytes).unwrap();
        assert!(warnings.is_empty(), "seed {seed}: {warnings:?}");
        assert_eq!(to_pt3(&back).unwrap(), bytes, "seed {seed}: bytes");
        // The model read back is a fixed point.
        assert_eq!(from_pt3(&to_pt3(&back).unwrap()).unwrap().0, back, "seed {seed}");
        assert_eq!((back.title.as_str(), back.tone_table, back.version), (song.title.as_str(), table, song.version));
        assert_eq!((back.order.clone(), back.loop_position, back.patterns.len()), (song.order.clone(), song.loop_position, song.patterns.len()));
        // A sample that is used but not defined is written as one silent tick.
        let silent = Sample { loop_start: 0, ticks: vec![SampleTick::from_bytes([0x01, 0x90, 0, 0])] };
        for (i, (a, b)) in song.samples.iter().zip(&back.samples).enumerate() {
            match (a, b) {
                (Some(a), Some(b)) => assert_eq!(a, b, "seed {seed} sample {i}"),
                (None, Some(b)) => assert_eq!(*b, silent, "seed {seed} sample {i}"),
                (None, None) => {}
                (Some(_), None) => panic!("seed {seed}: sample {i} lost"),
            }
        }
        n += bytes.len();
    }
    eprintln!("60 random songs, {n} bytes of modules");
}

#[test]
fn reading_drops_only_redundant_commands() {
    // A song with redundant fields plays exactly like the version read back.
    for seed in 100..120 {
        let mut song = random_song(seed, 2, 6);
        // Repeat sample / volume on every note: the compiler leaves them out.
        for p in &mut song.patterns {
            for r in &mut p.rows {
                for c in &mut r.cells {
                    if matches!(c.note, Note::On(_)) {
                        c.sample.get_or_insert(1);
                        c.volume.get_or_insert(15);
                    }
                }
            }
        }
        let bytes = to_pt3(&song).unwrap();
        let (back, _) = from_pt3(&bytes).unwrap();
        assert_same_frames(&frames(&bytes, 1500), &frames(&to_pt3(&back).unwrap(), 1500), "redundant");
    }
}

#[test]
fn text_round_trip() {
    for seed in 0..30 {
        let song = random_song(seed, (seed % 4) as u8, 7);
        let t = text::to_text(&song);
        let back = text::from_text(&t).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        assert_eq!(back, song, "seed {seed}");
        assert_eq!(text::to_text(&back), t);
    }
    let demo = demo_song();
    assert_eq!(text::from_text(&text::to_text(&demo)).unwrap(), demo);
    // Long-form effects.
    let mut s = small_song();
    s.patterns[0].rows[1].cells[2].effect = Some(Effect::Glissando { delay: 20, step: -300 });
    s.patterns[0].rows[2].cells[2].effect = Some(Effect::OnOff { on: 20, off: 3 });
    s.patterns[0].rows[3].cells[2].effect = Some(Effect::EnvelopeSlide { delay: 1, step: 1000 });
    let t = text::to_text(&s);
    assert!(t.contains("{gliss 20 -300}") && t.contains("{onoff 20 3}") && t.contains("{envslide 1 1000}"), "{t}");
    assert_eq!(text::from_text(&t).unwrap(), s);
    // Errors carry the line.
    let bad = t.replace("C-4 1.1F", "X-4 1.1F");
    let e = text::from_text(&bad).unwrap_err();
    assert!(e.line > 0 && e.message.contains("bad note"), "{e}");
}

#[test]
fn validation() {
    let mut s = small_song();
    assert!(s.validate().is_empty());
    s.order = vec![0, 3];
    s.patterns[0].rows[0].cells[1].volume = Some(0);
    s.samples[5] = Some(Sample { loop_start: 2, ticks: vec![SampleTick::default()] });
    let e = s.validate();
    assert_eq!(e.len(), 3, "{e:?}");
    assert!(matches!(to_pt3(&s), Err(CompileError::Invalid(_))));
    let mut v = small_song();
    v.vortex_header = true;
    v.version = 7;
    assert!(matches!(to_pt3(&v), Err(CompileError::Unencodable(_))));
    v.version = 6;
    let m = to_pt3(&v).unwrap();
    assert!(m.starts_with(b"Vortex Tracker II 1.0 module: "));
    assert_eq!(module_version(&m), 6);
}

/// A module from raw channel streams (one pattern), sample 1 and
/// ornament 0, for testing what the compiler never writes.
fn raw_module(streams: [&[u8]; 3], header_fix: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    let mut m = to_pt3(&small_song()).unwrap()[..201].to_vec();
    m.extend_from_slice(&[0, 0xFF]);
    let table = m.len();
    m.resize(table + 6, 0);
    for (c, s) in streams.iter().enumerate() {
        let at = m.len();
        m[table + 2 * c] = at as u8;
        m[table + 2 * c + 1] = (at >> 8) as u8;
        m.extend_from_slice(s);
    }
    m[103] = table as u8;
    m[104] = (table >> 8) as u8;
    m[105..201].fill(0);
    let at = m.len();
    m[107] = at as u8;
    m[108] = (at >> 8) as u8;
    m.extend_from_slice(&[0, 1, 0x01, 0x8F, 0, 0]);
    let at = m.len();
    m[169] = at as u8;
    m[170] = (at >> 8) as u8;
    m.extend_from_slice(&[0, 1, 0]);
    header_fix(&mut m);
    m
}

#[test]
fn tolerant_import() {
    // Two effects in one channel row (speed moves to a free column), a
    // stream without a row count, a no-op command, header oddities.
    #[rustfmt::skip]
    let a: &[u8] = &[0xD1, 0x01, 0x09, 0x74, 5, 2, 0x10, 0x00,  0x06, 0x76,  0xB1, 2, 0xD0, 0];
    let b: &[u8] = &[0xD1, 0xB1, 4, 0x80, 0];
    let c: &[u8] = &[0xB1, 4, 0xD0, 0];
    let m = raw_module([a, b, c], |m| {
        m[0..13].copy_from_slice(b"SomeTracker 3");
        m[99] = 6;
        m[100] = 0;
        m[101] = 9;
    });
    let (song, w) = from_pt3(&m).unwrap();
    let w = w.join("\n");
    for needle in ["header", "note table 6", "speed 0", "header says 9 positions", "command 0x06"] {
        assert!(w.contains(needle), "missing warning {needle:?} in:\n{w}");
    }
    assert_eq!(song.tone_table, 2);
    let p = &song.patterns[0];
    assert_eq!(p.rows.len(), 4);
    assert_eq!(p.rows[0].cells[0].effect, Some(Effect::Glissando { delay: 2, step: 16 }));
    assert_eq!(p.rows[0].cells[1].effect, Some(Effect::Speed(5)));
    assert_eq!(p.rows[1].cells[0].note, Note::On(0x26));
    assert_eq!(p.rows[2].cells[0].note, Note::Empty);
    // Speed 0 in the header was read as 1; otherwise the first pass plays
    // the same (on the next pass channel A's first event inherits 2 rows
    // from the end of the pattern, which a model row cannot say).
    assert!(w.contains("channel A has no row count"), "{w}");
    let mut fixed = m.clone();
    fixed[100] = 1;
    fixed[99] = 2;
    assert_same_frames(&frames(&fixed, 20), &frames(&to_pt3(&song).unwrap(), 20), "tolerant import");

    // Too short / not a position list.
    assert!(from_pt3(&m[..150]).is_err());
    let mut empty = m.clone();
    empty[201] = 0xFF;
    assert!(from_pt3(&empty).is_err());
    // A sample longer than 64 ticks is cut (players wrap at 64).
    let mut long = m.clone();
    let sp = u16::from_le_bytes([long[107], long[108]]) as usize;
    long[sp + 1] = 70;
    long.resize(long.len() + 70 * 4, 0);
    let (_, w) = from_pt3(&long).unwrap();
    assert!(w.iter().any(|w| w.contains("70 ticks")), "{w:?}");
}

#[test]
fn version_quirks() {
    fn tone_a(s: &Song, n: usize) -> Vec<u16> {
        frames(&to_pt3(s).unwrap(), n).iter().map(|f| u16::from_le_bytes([f.regs[0], f.regs[1]])).collect()
    }
    // 3.7: a glissando with delay 0 steps once; 3.6: never.
    let mut s = small_song();
    s.patterns[0].rows[0].cells[0].ornament = None;
    s.patterns[0].rows[0].cells[0].effect = Some(Effect::Glissando { delay: 0, step: 40 });
    s.patterns[0].rows[1].cells[0].effect = None;
    s.patterns[0].rows[2].cells[0] = Cell::default();
    s.patterns[0].rows[3].cells[0] = Cell::default();
    let base = tables::note_period(2, 6, 36);
    s.version = 6;
    assert_eq!(tone_a(&s, 6), [base; 6]);
    s.version = 7;
    assert_eq!(tone_a(&s, 6), [base, base + 40, base + 40, base + 40, base + 40, base + 40]);
    // 3.3 vs 3.4+: different note table values and volume curve.
    s.version = 3;
    s.tone_table = 0;
    s.patterns[0].rows[0].cells[0] = Cell { volume: Some(14), ..Cell::note(0, 1) };
    s.samples[1] = Some(Sample::constant(SampleTick::tone(1)));
    let old = frames(&to_pt3(&s).unwrap(), 1)[0];
    s.version = 5;
    let new = frames(&to_pt3(&s).unwrap(), 1)[0];
    assert_eq!(u16::from_le_bytes([old.regs[0], old.regs[1]]), 0xC21);
    assert_eq!(u16::from_le_bytes([new.regs[0], new.regs[1]]), 0xC22);
    assert_eq!((old.regs[8], new.regs[8]), (0, 1));
}

#[test]
fn portamento_reaches_its_note() {
    for version in [5, 6] {
        let mut s = small_song();
        s.version = version;
        let mut p = Pattern::new(32);
        p.rows[0].cells[0] = Cell::note(36, 1);
        p.rows[4].cells[0] = Cell { note: Note::On(48), effect: Some(Effect::Portamento { delay: 1, step: 20 }), ..Cell::default() };
        s.patterns = vec![p];
        let f = frames(&to_pt3(&s).unwrap(), 4 * 32);
        let tone: Vec<u16> = f.iter().map(|f| u16::from_le_bytes([f.regs[0], f.regs[1]])).collect();
        let (from, to) = (tables::note_period(2, version, 36), tables::note_period(2, version, 48));
        assert_eq!(tone[15], from);
        assert_eq!(tone[16], from);
        assert_eq!(tone[17], from - 20);
        assert!(tone[17..].windows(2).all(|w| w[1] <= w[0]), "monotonic slide");
        assert_eq!(*tone.last().unwrap(), to, "version {version}: ends on the target note");
    }
}

#[test]
fn looping_and_stopping() {
    let song = demo_song();
    let m = to_pt3(&song).unwrap();
    let len = song.duration_frames() as usize;
    assert_eq!(Pt3Player::length_frames(&m, 100_000), len);
    let mut p = Pt3Player::new(&m);
    p.set_looping(false);
    let f = p.frames(len + 50);
    assert!(p.stopped() && p.loops() > 0);
    assert!(f[len + 1..].iter().all(|f| f.regs[8..11] == [0, 0, 0] && f.regs[7] == 0 && f.regs[13] == 0xFF));
    let mut q = Pt3Player::new(&m);
    let g = q.frames(len * 2 + 10);
    // Loop position 0: the second pass repeats the first, except the noise
    // offset of the samples, which players keep from the end of the first
    // pass until a channel with noise on sets another.
    let no_noise = |f: &[AyFrame]| -> Vec<[u8; 14]> {
        f.iter()
            .map(|f| {
                let mut r = f.regs;
                r[6] = 0;
                r
            })
            .collect()
    };
    assert_eq!(no_noise(&g[len + 2..len + 300]), no_noise(&g[2..300]));
}

/// Freely licensed modules made by other tools, if present (see
/// /root/thingy/third_party/pt3/*/NOTICE.txt).
fn real_modules() -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    let Ok(dirs) = std::fs::read_dir("/root/thingy/third_party/pt3") else { return v };
    for d in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(d.path()) else { continue };
        for f in files.flatten() {
            if f.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("pt3")) {
                v.push((f.path().display().to_string(), std::fs::read(f.path()).unwrap()));
            }
        }
    }
    v.sort();
    v
}

#[test]
fn real_modules_import_and_reexport() {
    let mods = real_modules();
    if mods.is_empty() {
        eprintln!("no third-party PT3 files: skipped");
        return;
    }
    for (name, data) in &mods {
        let (song, warnings) = from_pt3(data).unwrap_or_else(|e| panic!("{name}: {e}"));
        let out = to_pt3(&song).unwrap_or_else(|e| panic!("{name}: {e}"));
        let n = Pt3Player::length_frames(data, 20_000).max(500) + 100;
        assert_same_frames(&frames(data, n), &frames(&out, n), &format!("{name}: re-exported module"));
        // Our own output is canonical.
        assert_eq!(to_pt3(&from_pt3(&out).unwrap().0).unwrap(), out, "{name}");
        eprintln!("{name}: {} -> {} bytes, {} frames, {} warnings {:?}", data.len(), out.len(), n, warnings.len(), warnings.first());
    }
}

#[test]
fn real_modules_on_the_z80_player() {
    for (name, data) in real_modules().iter().take(4) {
        let run = run_z80_player(data, 400, true, None);
        compare_with_rust(data, &run, true);
        eprintln!("{name}: Z80 = Rust for 400 frames, max {} T", run.tstates.iter().max().unwrap());
    }
}
