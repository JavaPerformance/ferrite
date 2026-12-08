//! Determinism and measurements on real programs (docs/studio/S4.md):
//! Glimmerwood and two Kit demos on 48K and 128K, played by a seeded
//! random-input bot. Each session is recorded from its tape load, then
//! replayed from the start and from every keyframe, comparing a hash of
//! the machine state after every frame; random seeks are timed.
//!
//! The default run plays 1 minute per session. The 10-minute sessions,
//! the hour of 128K play and the overhead measurement are `#[ignore]`d:
//!
//!   cargo test -p zx-history --test games -- --ignored --nocapture
//!
//! (with CARGO_PROFILE_DEV_OPT_LEVEL=3 for representative timings).

use std::time::{Duration, Instant};

use ferrite_games::demo;
use zx::{Machine, Model};
use zx_history::codec::hash64;
use zx_history::{Bot, History, Media, Origin, Pos, Settings};

fn glimmerwood() -> (String, Vec<u8>) {
    let p = ferrite_games::games_dir().join("showcase/glimmerwood.tap");
    ("glimmerwood.tap".into(), std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())))
}

fn kit(c: bool) -> (String, Vec<u8>) {
    let p = if c { demo::project_c() } else { demo::project() };
    let m = p.manifest().unwrap();
    let out = p.build(&m).unwrap_or_else(|e| panic!("{e}")).output;
    let name = if c { "kitdemoc.tap" } else { "kitdemo.tap" };
    (name.into(), out.file(name).unwrap().to_vec())
}

struct Session {
    m: Machine,
    h: History,
    /// State hash after each frame (index = history frame).
    hashes: Vec<u64>,
    run_time: Duration,
}

fn record(model: Model, (name, data): &(String, Vec<u8>), frames: u64, seed: u64, settings: Settings, hash: bool) -> Session {
    let mut m = Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file(name, data).unwrap();
    let mut h = History::new(settings);
    h.begin(&m, Origin::load(name.clone(), Some(Media { name: name.clone(), data: std::sync::Arc::new(data.clone()) })));
    let mut hashes = vec![hash64(&m.save_state())];
    let mut bot = Bot::new(seed);
    let t0 = Instant::now();
    for _ in 0..frames {
        // Let the tape load first (keys would interrupt it).
        if h.position().frame > 50 * 25 {
            bot.frame(&mut m);
        }
        h.before_frame(&mut m);
        while m.run_frame().breakpoint {}
        h.after_run(&m);
        if hash {
            hashes.push(hash64(&m.save_state()));
        }
    }
    let run_time = t0.elapsed();
    if frames >= 3000 {
        // The program is running (not stuck in the ROM after a failed load).
        assert!(m.cpu().pc >= 0x4000 || m.cpu().pc == 0x38, "{name} on {model:?}: PC {:04X}", m.cpu().pc);
    }
    Session { m, h, hashes, run_time }
}

fn stats(mut v: Vec<Duration>) -> String {
    v.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let mean = v.iter().map(|d| ms(*d)).sum::<f64>() / v.len() as f64;
    format!(
        "n={} min {:.1} ms, median {:.1} ms, mean {:.1} ms, p95 {:.1} ms, max {:.1} ms",
        v.len(),
        ms(v[0]),
        ms(v[v.len() / 2]),
        mean,
        ms(v[v.len() * 95 / 100]),
        ms(v[v.len() - 1])
    )
}

