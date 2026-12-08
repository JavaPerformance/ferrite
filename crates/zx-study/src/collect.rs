//! Playing a recorded session back (an S4 replay, `.fzr`) with the
//! machine's access map on: what was read, written and executed at every
//! address, when code first ran, what was written after it ran, how
//! memory changed from frame to frame (for the cheat finder), how much
//! of the screen changed, the session's markers and, when asked, the
//! profiler's per-routine costs (for the hot loops).
//!
//! The study begins when the program is in memory: a session that
//! starts with a tape loading is studied from 3 seconds after the tape
//! last moved (so the loader and a decompressor's writes do not make the
//! whole program "self-modifying"). A session cut from a loaded state
//! (the robot player's) is studied from its first frame.

use std::time::Instant;

use zx::{Machine, Model, PerfConfig};
use zx_history::{History, MarkKind, Mode, Replay};

use crate::hot::HotAcc;

pub const R: u8 = 1;
pub const W: u8 = 2;
pub const X: u8 = 4;

/// The most changes kept per byte; a byte that changes more often is
/// "busy" (a frame counter, a sprite's position), not a counter of
/// lives.
pub const TRACK_CAP: usize = 400;

/// How a study is collected.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    /// Study from this frame of the session (default: when loading is
    /// over).
    pub from_frame: Option<u64>,
    /// Stop after this many frames of the session.
    pub max_frames: Option<u64>,
    /// Run the profiler (S1) too, for the hot loops.
    pub profile: bool,
}

/// One byte's changes over the study: (frame, new value).
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub start: u8,
    pub changes: Vec<(u32, u8)>,
    /// Changed more than [`TRACK_CAP`] times.
    pub busy: bool,
}

/// A marker of the session, in study frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub frame: u64,
    pub kind: MarkKind,
    pub label: String,
}

/// What the replay saw.
pub struct Collected {
    pub model: Model,
    pub label: String,
    pub hz: f64,
    /// The session frame the study starts at, and the frames studied.
    pub start: u64,
    pub frames: u64,
    /// Per address: [`R`], [`W`], [`X`] seen during the study.
    pub flags: Vec<u8>,
    /// Per address: the study frame it was first executed in (`u32::MAX`
    /// never).
    pub first_x: Vec<u32>,
    /// Per address: the last study frame it was written in (`u32::MAX`
    /// never).
    pub last_w: Vec<u32>,
    /// Memory (64K as the CPU sees it) at the start and at the end.
    pub start_image: Vec<u8>,
    pub image: Vec<u8>,
    /// Per address from $4000: its changes.
    pub tracks: Vec<Track>,
    /// Per study frame: screen bytes ($4000-$5AFF) that changed.
    pub screen_delta: Vec<u32>,
    pub marks: Vec<Mark>,
    pub hot: Option<HotAcc>,
    /// Host time of the replay (ms).
    pub host_ms: u64,
}

impl Collected {
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / self.hz.max(1.0)
    }
}

/// A session's replay, parsed, and a machine to play it on.
pub fn open(data: &[u8]) -> Result<(Replay, Machine, History), String> {
    let r = zx_history::file::parse(data)?;
    let mut m = Machine::new(r.model);
    let mut h = History::new(zx_history::Settings { budget_bytes: 64 << 20, ..Default::default() });
    h.play_replay(&mut m, &r)?;
    m.set_frame_skip(true);
    Ok((r, m, h))
}

/// Run one frame of a replay (the recorded inputs). False at its end.
pub fn step(m: &mut Machine, h: &mut History, audio: &mut Vec<f32>) -> bool {
    if h.mode() != Mode::Replay {
        return false;
    }
    h.before_frame(m);
    m.run_frame();
    h.after_run(m);
    audio.clear();
    m.take_audio(audio);
    true
}

/// 64K as the CPU sees it now.
pub fn snapshot(m: &Machine) -> Vec<u8> {
    (0..=0xFFFFu16).map(|a| m.peek(a)).collect()
}

