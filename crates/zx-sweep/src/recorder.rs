//! What [`crate::run::play`] records, one frame at a time, so that other
//! drivers can use the sweep's run loop and classifier: the robot
//! playtester (crates/zx-playtest, docs/studio/S5.md) drives the machine
//! with its own input policies and detectors, and still gets a [`Trace`]
//! that [`crate::classify::classify_trace`] reads.
//!
//! A driver calls, per frame:
//!
//! 1. [`Recorder::before_frame`]: the phase (loading or the play clock),
//!    whether a player should press now and how long the screen has been
//!    still;
//! 2. its own input, then [`Recorder::pressed`] when a new press started;
//! 3. `run_frame`;
//! 4. [`Recorder::after_frame`], until it says stop;
//!
//! then [`Recorder::finish`] with the presses made. `play` is exactly
//! this with the sweep's random bot.

use std::collections::HashSet;
use std::time::Instant;

use zx::Machine;

use crate::bot::Press;
use crate::image::Image;
use crate::ocr::{self, Sign};
use crate::run::{Log, MAX_SIGNS, Media, Regs, SAMPLE, Sample, Settings, Trace, blank, ranges, screen_hash};

/// What a driver should do this frame ([`Recorder::before_frame`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    /// Frames run so far (the frame about to run is `frame + 1`).
    pub frame: u64,
    /// A player should play now: the play clock has started (and the
    /// tape is not playing a later load), a "stop the tape" prompt was
    /// seen, or a tape has not started for a while. When false, a player
    /// lets go of everything.
    pub play: bool,
    /// Frames the screen has been still (since the last change, or since
    /// loading ended).
    pub still: u64,
    /// Loading (tapes: the tape is active, or was in the last few
    /// seconds).
    pub loading: bool,
}

/// The sweep's per-frame recording. See the module documentation.
pub struct Recorder {
    tr: Trace,
    media: Media,
    hz: f64,
    quiet: u64,
    play_total: u64,
    start_cap: u64,
    load_cap: u64,
    host_cap_s: f64,
    shots_at: Vec<(u64, String)>,
    t0: Instant,
    frame: u64,
    stopped_for: u64,
    last_block: usize,
    load_frames: u64,
    di_halt_run: u64,
    last_hash: u64,
    read_hash: u64,
    pending_press: Option<u64>,
    prev_kb: u32,
    stop_tape_seen: bool,
    /// The signs on the previous reading.
    shown: HashSet<String>,
    /// This frame's phase and screenshot (from `before_frame`).
    loading: bool,
    shot_now: bool,
}

impl Recorder {
    /// Start recording `m` (with its media loaded, or a program in place
    /// for `Media::Instant`).
    pub fn new(m: &mut Machine, media: Media, s: &Settings) -> Recorder {
        let hz = m.model().frame_hz();
        let sec = |x: f64| (x * hz).round() as u64;
        let tr = empty_trace(media, m);
        m.set_frame_skip(true);
        m.reset_input_probe();
        Recorder {
            tr,
            media,
            hz,
            quiet: sec(s.quiet_s),
            play_total: sec(s.play_s),
            start_cap: sec(s.start_cap_s),
            load_cap: sec(s.load_cap_s),
            host_cap_s: s.host_cap_s,
            shots_at: s.shots_at.iter().map(|&x| (sec(x), format!("{}s", x as u32))).collect(),
            t0: Instant::now(),
            frame: 0,
            stopped_for: 0,
            last_block: m.tape_summary().map_or(0, |t| t.current),
            load_frames: 0,
            di_halt_run: 0,
            last_hash: 0,
            read_hash: 0,
            pending_press: None,
            prev_kb: 0,
            stop_tape_seen: false,
            shown: HashSet::new(),
            loading: false,
            shot_now: false,
        }
    }

    fn sec(&self, x: f64) -> u64 {
        (x * self.hz).round() as u64
    }

    /// The trace so far.
    pub fn trace(&self) -> &Trace {
        &self.tr
    }

