//! RZX export (docs/studio/S4.md): a recorded session exported as an RZX
//! plays back in a fresh machine to the same CPU and memory, with no
//! desyncs; a session with a change from outside (a poke) starts a new
//! RZX segment there.

use zx::{Machine, Model};
use zx_history::{Bot, History, MarkKind, Origin};

fn machine_view(m: &Machine) -> (zx::z80::Z80, Vec<u8>) {
    (m.cpu().clone(), (0x4000..=0xFFFFu32).map(|a| m.peek(a as u16)).collect())
}

fn session(model: Model, poke: bool) -> (Machine, History) {
    let mut m = Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    for _ in 0..200 {
        m.run_frame();
    }
    let mut h = History::default();
    h.begin(&m, Origin::load("BASIC", None));
    let mut bot = Bot::new(9);
    for f in 0..1500 {
        if poke && f == 700 {
            m.poke(0x8000, 0xAA);
            h.note(&m, MarkKind::Edit, "poke");
        }
        bot.frame(&mut m);
        h.before_frame(&mut m);
        while m.run_frame().breakpoint {}
        h.after_run(&m);
    }
    bot.release(&mut m);
    (m, h)
}

/// Play the RZX to its end: the machine, the frames it played, the
/// playback's last status.
fn play_back(model: Model, data: &[u8], frames: u64) -> (Machine, u64, zx::RzxStatus) {
    let mut m2 = Machine::new(model);
    m2.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m2.load_file("export.rzx", data).unwrap();
    let mut last = m2.rzx_status().expect("the RZX plays");
    let mut played = 0;
    while played < frames + 10 {
        while m2.run_frame().breakpoint {}
        played += 1;
        match m2.rzx_status() {
            Some(s) => last = s,
            None => break,
        }
    }
    (m2, played, last)
}

#[test]
fn an_exported_rzx_plays_back_to_the_same_machine() {
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let (mut m, mut h) = session(model, false);
        let end = machine_view(&m);
        let x = h.export_rzx(&mut m, "test").unwrap();
        assert_eq!(machine_view(&m), end, "the machine is put back after the export");
        assert_eq!(x.differs_at, None, "{:?}", x.notes);
        assert_eq!(x.frames, 1500);
        eprintln!("{model:?}: RZX of {} frames, {} bytes", x.frames, x.data.len());
        let (m2, played, st) = play_back(model, &x.data, x.frames);
        assert_eq!(st.desyncs, 0, "{model:?}");
        assert_eq!(played, 1500, "{model:?}: the RZX ends after its frames");
        let got = machine_view(&m2);
        assert_eq!(got.0, end.0, "{model:?}: CPU after playback");
        assert!(got.1 == end.1, "{model:?}: memory after playback differs");
    }
}

#[test]
fn a_change_from_outside_starts_a_new_rzx_segment() {
    let (mut m, mut h) = session(Model::Spectrum48k, true);
    let end = machine_view(&m);
    let x = h.export_rzx(&mut m, "").unwrap();
    assert_eq!(x.differs_at, None, "{:?}", x.notes);
    let (m2, played, st) = play_back(Model::Spectrum48k, &x.data, x.frames);
    assert_eq!(st.desyncs, 0);
    assert_eq!(played, 1500);
    let got = machine_view(&m2);
    assert_eq!(got.1[0x8000 - 0x4000], 0xAA, "the poke is in the second segment's snapshot");
    assert_eq!(got.0, end.0);
    assert!(got.1 == end.1, "memory after playback differs");
}

/// RZX "import": an .rzx plays in the machine and the history records it
/// like any session; seeking inside it restores the playback position.
#[test]
fn an_rzx_played_in_the_history_seeks_exactly() {
    use std::sync::Arc;
    use zx_history::codec::hash64;
    use zx_history::{Media, Pos};
    let (mut m, mut h) = session(Model::Spectrum128k, false);
    let x = h.export_rzx(&mut m, "").unwrap();
    let mut m2 = Machine::new(Model::Spectrum128k);
    m2.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m2.load_file("export.rzx", &x.data).unwrap();
    let mut h2 = History::default();
    h2.begin(&m2, Origin::load("export.rzx", Some(Media { name: "export.rzx".into(), data: Arc::new(x.data.clone()) })));
    let mut hashes = vec![hash64(&m2.save_state())];
    for _ in 0..1600 {
        h2.before_frame(&mut m2);
        while m2.run_frame().breakpoint {}
        h2.after_run(&m2);
        hashes.push(hash64(&m2.save_state()));
    }
    assert!(m2.rzx_status().is_none(), "the RZX ended inside the session");
    for f in [0u64, 1, 333, 777, 1234, 1499, 1500, 1501, 1599, 1600, 10] {
        h2.seek(&mut m2, Pos::frame(f)).unwrap();
        assert_eq!(hash64(&m2.save_state()), hashes[f as usize], "seek to {f}");
        assert_eq!(m2.rzx_status().is_some(), f < 1500, "playing at {f}: {:?}", m2.rzx_status());
    }
}