/// Record, then check replay from the start, from every keyframe, and seeks.
fn determinism(label: &str, model: Model, prog: &(String, Vec<u8>), frames: u64, seed: u64) {
    let mut s = record(model, prog, frames, seed, Settings::default(), true);
    let end = s.h.end();
    assert_eq!(end, Pos::frame(frames));
    let (m, h) = (&mut s.m, &mut s.h);
    // From the start, following the recording.
    let t0 = Instant::now();
    h.seek(m, Pos::frame(0)).unwrap();
    assert_eq!(hash64(&m.save_state()), s.hashes[0]);
    while h.position() < end {
        h.before_frame(m);
        while m.run_frame().breakpoint {}
        h.after_run(m);
        let f = h.position().frame as usize;
        assert_eq!(hash64(&m.save_state()), s.hashes[f], "{label}: replay from the start differs at frame {f}");
    }
    assert_eq!(h.diverged(), None, "{label}");
    let from_start = t0.elapsed();
    // From every keyframe to the next.
    let kfs = h.keyframe_positions();
    for (i, k) in kfs.iter().enumerate() {
        h.seek_keyframe(m, i).unwrap();
        assert_eq!(hash64(&m.save_state()), s.hashes[k.frame as usize], "{label}: keyframe {i} at {k:?}");
        let next = kfs.get(i + 1).copied().unwrap_or(end);
        while h.position() < next {
            h.before_frame(m);
            while m.run_frame().breakpoint {}
            h.after_run(m);
            let f = h.position().frame as usize;
            assert_eq!(hash64(&m.save_state()), s.hashes[f], "{label}: from keyframe {i}, frame {f}");
        }
    }
    // Random seeks, timed (from wherever the last one left the machine).
    let mut rng = seed | 1;
    let mut times = Vec::new();
    for _ in 0..200 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        let f = rng % (frames + 1);
        let t = Instant::now();
        h.seek(m, Pos::frame(f)).unwrap();
        times.push(t.elapsed());
        assert_eq!(hash64(&m.save_state()), s.hashes[f as usize], "{label}: seek to {f}");
    }
    // The session as a replay file and as an RZX.
    let fzr = h.save_replay(m, "test").unwrap().len();
    let rzx = h.export_rzx(m, "").unwrap();
    // The RZX played in a fresh machine ends where the session ended.
    h.seek(m, end).unwrap();
    let view = |m: &Machine| (m.cpu().clone(), (0x4000..=0xFFFFu32).map(|a| m.peek(a as u16)).collect::<Vec<u8>>());
    let want = view(m);
    let mut m2 = Machine::new(model);
    m2.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m2.load_file("export.rzx", &rzx.data).unwrap();
    let mut desyncs = 0;
    let mut played = 0;
    while m2.rzx_status().is_some() && played < frames + 10 {
        desyncs = m2.rzx_status().map_or(desyncs, |s| s.desyncs);
        while m2.run_frame().breakpoint {}
        played += 1;
    }
    assert_eq!(played, frames, "{label}: the RZX plays {frames} frames");
    assert_eq!(desyncs, 0, "{label}: RZX desyncs");
    assert!(view(&m2) == want, "{label}: the RZX ends elsewhere");
    eprintln!(
        "{label}: replay file {} KB, RZX {} KB ({} frames, differs from {:?}, {} re-anchors, plays back to the same end)",
        fzr / 1024,
        rzx.data.len() / 1024,
        rzx.frames,
        rzx.differs_at,
        rzx.resyncs
    );
    let secs = frames as f64 / model.frame_hz();
    eprintln!(
        "{label}: {frames} frames ({:.0} s) exact from the start and from all {} keyframes; {} bytes ({:.1} MB/hour), {} input events; recording {:.2}% of {:.1} s; replay from start {:.1} s; seeks {}",
        secs,
        kfs.len(),
        h.bytes(),
        h.bytes() as f64 * 3600.0 / secs / 1e6,
        h.event_count(),
        h.record_time().as_secs_f64() * 100.0 / s.run_time.as_secs_f64(),
        s.run_time.as_secs_f64(),
        from_start.as_secs_f64(),
        stats(times),
    );
}

fn sessions(frames: u64) {
    let progs = [("Glimmerwood", glimmerwood()), ("Kit demo", kit(false)), ("Kit demo (C)", kit(true))];
    for (name, prog) in &progs {
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            determinism(&format!("{name} {}", model.id()), model, prog, frames, 0x5eed ^ frames);
        }
    }
}

#[test]
fn one_minute_sessions_replay_exactly() {
    sessions(50 * 60);
}

#[test]
#[ignore]
fn ten_minute_sessions_replay_exactly() {
    sessions(50 * 60 * 10);
}

/// An hour of play: memory used (default 256 MB budget), keyframes left.
#[test]
#[ignore]
fn an_hour_of_play() {
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut s = record(model, &glimmerwood(), 50 * 3600, 77, Settings::default(), false);
        let kfs = s.h.keyframe_positions();
        let gaps: Vec<u64> = kfs.windows(2).map(|w| w[1].frame - w[0].frame).collect();
        eprintln!(
            "an hour on {}: {} bytes ({:.1} MB), {} keyframes (spacing {}..{} frames), {} events, start {:?}, recording {:.2}% of {:.1} s",
            model.id(),
            s.h.bytes(),
            s.h.bytes() as f64 / 1e6,
            kfs.len(),
            gaps.iter().min().unwrap_or(&0),
            gaps.iter().max().unwrap_or(&0),
            s.h.event_count(),
            s.h.start(),
            s.h.record_time().as_secs_f64() * 100.0 / s.run_time.as_secs_f64(),
            s.run_time.as_secs_f64()
        );
        assert!(s.h.bytes() <= Settings::default().budget_bytes);
        assert_eq!(s.h.start(), Pos::frame(0), "an hour should fit without dropping the start");
        // Seeks across the hour.
        let mut times = Vec::new();
        for f in (0..=50 * 3600).step_by(50 * 97) {
            let t = Instant::now();
            s.h.seek(&mut s.m, Pos::frame(f)).unwrap();
            times.push(t.elapsed());
        }
        eprintln!("  seeks over the hour: {}", stats(times));
    }
}