    /// Frames run so far.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Before running a frame: the phase, and whether a player should
    /// press (see [`Turn`]). Turns frame skipping off for a screenshot.
    pub fn before_frame(&mut self, m: &mut Machine) -> Turn {
        let media = self.media;
        let tr = &self.tr;
        // The phase: loading while the tape is active or was in the last
        // `quiet` frames (tapes only).
        let loading = media == Media::Tape && (tr.tape_started.is_none() || self.stopped_for < self.quiet);
        // The bot plays on the play clock, once the play clock has started
        // (also while a later load runs), at a "stop the tape" prompt, and
        // when the tape has not started for a while (a "press a key to
        // load" screen).
        // (Not while the tape plays: a player waits for a load.)
        let tape_playing = m.tape_summary().is_some_and(|t| t.playing);
        let want_bot = (tr.load_end.is_some() && !tape_playing)
            || self.stop_tape_seen
            || (media == Media::Tape && tr.tape_started.is_none() && self.frame >= self.sec(15.0));
        let want_bot =
            want_bot && (media != Media::Instant || self.frame >= 25) && (media != Media::Snapshot || self.frame >= 25);
        let still = self.frame.saturating_sub(tr.last_change.max(tr.load_end.unwrap_or(0)));
        let shot_now = !loading && self.shots_at.first().is_some_and(|(f, _)| tr.play_frames + 1 >= *f);
        m.set_frame_skip(!shot_now);
        self.loading = loading;
        self.shot_now = shot_now;
        Turn { frame: self.frame, play: want_bot, still, loading }
    }

    /// A player started a new press this frame (`turn` from
    /// `before_frame`): counted as answered if the screen changes within a
    /// second, when it had been still for a second or more.
    pub fn pressed(&mut self, turn: Turn) {
        if self.pending_press.is_none() && turn.still >= self.sec(1.0) {
            self.pending_press = Some(turn.frame);
        }
    }

    /// After running a frame: the tape, the phase, DI + HALT, and every
    /// `SAMPLE` frames a sample of the machine and the screen's text.
    /// Returns true when the run should stop (the play clock ran out, the
    /// tape never started, the load or host-time cap).
    pub fn after_frame(&mut self, m: &mut Machine, log: &mut Log) -> bool {
        let hz = self.hz;
        let loading = self.loading;
        self.frame += 1;
        let frame = self.frame;
        let tr = &mut self.tr;
        if self.shot_now {
            let (w, h) = m.framebuffer_size();
            let label = self.shots_at.remove(0).1;
            tr.shots.push((label, Image::from_frame(m.framebuffer(), w, h)));
        }

        // The tape.
        if let Some(t) = m.tape_summary() {
            tr.tape_blocks = t.blocks;
            let moved = t.current != self.last_block;
            self.last_block = t.current;
            if t.playing || moved {
                tr.tape_started.get_or_insert(frame);
                self.stopped_for = 0;
            } else {
                self.stopped_for += 1;
            }
        }
        if loading {
            if tr.tape_started.is_some() {
                self.load_frames += 1;
            }
        } else {
            tr.load_end.get_or_insert(frame);
            tr.play_frames += 1;
        }

        // DI + HALT.
        let c = m.cpu();
        if c.halted && !c.iff1 {
            self.di_halt_run += 1;
        } else {
            if self.di_halt_run >= 50 {
                tr.di_halts.push((frame - self.di_halt_run, self.di_halt_run));
            }
            self.di_halt_run = 0;
        }

        // Samples.
        if frame.is_multiple_of(SAMPLE) {
            let sec1 = (1.0 * hz).round() as u64;
            let scr = m.save_screen();
            let hash = screen_hash(&scr, m.border());
            if hash != self.last_hash {
                if !loading && tr.load_end.is_some_and(|le| frame > le) {
                    tr.changes += 1;
                }
                if let Some(p) = self.pending_press.take()
                    && frame - p <= sec1
                {
                    tr.responses += 1;
                }
                tr.last_change = frame;
                self.last_hash = hash;
            }
            if self.pending_press.is_some_and(|p| frame - p > sec1) {
                self.pending_press = None;
            }
            let c = m.cpu();
            let rom48 = crate::run::rom48_paged(m);
            let probe = m.input_probe();
            let kb = probe.keyboard_reads;
            let editor = rom48 && crate::run::editor_pc(c.pc) && c.iy == 0x5C3A && crate::run::in_editor(m);
            tr.samples.push(Sample {
                frame,
                play: !loading,
                hash,
                pc: c.pc,
                sp: c.sp,
                iff1: c.iff1,
                halted: c.halted,
                rom48,
                editor,
                tape_playing: m.tape_summary().is_some_and(|t| t.playing),
                kb_reads: kb.saturating_sub(self.prev_kb),
                err_nr: if rom48 { m.peek(0x5C3A) } else { 0xFF },
                ram_check: rom48 && (0x11DA..=0x11EF).contains(&c.pc),
                tape_block: m.tape_summary().map_or(0, |t| t.current as u32),
                wild: rom48 && (0x386E..0x3D00).contains(&c.pc) && (0x386Eu16..0x3D00).all(|a| m.peek(a) == 0xFF),
            });
            self.prev_kb = kb;
            // The screen's text (only when it changed).
            if hash != self.read_hash {
                self.read_hash = hash;
                let mut now = HashSet::new();
                for sign in ocr::signs(&ocr::screen_text(&scr)) {
                    if let Sign::StopTape(_) = sign {
                        self.stop_tape_seen = true;
                    }
                    let key = format!("{sign:?}");
                    if !self.shown.contains(&key) && tr.signs.len() < MAX_SIGNS {
                        tr.signs.push((frame, sign));
                    }
                    now.insert(key);
                }
                self.shown = now;
            }
            if let Some(log) = log.as_mut()
                && frame.is_multiple_of(hz as u64)
            {
                let t = m.tape_summary();
                log.push(format!(
                    "{:5.1}s {} pc {:04X} sp {:04X} iff {} halt {} rom48 {} ed {} tape {} kb {} play {} chg {} {}",
                    frame as f64 / hz,
                    if loading { "LOAD" } else { "PLAY" },
                    c.pc,
                    c.sp,
                    c.iff1 as u8,
                    c.halted as u8,
                    rom48 as u8,
                    editor as u8,
                    t.map(|t| format!("{}/{}{}", t.current, t.blocks, if t.playing { "p" } else { "" })).unwrap_or_default(),
                    probe.keyboard_reads,
                    tr.play_frames,
                    tr.changes,
                    ocr::readable(&ocr::screen_text(&scr)).join(" | ").chars().take(90).collect::<String>()
                ));
            }
        }

        // Stop?
        if tr.play_frames >= self.play_total {
            return true;
        }
        if self.media == Media::Tape && tr.tape_started.is_none() && frame >= self.start_cap {
            return true;
        }
        if self.load_frames >= self.load_cap {
            tr.cap_hit = true;
            return true;
        }
        if frame.is_multiple_of(64) && self.t0.elapsed().as_secs_f64() > self.host_cap_s {
            tr.host_cap_hit = true;
            return true;
        }
        false
    }

