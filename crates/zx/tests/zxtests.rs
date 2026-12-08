//! Third-party timing test programs (not redistributable here): they are
//! read from /root/thingy/third_party/zxtests/x when present.
mod common;
use common::*;
use zx::{Key, Machine, Model};

fn file(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var("ZXTESTS_DIR").unwrap_or("/root/thingy/third_party/zxtests/x".into());
    std::fs::read(format!("{dir}/{name}")).ok()
}

#[test]
#[ignore]
fn butler_48k() {
    let Some(data) = file("ZX Spectrum Timing Tests - 48K v1.0 (2010-04-14)(Butler, Richard; Butler, Tim)[!].tap") else {
        eprintln!("SKIPPED");
        return;
    };
    let mut m = Machine::new(Model::Spectrum48k);
    m.load_file("t.tap", &data).unwrap();
    let f = run_until(&mut m, 5000, |m| screen_contains(m, "choose test"));
    eprintln!("prompt at {f:?}");
    m.key(Key::Enter, true);
    run_frames(&mut m, 4);
    m.key(Key::Enter, false);
    let (out, done) = capture_rst10(&mut m, 50 * 600, |s| s.contains("ress any key"));
    eprintln!("{out}\n(finished: {done})");
}

/// A 25,470-frame recording made with Spectaculator (RZX_DIR, default
/// /root/thingy/third_party/rzx). Frame 4864 ends inside `FD CB 01 xx`,
/// which Spectaculator counts as one fetch: playback must stay in sync.
#[test]
fn spectaculator_rzx_plays_in_sync() {
    let dir = std::env::var("RZX_DIR").unwrap_or("/root/thingy/third_party/rzx".into());
    let Ok(data) = std::fs::read(format!("{dir}/horaceski.rzx")) else {
        eprintln!("skipped: {dir}/horaceski.rzx not found");
        return;
    };
    let mut m = zx::Machine::new(zx::Model::Spectrum48k);
    m.load_file("horaceski.rzx", &data).unwrap();
    for _ in 0..6000 {
        m.run_frame();
    }
    let s = m.rzx_status().expect("still playing");
    assert_eq!((s.frame, s.desyncs), (6000, 0));
}
