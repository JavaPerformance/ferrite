//! The AY-to-beeper converter (`beeper_music::to_beeper`) and the Game
//! Kit's two-voice engine (`b2_`, games/kit/beep2.asm) it writes for.
//!
//! * Converter: voices, drums, widths, instruments, pitches and the
//!   encoding (decoded back tick by tick), on hand-made songs and the demo.
//! * Engine timing on a flat Z80 (uncontended memory, no ULA): every tick
//!   takes its loops x 128 T plus exactly the declared overheads
//!   (`B2_TICK_T`, `B2_EVENT_T`, the drums), so the tempo is exact; the
//!   voices' pulse widths and phase steps in each tick are the converter's.
//! * On the emulated 48K: the OUTs stay 64 T apart over the screen (the
//!   ULA's I/O contention delays none after the first).
mod common;

use zx::z80::{Bus, Z80};
use zx_music::beeper_music::*;
use zx_music::*;

// ------------------------------------------------------------ flat Z80

struct Flat {
    mem: Vec<u8>,
    t: u64,
    outs: Vec<(u64, u8)>,
    keys: u8,
}

impl Bus for Flat {
    fn fetch(&mut self, a: u16, _ir: u16) -> u8 {
        self.t += 4;
        self.mem[a as usize]
    }
    fn read(&mut self, a: u16) -> u8 {
        self.t += 3;
        self.mem[a as usize]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.t += 3;
        self.mem[a as usize] = v;
    }
    fn internal(&mut self, _a: u16, n: u32) {
        self.t += n as u64;
    }
    fn input(&mut self, p: u16) -> u8 {
        self.t += 4;
        if p & 1 == 0 { self.keys } else { 0xFF }
    }
    fn output(&mut self, p: u16, v: u8) {
        self.t += 4;
        if p & 1 == 0 {
            self.outs.push((self.t, v));
        }
    }
    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

/// The engine, the song and a driver (beeper_music's preview program),
/// assembled at $8000.
struct Prog {
    a: z80_asm::Assembly,
}

impl Prog {
    fn new(b: &BeeperSong) -> Prog {
        let a = z80_asm::assemble(&b.program_source(0x8000)).unwrap_or_else(|e| panic!("{e:?}"));
        Prog { a }
    }
    fn sym(&self, n: &str) -> u16 {
        self.a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"))
    }
    fn flat(&self) -> (Z80, Flat) {
        let mut mem = vec![0u8; 65536];
        for (at, bytes) in &self.a.chunks {
            mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
        }
        let mut cpu = Z80::new();
        cpu.pc = self.sym("start");
        (cpu, Flat { mem, t: 0, outs: Vec::new(), keys: 0xFF })
    }
}

/// What happened in each tick on the flat Z80.
#[derive(Debug, Clone, Copy, Default)]
struct TickRun {
    /// T at the hook call.
    hook: u64,
    /// Loops played and T-states the sound took (b2_sound to its RET).
    loops: u16,
    sound: u64,
    /// The tick started with an event (b2_event ran before it, taking
    /// event_t) / a drum (drum_t).
    event: bool,
    event_t: u64,
    /// Its flags; it went back to the song's loop first.
    flags: u8,
    looped: bool,
    drum: Option<u8>,
    drum_t: u64,
    /// Voice A's width and both phase steps as the loop starts.
    width_a: u8,
    width_b: u8,
    step_a: u16,
    step_b: u16,
}

/// Run the routine the CPU is at the entry of to its RET; its T-states.
fn run_call(cpu: &mut Z80, bus: &mut Flat) -> u64 {
    let (t0, sp, entry) = (bus.t, cpu.sp, cpu.pc);
    loop {
        cpu.step(bus);
        if cpu.sp == sp.wrapping_add(2) && cpu.pc != entry {
            return bus.t - t0;
        }
    }
}

fn run_flat(p: &Prog, ticks: usize) -> Vec<TickRun> {
    let (mut cpu, mut bus) = p.flat();
    let (hook, ev, sound, drums) = (p.sym("b2_anykey"), p.sym("b2_event"), p.sym("b2_sound"), p.sym("b2_drums"));
    let (dutya, done) = (p.sym("b2_sound.dutya") + 1, p.sym("done"));
    let mut out: Vec<TickRun> = Vec::new();
    let mut cur = TickRun::default();
    let mut steps = 0u64;
    while out.len() < ticks {
        let pc = cpu.pc;
        if pc == done {
            break;
        }
        if pc == ev {
            cur.event = true;
            let at = p.sym("b2_ptr") as usize;
            let ptr = bus.mem[at] as usize | (bus.mem[at + 1] as usize) << 8;
            cur.looped = bus.mem[ptr] >= 0x80;
            cur.event_t = run_call(&mut cpu, &mut bus);
            cur.flags = bus.mem[p.sym("b2_evf") as usize];
            continue;
        } else if pc == hook {
            cur.hook = bus.t;
        } else if pc == drums {
            cur.drum = Some((cpu.af >> 8) as u8);
            cur.drum_t = run_call(&mut cpu, &mut bus);
            continue;
        } else if pc == sound {
            cur.loops = cpu.hl;
            let rd16 = |a: u16| bus.mem[a as usize] as u16 | (bus.mem[a as usize + 1] as u16) << 8;
            cur.width_a = bus.mem[dutya as usize];
            cur.width_b = bus.mem[p.sym("b2_sound.wb") as usize + 1];
            cur.step_a = rd16(p.sym("b2_sound.ia") + 1);
            cur.step_b = rd16(p.sym("b2_sound.ib") + 1);
            cur.sound = run_call(&mut cpu, &mut bus);
            out.push(cur);
            cur = TickRun::default();
            continue;
        }
        cpu.step(&mut bus);
        steps += 1;
        assert!(steps < 200_000_000, "runaway at {pc:04X}");
    }
    out
}

/// A song from rows of (A, B, C) notes with one instrument per channel.
fn small_song(rows: &[[Option<&str>; 3]], speed: u8, samples: [Sample; 3]) -> Song {
    let mut song = Song { title: "test".into(), speed, ..Song::default() };
    let mut p = Pattern::new(rows.len());
    for (r, row) in rows.iter().enumerate() {
        for c in 0..3 {
            if let Some(n) = row[c] {
                p.rows[r].cells[c] = if n == "off" {
                    Cell { note: Note::Off, ..Cell::default() }
                } else {
                    Cell::note(nn(n), c as u8 + 1)
                };
            }
        }
    }
    song.patterns = vec![p];
    song.order = vec![0];
    for (i, s) in samples.into_iter().enumerate() {
        song.samples[i + 1] = Some(s);
    }
    song
}

/// "C#4" / "E5" -> note number.
fn nn(n: &str) -> u8 {
    let (name, oct) = n.split_at(n.len() - 1);
    let name = if name.len() == 1 { format!("{name}-") } else { name.to_string() };
    note_number(&name, oct.parse().unwrap()).unwrap()
}

fn tone(volume: u8) -> Sample {
    Sample::constant(SampleTick { volume, ..SampleTick::default() })
}

fn decay(from: u8) -> Sample {
    let ticks: Vec<SampleTick> = (0..=from).rev().map(|v| SampleTick { volume: v, ..SampleTick::default() }).collect();
    Sample { loop_start: from, ticks }
}

fn noise_burst() -> Sample {
    let mut ticks: Vec<SampleTick> = [15, 11, 7, 3, 0].iter().map(|&v| SampleTick { volume: v, tone_on: false, noise_on: true, offset: 6, ..SampleTick::default() }).collect();
    ticks.last_mut().unwrap().noise_on = false;
    Sample { loop_start: 4, ticks }
}

// ------------------------------------------------------------ converter

#[test]
fn melody_and_bass_are_chosen_by_pitch_and_activity() {
    // C: a high melody moving every row; A: a low bass every 4 rows; B: a
    // quiet held middle note. Melody -> voice A follows C, bass -> B follows A.
    let mut rows = Vec::new();
    let mel = ["C5", "E5", "G5", "C6", "B5", "G5", "E5", "D5"];
    for r in 0..32 {
        rows.push([if r % 4 == 0 { Some(if r % 8 == 0 { "A2" } else { "E2" }) } else { None }, if r == 0 { Some("E4") } else { None }, Some(mel[r % 8])]);
    }
    let song = small_song(&rows, 3, [tone(15), tone(8), tone(13)]);
    let b = to_beeper(&song, &BeeperOptions::default()).unwrap();
    eprint!("{}", b.summary());
    assert!(b.report.melody_rows.iter().all(|&c| c == Some(2)), "{:?}", b.report.voices_line());
    assert!(b.report.bass_rows.iter().all(|&c| c == Some(0)), "{:?}", b.report.voices_line());
    // the held middle note is the one left out
    assert!(b.report.dropped_frames > 90);
    // decode: voice A plays the melody's notes, B the bass, every tick
    let t = b.ticks();
    assert_eq!(t.len(), 96);
    for (i, tick) in t.iter().enumerate() {
        let want = nn(mel[(i / 3) % 8]);
        assert_eq!(b.pitches[tick.a.pitch as usize].note, want, "tick {i}");
        assert!(tick.a.width > 0 && tick.b.width > 0);
    }
    let bass_note = |i: usize| b.pitches[t[i].b.pitch as usize].note;
    assert_eq!(bass_note(0), nn("A2"));
    assert_eq!(bass_note(12), nn("E2"));
    // a full-volume tone is the widest pulse, a quieter one narrower
    assert_eq!(t[0].b.width, 127);
    assert!(t[0].a.width < 127 && t[0].a.width > 40, "{}", t[0].a.width);
}

#[test]
fn the_melody_moves_to_the_channel_that_takes_it_over() {
    // The tune is in A for 16 rows, then in B (A holds a quiet low note).
    let tune = ["E5", "G5", "A5", "B5"];
    let mut rows = Vec::new();
    for r in 0..32 {
        let n = Some(tune[r % 4]);
        rows.push(if r < 16 { [n, if r == 0 { Some("C3") } else { None }, None] } else { [if r == 16 { Some("C3") } else { None }, n, None] });
    }
    let song = small_song(&rows, 4, [tone(14), tone(14), tone(14)]);
    let b = to_beeper(&song, &BeeperOptions::default()).unwrap();
    let (m, bass) = b.report.voices_line();
    eprintln!("{m}\n{bass}");
    assert_eq!(&m[..16], "AAAAAAAAAAAAAAAA");
    assert_eq!(&m[17..], "BBBBBBBBBBBBBBB");
    assert_eq!(&bass[..16], "BBBBBBBBBBBBBBBB");
    assert_eq!(&bass[17..], "AAAAAAAAAAAAAAA");
}

#[test]
fn volume_becomes_pulse_width_and_noise_becomes_drums() {
    let mut rows = Vec::new();
    for r in 0..16 {
        rows.push([if r % 8 == 0 { Some("A4") } else { None }, None, if r % 4 == 2 { Some("C4") } else { None }]);
    }
    let song = small_song(&rows, 3, [decay(15), tone(0), noise_burst()]);
    let b = to_beeper(&song, &BeeperOptions::default()).unwrap();
    eprint!("{}", b.summary());
    let t = b.ticks();
    // the decay: widths fall tick by tick to 0 (silent at volume 0)
    let w: Vec<u8> = t[..18].iter().map(|x| x.a.width).collect();
    assert!(w.windows(2).all(|p| p[1] <= p[0]), "{w:?}");
    assert_eq!(w[0], 127);
    assert_eq!(w[16], 0, "{w:?}");
    // drums on rows 2, 6, 10, 14 (tick 6, 18...)
    let drums: Vec<usize> = t.iter().enumerate().filter(|(_, x)| x.drum.is_some()).map(|(i, _)| i).collect();
    assert_eq!(drums, vec![6, 18, 30, 42]);
    assert!(t.iter().all(|x| x.drum.is_none_or(|d| d == Drum::Snare)));
    // without drums: left out
    let quiet = to_beeper(&song, &BeeperOptions { drums: false, ..BeeperOptions::default() }).unwrap();
    assert!(quiet.ticks().iter().all(|x| x.drum.is_none()));
    assert_eq!(quiet.report.dropped_drums, 4);
}

#[test]
fn the_third_channel_folds_into_a_voice() {
    let mut rows = Vec::new();
    for r in 0..16 {
        rows.push([Some(if r % 2 == 0 { "E5" } else { "G5" }), if r % 8 == 0 { Some("A2") } else { None }, if r % 8 == 0 { Some("C4") } else { None }]);
    }
    let song = small_song(&rows, 4, [tone(15), tone(15), tone(12)]);
    let plain = to_beeper(&song, &BeeperOptions::default()).unwrap();
    assert!(plain.report.dropped_frames > 0);
    let fold = BeeperOptions { fold: Some(Fold { into_bass: true, own: 2, other: 1 }), ..BeeperOptions::default() };
    let b = to_beeper(&song, &fold).unwrap();
    eprint!("{}", b.summary());
    assert_eq!(b.report.dropped_frames, 0);
    let t = b.ticks();
    let notes: Vec<u8> = t[..6].iter().map(|x| b.pitches[x.b.pitch as usize].note).collect();
    let (a2, c4) = (nn("A2"), nn("C4"));
    assert_eq!(notes, vec![a2, a2, c4, a2, a2, c4]);
    // one note in the bass voice over the 8 rows: no event per tick
    assert!(b.events.len() < 20, "{}", b.events.len());
}

#[test]
fn pitches_are_the_ay_notes_within_a_few_cents() {
    let song = demo_song();
    let b = to_beeper(&song, &BeeperOptions::default()).unwrap();
    for p in &b.pitches {
        // the phase step's resolution: 0.42 Hz at 3.5 MHz
        assert!((p.hz - p.ay_hz).abs() <= 0.21, "{p:?}");
        assert!(p.cents.abs() < 7.0, "{p:?}");
    }
    let (worst, median) = b.cents();
    eprintln!("demo song: worst {worst:.2} cents, median {median:.2}");
    assert!(worst < 4.0 && median < 1.0);
    // A hook that draws (a long gap each tick, a frame-long tick): the
    // notes whose period is shorter than twice the gap keep the loop's
    // own pitch (the AY's), the lower ones the mean.
    let opts = BeeperOptions { tick_seconds: 69_888.0 / 3_500_000.0, hook_t: 20_000, ..BeeperOptions::default() };
    let long = to_beeper(&song, &opts).unwrap();
    let gap_s = 21_000.0 / 3_500_000.0;
    for (p, q) in long.pitches.iter().zip(&b.pitches) {
        assert!((p.hz - p.ay_hz).abs() <= 0.21, "{p:?}");
        let in_loop = p.step as f64 * 3_500_000.0 / 128.0 / 65536.0;
        if p.ay_hz * gap_s > 0.55 {
            assert!((in_loop - p.ay_hz).abs() <= 0.21, "{p:?}: the loop's pitch is the AY's");
        } else if p.ay_hz * gap_s < 0.45 {
            assert!(p.step > q.step, "{p:?}: raised more than with a short hook");
        }
    }
}

#[test]
fn encoding_round_trips_and_exports_assemble() {
    for (name, song) in [("demo", demo_song()), ("random", common::random_song(7, 2, 6))] {
        for opts in [BeeperOptions::default(), BeeperOptions { fold: Some(Fold::default()), ..BeeperOptions::default() }] {
            let b = to_beeper(&song, &opts).unwrap_or_else(|e| panic!("{name}: {e}"));
            let bytes = b.to_bytes();
            assert_eq!(&bytes[..2], b"B2");
            assert_eq!(b.ticks().len() as u32, b.ticks, "{name}");
            // the event stream ends with $80; every wait 1-255
            assert_eq!(*bytes.last().unwrap(), 0x80);
            assert!(b.events.iter().all(|e| e.wait >= 1));
            let a = z80_asm::assemble(&format!(" org $9000\n{}", b.to_asm("song"))).unwrap();
            assert_eq!(a.chunks[0].1, bytes);
            assert!(b.to_c("song").contains(&format!("song[{}]", bytes.len())));
            assert!(b.to_basic("song").contains(&format!("DIM song({}) AS UByte", bytes.len() - 1)));
        }
    }
}

// ------------------------------------------------------------ engine

/// The ticks on the flat Z80: the voices as decoded, and every tick's
/// length exactly its loops plus the declared overheads.
fn check_engine(b: &BeeperSong, ticks: usize) -> Vec<TickRun> {
    let p = Prog::new(b);
    let runs = run_flat(&p, ticks);
    let want = b.ticks();
    let timing = EngineTiming::of_engine();
    for (i, r) in runs.iter().enumerate() {
        let w = want[i % want.len()];
        assert_eq!((r.width_a, r.width_b), (w.a.width, w.b.width), "tick {i}: widths");
        if w.a.width > 0 {
            assert_eq!(r.step_a, b.pitches[w.a.pitch as usize].step, "tick {i}: voice A's step");
        }
        if w.b.width > 0 {
            assert_eq!(r.step_b, b.pitches[w.b.pitch as usize].step, "tick {i}: voice B's step");
        }
        assert_eq!(r.drum, w.drum.map(|d| d as u8), "tick {i}: drum");
        // the sound: 128 T a loop, 8 more per extra 256
        let wraps = (r.loops as u64).div_ceil(256) - 1;
        assert_eq!(r.sound, 128 * r.loops as u64 + 8 * wraps + timing_sound_setup(), "tick {i}: sound");
    }
    // Tick lengths (hook to hook): the loops, the engine's fixed work
    // (B2_TICK_T less the 16 T of two wraps it counts in, plus the
    // hook's 36: b2_anykey), the tick's drum and the next tick's event,
    // exactly as the engine's constants say.
    let hook_t = 36i64;
    let wraps = |r: &TickRun| (r.loops as i64 + 255) / 256 - 1;
    let mut fixed = std::collections::BTreeSet::new();
    let mut loop_extra = std::collections::BTreeSet::new();
    for i in 1..runs.len() {
        let (a, r) = (runs[i - 1], runs[i]);
        let len = (r.hook - a.hook) as i64;
        let drum = a.drum.map_or(0, |d| timing.drum([Drum::Kick, Drum::Snare, Drum::Hat][d as usize - 1]) as i64);
        let event = if r.event { timing.event_cost(r.flags) as i64 } else { 0 };
        let rest = len - 128 * a.loops as i64 - 8 * wraps(&a) - drum - event;
        if r.looped {
            loop_extra.insert(rest - (timing.tick as i64 - 16 + hook_t));
        } else {
            if std::env::var("B2_DEBUG").is_ok() {
                eprintln!("drum {:?} event {} flags {:02X}: {}", a.drum, r.event, r.flags, rest - hook_t + 16);
            }
            fixed.insert(rest - hook_t + 16);
        }
    }
    eprintln!("B2_TICK_T measured {fixed:?} (declared {}); a song's loop costs {loop_extra:?} more", timing.tick);
    assert_eq!(fixed.len(), 1, "every tick, event and drum as declared: B2_TICK_T {fixed:?}");
    assert_eq!(*fixed.first().unwrap(), timing.tick as i64, "B2_TICK_T");
    // The tempo: each hook ideal x ticks from the first, but for the loop
    // fraction (under a loop), the ticks short of two wraps (8 T each)
    // and the song's loop.
    let ideal = b.tick_loops as f64 / 256.0 * 128.0;
    // (a tick starts at its event: the hook comes after it)
    let start = |r: &TickRun| r.hook as i64 - if r.event { timing.event_cost(r.flags) as i64 } else { 0 };
    let (mut short, mut loops) = (0i64, 0i64);
    for (k, r) in runs.iter().enumerate().skip(1) {
        short += 2 - wraps(&runs[k - 1]).min(2);
        loops += r.looped as i64;
        let drift = (start(r) - start(&runs[0])) as f64 - k as f64 * ideal + 8.0 * short as f64 - loops as f64 * loop_extra.first().copied().unwrap_or(0) as f64;
        assert!(drift.abs() <= 128.0, "tick {k}: {drift:.1} T off the tempo");
    }
    runs
}

/// b2_sound's own work around the loops (CALL to RET).
fn timing_sound_setup() -> u64 {
    157
}

#[test]
fn engine_plays_the_converted_song_tick_by_tick() {
    // the demo song is 768 ticks: through its loop
    let b = to_beeper(&demo_song(), &BeeperOptions::default()).unwrap();
    let runs = check_engine(&b, 800);
    assert!(runs.iter().any(|r| r.looped));
    let fold = to_beeper(&demo_song(), &BeeperOptions { fold: Some(Fold::default()), ..BeeperOptions::default() }).unwrap();
    check_engine(&fold, 300);
    let song = common::random_song(11, 3, 8);
    let b = to_beeper(&song, &BeeperOptions::default()).unwrap();
    check_engine(&b, (b.ticks as usize).min(400));
}

// ------------------------------------------------------------ 48K

/// The preview program on an emulated 48K (code at $8000, uncontended).
fn on_48k(b: &BeeperSong) -> (zx::Machine, Prog) {
    let p = Prog::new(b);
    let mut m = zx::Machine::new(zx::Model::Spectrum48k);
    for _ in 0..50 {
        m.run_frame();
    }
    for (at, bytes) in &p.a.chunks {
        for (i, &v) in bytes.iter().enumerate() {
            m.poke(at + i as u16, v);
        }
    }
    m.cpu_mut().pc = p.sym("start");
    (m, p)
}

#[test]
fn on_the_48k_the_outs_stay_64_t_apart() {
    // The ULA's I/O contention: every OUT gap a multiple of 8 T, so only
    // the first OUT after the tick's work waits; the loop's are exact.
    use zx::{WatchKind, Watchpoint};
    let b = to_beeper(&demo_song(), &BeeperOptions::default()).unwrap();
    let (mut m, _) = on_48k(&b);
    for _ in 0..10 {
        m.run_frame();
    }
    m.set_watchpoints(&[Watchpoint::port(WatchKind::Out, 0x00FE, 0x0001)]);
    let now = |m: &zx::Machine| m.frame_count() * 69888 + m.frame_tstate() as u64;
    let (mut last, mut gaps) = (None, std::collections::BTreeMap::new());
    let start = m.frame_count();
    while m.frame_count() < start + 20 {
        if m.run_frame().breakpoint {
            let t = now(&m);
            if let Some(l) = last {
                *gaps.entry(t - l).or_insert(0usize) += 1;
            }
            last = Some(t);
        }
    }
    eprintln!("OUT gaps (T: count) over 20 frames: {gaps:?}");
    let total: usize = gaps.values().sum();
    let exact = gaps.get(&64).copied().unwrap_or(0) + gaps.get(&72).copied().unwrap_or(0);
    // ticks' work and drums aside, a few contended OUTs (one per tick)
    assert!(exact as f64 > 0.97 * total as f64, "{exact} of {total}");
}

#[test]
fn on_the_48k_any_key_stops_it() {
    let b = to_beeper(&demo_song(), &BeeperOptions::default()).unwrap();
    let (mut m, p) = on_48k(&b);
    for _ in 0..30 {
        m.run_frame();
    }
    let ticks = |m: &zx::Machine| m.peek(p.sym("b2_ticks")) as u16 | (m.peek(p.sym("b2_ticks") + 1) as u16) << 8;
    assert!(ticks(&m) >= 29, "{}", ticks(&m));
    assert_ne!(m.cpu().pc, p.sym("done"));
    m.key(zx::Key::Space, true);
    m.run_frame();
    m.run_frame();
    assert_eq!(m.cpu().pc, p.sym("done"), "stopped");
    assert!(m.cpu().iff1, "interrupts on");
    // the hook's answer: Space is bit 0 of its half-row
    assert_eq!((m.cpu().af >> 8) as u8, 1);
}