    /// The end of the run: one more frame with the access map on (what
    /// code runs now), the screen's text, the registers; `presses` are the
    /// player's presses, in order.
    pub fn finish(mut self, m: &mut Machine, presses: Vec<Press>) -> Trace {
        let mut frame = self.frame;
        let mut tr = self.tr;
        if self.di_halt_run >= 50 {
            tr.di_halts.push((frame - self.di_halt_run, self.di_halt_run));
        }
        tr.presses = presses;
        // The last frame again, with the access map on: what code runs now.
        m.set_frame_skip(false);
        m.set_access_tracking(true);
        m.run_frame();
        frame += 1;
        let map = m.take_access_map();
        m.set_access_tracking(false);
        tr.exec = ranges(&map, 4);
        // Missing screenshots (the run ended early): the end.
        let (w, h) = m.framebuffer_size();
        let end = Image::from_frame(m.framebuffer(), w, h);
        for (_, label) in self.shots_at.drain(..) {
            tr.shots.push((label, end.clone()));
        }
        tr.frames = frame;
        let c = m.cpu();
        tr.regs = Regs { pc: c.pc, sp: c.sp, iy: c.iy, i: c.i, im: c.im, iff1: c.iff1, halted: c.halted };
        let scr = m.save_screen();
        let lines = ocr::screen_text(&scr);
        for sign in ocr::signs(&lines) {
            if !self.shown.contains(&format!("{sign:?}")) && tr.signs.len() < MAX_SIGNS {
                tr.signs.push((frame, sign));
            }
        }
        tr.text = ocr::readable(&lines);
        tr.blank = blank(&scr);
        if let Some(t) = m.tape_summary() {
            tr.tape_block_end = t.current;
            tr.tape_playing_end = t.playing;
        }
        tr
    }
}

fn empty_trace(media: Media, m: &Machine) -> Trace {
    Trace {
        hz: m.model().frame_hz(),
        media,
        model: m.model(),
        frames: 0,
        tape_blocks: 0,
        tape_block_end: 0,
        tape_playing_end: false,
        tape_started: None,
        load_end: None,
        play_frames: 0,
        cap_hit: false,
        host_cap_hit: false,
        samples: Vec::new(),
        signs: Vec::new(),
        di_halts: Vec::new(),
        presses: Vec::new(),
        responses: 0,
        changes: 0,
        last_change: 0,
        regs: Regs::default(),
        exec: Vec::new(),
        text: Vec::new(),
        blank: false,
        rom_share: 0.0,
        shots: Vec::new(),
    }
}