/// The same bot session with and without the history: the wall time
/// difference (best of 8 each, interleaved in both orders, 10 minutes of
/// play each).
#[test]
#[ignore]
fn recording_overhead() {
    let prog = glimmerwood();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let frames = 50 * 600;
        let mut with = Vec::new();
        let mut without = Vec::new();
        let mut share = 0.0;
        // Interleaved, in both orders (the first run of a pair is not
        // favoured by the CPU's clock or caches).
        for i in 0..8 {
            for with_history in if i % 2 == 0 { [true, false] } else { [false, true] } {
                if with_history {
                    let s = record(model, &prog, frames, 3, Settings::default(), false);
                    share = s.h.record_time().as_secs_f64() / s.run_time.as_secs_f64();
                    with.push(s.run_time);
                    continue;
                }
                // Without: the same loop, no history.
                let mut m = Machine::new(model);
                m.set_options(zx::Options { tape_sound: false, ..Default::default() });
                m.load_file(&prog.0, &prog.1).unwrap();
                let mut bot = Bot::new(3);
                let t0 = Instant::now();
                for f in 0..frames {
                    if f > 50 * 25 {
                        bot.frame(&mut m);
                    }
                    while m.run_frame().breakpoint {}
                }
                without.push(t0.elapsed());
            }
        }
        let a = with.iter().min().unwrap().as_secs_f64();
        let b = without.iter().min().unwrap().as_secs_f64();
        eprintln!(
            "overhead {}: {:.3} s with, {:.3} s without ({:+.2}%); keyframes {:.2}% ({:.2} us/frame); a frame takes {:.0} us of the 20 ms budget",
            model.id(),
            a,
            b,
            (a / b - 1.0) * 100.0,
            share * 100.0,
            share * a * 1e6 / frames as f64,
            b * 1e6 / frames as f64
        );
        assert!(share < 0.02, "keyframes take {:.2}% of the run", share * 100.0);
        assert!(a / b < 1.02, "recording costs {:+.2}%", (a / b - 1.0) * 100.0);
    }
}

/// What a keyframe costs, step by step (128K Glimmerwood, a second apart).
#[test]
#[ignore]
fn keyframe_cost() {
    use zx_history::codec;
    let prog = glimmerwood();
    let mut m = Machine::new(Model::Spectrum128k);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file(&prog.0, &prog.1).unwrap();
    let mut bot = Bot::new(1);
    let (mut ts, mut th, mut td, mut tz, mut tx, mut ti) = (Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut prev = m.save_state();
    let n = 200;
    let mut frames = Duration::ZERO;
    for i in 0..n * 50 {
        if i > 1250 {
            bot.frame(&mut m);
        }
        let t = Instant::now();
        let _ = m.input_regs();
        let _ = m.options().clone() == *m.options();
        ti += t.elapsed();
        let t = Instant::now();
        m.run_frame();
        frames += t.elapsed();
        if i % 50 == 49 {
            let t = Instant::now();
            let raw = m.save_state();
            ts += t.elapsed();
            let t = Instant::now();
            std::hint::black_box(codec::hash64(&raw));
            th += t.elapsed();
            let t = Instant::now();
            let d = codec::xor_delta(&prev, &raw);
            td += t.elapsed();
            let t = Instant::now();
            std::hint::black_box(codec::lz_compress(&d));
            tz += t.elapsed();
            let t = Instant::now();
            std::hint::black_box(m.save_extras());
            tx += t.elapsed();
            prev = raw;
        }
    }
    let us = |d: Duration| d.as_secs_f64() * 1e6 / n as f64;
    eprintln!(
        "per keyframe: save_state {:.1} us, hash {:.1} us, delta {:.1} us, lz {:.1} us, extras {:.1} us; per frame: inputs+options {:.2} us, the frame {:.1} us",
        us(ts), us(th), us(td), us(tz), us(tx), us(ti) / 50.0, us(frames) / 50.0
    );
}