/// Play `data` (a `.fzr`) and collect.
pub fn collect(data: &[u8], s: &Settings) -> Result<Collected, String> {
    let t0 = Instant::now();
    let (r, mut m, mut h) = open(data)?;
    let hz = r.frame_hz;
    let mut audio = Vec::new();
    // Wait for loading to end.
    // A session that starts in the ROM with a tape to play loads first;
    // one that starts in a running program (a loaded state) does not.
    let tape_pending = m.cpu().pc < 0x4000 && m.tape_summary().is_some_and(|t| t.blocks > 0 && t.current < t.blocks);
    let mut frame = 0u64;
    let mut last_tape: Option<u64> = None;
    let mut last_block = m.tape_summary().map(|t| t.current);
    let start = loop {
        if let Some(f) = s.from_frame {
            if frame >= f {
                break frame;
            }
        } else if !tape_pending {
            break frame;
        } else {
            let t = m.tape_summary();
            let block = t.map(|t| t.current);
            if t.is_some_and(|t| t.playing) || block != last_block {
                last_tape = Some(frame);
                last_block = block;
            }
            match last_tape {
                Some(lt) if frame >= lt + (3.0 * hz) as u64 => break frame,
                None if frame >= (10.0 * hz) as u64 => break frame,
                _ => {}
            }
        }
        if !step(&mut m, &mut h, &mut audio) {
            break frame;
        }
        frame += 1;
    };
    m.set_access_tracking(true);
    let _ = m.take_access_map();
    if s.profile {
        m.set_perf(Some(PerfConfig { profile: true, ..Default::default() }));
        let _ = m.take_perf_frames();
    }
    let start_image = snapshot(&m);
    let mut prev = start_image.clone();
    let mut flags = vec![0u8; 65536];
    let mut first_x = vec![u32::MAX; 65536];
    let mut last_w = vec![u32::MAX; 65536];
    let mut tracks: Vec<Track> = (0x4000..0x10000usize).map(|a| Track { start: prev[a], ..Default::default() }).collect();
    let mut screen_delta = Vec::new();
    let mut hot = s.profile.then(HotAcc::default);
    let mut f: u32 = 0;
    loop {
        if s.max_frames.is_some_and(|mx| frame >= mx) {
            break;
        }
        if !step(&mut m, &mut h, &mut audio) {
            break;
        }
        frame += 1;
        let map = m.take_access_map();
        for (a, &v) in map.iter().enumerate() {
            if v == 0 {
                continue;
            }
            flags[a] |= v;
            if v & X != 0 && first_x[a] == u32::MAX {
                first_x[a] = f;
            }
            if v & W != 0 {
                last_w[a] = f;
            }
        }
        if let Some(hot) = hot.as_mut() {
            hot.add(&m.take_perf_frames());
        }
        let cur = snapshot(&m);
        let mut sd = 0u32;
        for a in 0x4000..0x5B00usize {
            if cur[a] != prev[a] {
                sd += 1;
            }
        }
        screen_delta.push(sd);
        for a in 0x5B00..0x10000usize {
            if cur[a] != prev[a] {
                let t = &mut tracks[a - 0x4000];
                if !t.busy {
                    if t.changes.len() >= TRACK_CAP {
                        t.busy = true;
                        t.changes = Vec::new();
                    } else {
                        t.changes.push((f, cur[a]));
                    }
                }
            }
        }
        prev = cur;
        f += 1;
    }
    m.set_access_tracking(false);
    m.set_perf(None);
    let marks = h
        .markers()
        .iter()
        .filter(|mk| mk.pos.frame >= start)
        .map(|mk| Mark { frame: mk.pos.frame - start, kind: mk.kind, label: mk.label.clone() })
        .collect();
    Ok(Collected {
        model: r.model,
        label: r.label.clone(),
        hz,
        start,
        frames: f as u64,
        flags,
        first_x,
        last_w,
        start_image,
        image: prev,
        tracks,
        screen_delta,
        marks,
        hot,
        host_ms: t0.elapsed().as_millis() as u64,
    })
}
