//! A session played at a turbo CPU speed (the fast engine runs the CPU
//! between stop points): replays stay exact and who-wrote still finds the
//! instruction (docs/studio/S4.md).

use zx::{Machine, Model};
use zx_history::codec::hash64;
use zx_history::{Bot, History, HitKind, Origin, Pos, SearchKind};

#[test]
fn turbo_sessions_replay_exactly_and_searches_see_cpu_writes() {
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    for _ in 0..200 {
        m.run_frame();
    }
    m.set_cpu_speed(4);
    let mut h = History::default();
    h.begin(&m, Origin::load("BASIC", None));
    let mut bot = Bot::new(4);
    let mut hashes = vec![hash64(&m.save_state())];
    for f in 0..600 {
        if f == 300 {
            m.set_cpu_speed(8);
        }
        bot.frame(&mut m);
        h.before_frame(&mut m);
        while m.run_frame().breakpoint {}
        h.after_run(&m);
        hashes.push(hash64(&m.save_state()));
    }
    // (At frame 300 itself the change is applied on arrival: it was made
    // before that frame ran.)
    for f in [0u64, 10, 299, 301, 450, 600] {
        h.seek(&mut m, Pos::frame(f)).unwrap();
        assert_eq!(hash64(&m.save_state()), hashes[f as usize], "seek to {f}");
        assert_eq!(m.cpu_speed(), if f < 300 { 4 } else { 8 }, "the speed is part of the history at {f}");
    }
    // The fast engine's writes are not watched: each frame's change is
    // found by comparing the byte (the frame, not the instruction).
    let hits = h.search_all(&mut m, SearchKind::Writes(3), 0x5C78).unwrap();
    assert_eq!(hits.len(), 3, "{hits:?}");
    let end = h.end().frame;
    for (i, hit) in hits.iter().enumerate() {
        assert_eq!(hit.kind, HitKind::Turbo, "{hit:?}");
        assert_eq!(hit.pos, Pos::frame(end - 1 - i as u64), "one a frame, newest first");
        assert_eq!(hit.new, hit.old.wrapping_add(1));
    }
    // Going there: the end of that frame.
    let p = h.locate_write(&mut m, &hits[0]).unwrap();
    assert_eq!(p, Pos::frame(end));
    assert_eq!(m.peek(0x5C78), hits[0].new);
}

/// The write watch does not change how turbo frames run: a watched
/// replay is the same machine as the recording.
#[test]
fn the_write_watch_keeps_turbo_replays_exact() {
    let mut m = Machine::new(Model::Spectrum128k);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    for _ in 0..200 {
        m.run_frame();
    }
    m.set_cpu_speed(16);
    let mut h = History::default();
    h.begin(&m, Origin::load("BASIC", None));
    let mut bot = Bot::new(5);
    let mut hashes = vec![hash64(&m.save_state())];
    for _ in 0..300 {
        bot.frame(&mut m);
        h.before_frame(&mut m);
        while m.run_frame().breakpoint {}
        h.after_run(&m);
        hashes.push(hash64(&m.save_state()));
    }
    let phys = m.physical_address(0x5C78).unwrap();
    m.set_write_watch(&[phys]);
    for f in [37u64, 149, 299] {
        h.seek(&mut m, Pos::frame(f)).unwrap();
        assert_eq!(hash64(&m.save_state()), hashes[f as usize], "watched replay to {f}");
    }
    m.set_write_watch(&[]);
}
