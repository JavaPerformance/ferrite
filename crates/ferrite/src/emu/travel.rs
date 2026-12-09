//! Whole-session time travel on the emulation thread (docs/studio/S4.md).
//!
//! The session history (crate zx-history) follows the machine while rewind
//! is on, except in netplay and while an RZX is being recorded. Holding
//! Rewind walks back through it; the timeline seeks in it; the debugger
//! steps and continues backwards through it; who-wrote searches replay it
//! with a write watch; replay files save and play it.
//!
//! Where the machine goes back in time:
//! * in play (no debugger window), running on from the past drops the old
//!   future (one level of "undo the drop" keeps it);
//! * with the debugger open, the machine follows the recording (its
//!   inputs, not the user's) until it reaches the end or the user takes
//!   over, so stepping forward again repeats what happened;
//! * a replay file is followed to its end the same way.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zx_history::{file, Hit, HitKind, History, HistoryStatus, MarkKind, Media, Mode, Origin, Pos, Search, SearchKind, SearchOutcome};

use super::{Command, DebugCmd, Emu, Event, Level, Status, TapeCmd, describe_stop};
use crate::config::Joystick;

/// Time travel commands (the timeline, the debugger, File menu).
#[derive(Clone, Debug, PartialEq)]
pub enum TravelCmd {
    /// Go to the start of this frame of the history (the timeline; sent
    /// repeatedly while dragging).
    Seek(u64),
    /// The timeline drag ended: in play, carry on from here.
    ScrubEnd,
    /// Carry on from here, dropping what came after (kept for one undo).
    TakeOver,
    /// Put back what the last carry-on dropped.
    UndoDrop,
    /// Back to the previous breakpoint or watchpoint hit.
    ReverseContinue,
    StepBack,
    StepBackOver,
    BackFrame,
    /// Back to the previous source line of this function or its callers,
    /// over calls (zxc projects; Alt+F10 in the Source tab).
    StepBackLineOver,
    /// Who last wrote the byte, its last writes, when it became a value.
    Search { kind: SearchKind, addr: u16 },
    ScreenWriter(u16),
    CancelSearch,
    /// Go to a search result (the instruction after the write).
    GoToHit(usize),
    SaveReplay(PathBuf),
    OpenReplay { name: String, data: Vec<u8> },
    ExportRzx(PathBuf),
    /// Forget the history (it starts again from here).
    Clear,
    /// S7: mark this moment on the timeline ("I just died"): a death
    /// marker the Study's cheat finder takes as an event.
    Mark(String),
    /// "Why did it crash?" (docs/studio/S8.md): explain, dismiss, go to
    /// a moment of the evidence.
    Crash(crate::crash::CrashCmd),
}

/// A search result, for the window.
#[derive(Clone, Debug, PartialEq)]
pub struct HitView {
    pub frame: u64,
    /// "0:12.34 (frame 617, T 12345)".
    pub when: String,
    /// What wrote: "LD (HL),A at $8012", "poke", "the tape loader"...
    pub what: String,
    pub pc: Option<u16>,
    pub old: u8,
    pub new: u8,
    /// file:line of the instruction (.fdbg).
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchView {
    pub screen_bank: Option<u8>,
    pub kind: SearchKind,
    pub addr: u16,
    pub done: bool,
    pub progress: f32,
    pub hits: Vec<HitView>,
    pub error: Option<String>,
}

/// What the timeline and the search window show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TravelStatus {
    /// The history follows the machine.
    pub on: bool,
    pub history: HistoryStatus,
    pub search: Option<SearchView>,
    /// A replay file being followed.
    pub replay_file: Option<String>,
    /// A job in progress (reverse continue, a search): label, share done.
    pub busy: Option<(String, f32)>,
    pub scrubbing: bool,
}

enum Job {
    Search { s: Search, back: Pos },
    Reverse { s: Search, back: Pos },
}

pub(super) struct Travel {
    pub h: History,
    job: Option<Job>,
    search: Option<SearchView>,
    hits: Vec<Hit>,
    replay_file: Option<String>,
    was_replaying: bool,
    /// Rewind was held: releasing it carries on from there.
    rewound: bool,
    scrubbing: bool,
    reported: Option<u64>,
    status: Option<Arc<TravelStatus>>,
    status_at: Instant,
    dirty: bool,
}

impl Travel {
    pub fn new() -> Travel {
        Travel {
            h: History::default(),
            job: None,
            search: None,
            hits: Vec::new(),
            replay_file: None,
            was_replaying: false,
            rewound: false,
            scrubbing: false,
            reported: None,
            status: None,
            status_at: Instant::now(),
            dirty: true,
        }
    }
}

/// A command that changes the machine in a way the inputs do not describe.
pub(super) enum Change {
    Reset(&'static str),
    Restore(&'static str),
    Model,
    Edit(&'static str),
    Hardware(&'static str),
    RewindReleased,
}

pub(super) struct Pending {
    change: Change,
    /// State hash, tape and RZX before; hardware before.
    before: (u64, String, String),
}

fn classify(cmd: &Command) -> Option<Change> {
    Some(match cmd {
        Command::Reset { .. } => Change::Reset("Reset"),
        Command::RestartTape(_) => Change::Reset("Tape restarted"),
        Command::Nmi => Change::Edit("NMI"),
        Command::QuickLoad { .. } => Change::Restore("Quick load"),
        Command::SetModel(_) => Change::Model,
        Command::SetCheat { .. } => Change::Edit("Cheat"),
        Command::PutScreen(_) => Change::Edit("Picture"),
        Command::Tape(t) => Change::Edit(match t {
            TapeCmd::Play => "Tape played",
            TapeCmd::Stop => "Tape stopped",
            TapeCmd::Rewind => "Tape rewound",
            TapeCmd::Seek(_) => "Tape moved",
            TapeCmd::Eject => "Tape ejected",
        }),
        Command::RzxStop => Change::Edit("RZX stopped"),
        Command::Periph(super::PeriphCmd::BetaSave { .. } | super::PeriphCmd::BetaSaveHold(_)) => return None,
        Command::Periph(_) => Change::Hardware("Peripheral changed"),
        Command::DiskInsert { .. } | Command::DiskInsertBlank(_) => Change::Hardware("Disk inserted"),
        Command::DiskEject(_) => Change::Hardware("Disk ejected"),
        Command::RemoveCustomRom => Change::Hardware("ROM changed"),
        #[cfg(feature = "ai")]
        Command::AiEnd(_) => Change::Restore("AI designer"),
        Command::Rewind(false) => Change::RewindReleased,
        _ => return None,
    })
}

impl Emu {
    /// The history may follow the machine now.
    pub(super) fn travel_on(&self) -> bool {
        self.settings.rewind
            && self.rewind_supported
            && self.net.is_none()
            && !self.machine.rzx_status().is_some_and(|s| s.recording)
    }

    /// There is a history to travel in.
    pub(super) fn travel_active(&self) -> bool {
        self.travel_on() && self.travel.h.is_recording() && self.travel.h.keyframe_count() > 0
    }

    /// Run `f` with the frame recorders of the debugger and the performance
    /// view off (a replay must not count twice), then put them back.
    pub(super) fn quiet<R>(&mut self, f: impl FnOnce(&mut Emu) -> R) -> R {
        self.machine.set_perf(None);
        // The debugger's profile is kept (a replay does not count in it).
        let profile = self.machine.take_profile();
        if self.access_on {
            self.machine.set_access_tracking(false);
            self.access_on = false;
        }
        if self.usage_on {
            self.machine.set_frame_usage(false);
            self.usage_on = false;
        }
        self.machine.cancel_step();
        self.src.engine.cancel_step(&mut self.machine);
        let r = f(self);
        self.machine.put_profile(profile);
        self.machine.set_frame_skip(false);
        self.apply_debug_view();
        self.apply_perf();
        if self.machine.model() != self.status.model {
            self.model_changed(self.machine.model());
        }
        self.travel.dirty = true;
        r
    }

    fn fingerprint(&self) -> (u64, String, String) {
        let m = &self.machine;
        (
            zx_history::codec::hash64(&m.save_state()),
            format!("{:?}{:?}", m.tape_summary(), m.rzx_status()),
            format!(
                "{:?}|{:X}|{}|{}|{:?}",
                m.disk_status(),
                m.rom_hash(),
                m.has_divmmc(),
                m.has_beta128(),
                (0..2).map(|s| m.divmmc_card(s).map(|c| c.0.len())).collect::<Vec<_>>()
            ),
        )
    }

    /// The machine's inputs back to the user's (after following a recording).
    fn travel_reset_inputs(&mut self) {
        self.machine.release_all_keys();
        for j in Joystick::ALL {
            if let Some(k) = j.kind() {
                self.machine.joystick(k, 0);
            }
        }
        self.keys_applied = 0;
        self.joy_applied = [0; 6];
        self.poll_inputs();
    }

    /// Carry on from where the machine is: the rest of the history is
    /// dropped (kept for one undo).
    fn travel_take_over(&mut self) {
        let had_future = self.travel.h.in_past();
        self.travel.h.take_over(&self.machine);
        self.travel.replay_file = None;
        self.travel.was_replaying = false;
        self.travel_reset_inputs();
        self.travel.h.before_run(&mut self.machine);
        if had_future {
            log::info!("time travel: carried on from {:?}, the rest kept for one undo", self.travel.h.position());
        }
        self.travel.dirty = true;
    }

    // ------------------------------------------------------------ frames

    /// Before a frame runs (run_frames).
    pub(super) fn travel_before_frame(&mut self) {
        if !self.travel_on() {
            if self.travel.h.is_recording() {
                self.travel.h.pause_recording();
                self.travel.dirty = true;
            }
            return;
        }
        if !self.travel.h.is_recording() {
            // Rewind switched on, netplay over, the first frame: a new start.
            let tape = self.machine.tape_summary().is_some();
            self.travel.h.begin(
                &self.machine,
                Origin { label: "Session".into(), deck: zx_history::Deck::Keep, restorable: !tape },
            );
            self.travel.dirty = true;
        }
        let replaying = self.travel.h.mode() == Mode::Replay && self.travel.h.in_past();
        if replaying && self.watch_debug.is_none() && self.travel.replay_file.is_none() {
            // Play mode: running on from the past drops the old future.
            self.travel_take_over();
        }
        self.travel.h.before_frame(&mut self.machine);
    }

    /// After a frame ran (or stopped early).
    pub(super) fn travel_after_frame(&mut self, breakpoint: bool) {
        if !self.travel.h.is_recording() || !self.travel_on() {
            return;
        }
        self.travel.h.after_run(&self.machine);
        self.crash.after_frame(&self.travel.h, &self.machine, self.src.engine.debug_info());
        if breakpoint {
            let label = self.machine.stop_reason().map_or_else(|| "Stop".to_string(), |r| describe_stop(&r));
            self.travel.h.mark(MarkKind::BreakpointHit, label);
        }
        let replaying = self.travel.h.mode() == Mode::Replay && self.travel.h.in_past();
        if self.travel.was_replaying && !replaying {
            if let Some(name) = self.travel.replay_file.take() {
                self.msg(Level::Info, format!("Replay {name} finished; you have control"));
            }
            self.travel_reset_inputs();
        }
        self.travel.was_replaying = replaying;
        if let Some(f) = self.travel.h.diverged()
            && self.travel.reported != Some(f)
        {
            self.travel.reported = Some(f);
            let at = Pos::frame(f).describe(self.travel.h.frame_hz());
            self.msg(Level::Warning, format!("The replay differs from the recording from frame {f} ({at})"));
        }
        if self.machine.frame_count().is_multiple_of(12) {
            self.travel.dirty = true;
        }
    }

    // ------------------------------------------------------------ commands

    /// Before a command is handled: what it may change.
    pub(super) fn travel_before_cmd(&mut self, cmd: &Command) -> Option<Pending> {
        if let Command::Travel(_) = cmd {
            return None;
        }
        let change = classify(cmd)?;
        if !self.travel.h.is_recording() && !matches!(change, Change::RewindReleased) {
            return None;
        }
        let before = if matches!(change, Change::RewindReleased) { Default::default() } else { self.fingerprint() };
        Some(Pending { change, before })
    }

    /// After it: a keyframe of what changed (and a marker).
    pub(super) fn travel_after_cmd(&mut self, p: Option<Pending>) {
        let Some(p) = p else { return };
        if let Change::RewindReleased = p.change {
            if std::mem::take(&mut self.travel.rewound) && self.travel.h.is_recording() {
                self.travel_take_over();
            }
            return;
        }
        if !self.travel.h.is_recording() {
            return;
        }
        let after = self.fingerprint();
        if after == p.before {
            return;
        }
        let m = &self.machine;
        match p.change {
            Change::Reset(l) => self.travel.h.note(m, MarkKind::Reset, l),
            Change::Restore(l) => self.travel.h.note(m, MarkKind::Restore, l),
            Change::Model => self.travel.h.note(m, MarkKind::Model, format!("Model: {}", m.model().name())),
            Change::Edit(l) => self.travel.h.note(m, MarkKind::Edit, l),
            Change::Hardware(l) if after.2 != p.before.2 => self.travel.h.hardware_changed(m, l),
            Change::Hardware(l) => self.travel.h.note(m, MarkKind::Edit, l),
            Change::RewindReleased => {}
        }
        self.travel.dirty = true;
    }

    /// A file was loaded (Command::LoadFile): a new history segment.
    pub(super) fn travel_loaded(&mut self, name: &str, data: &[u8], kind: zx::LoadKind) {
        if !self.travel_on() {
            return;
        }
        let m = &self.machine;
        let h = &mut self.travel.h;
        match kind {
            zx::LoadKind::Screen if h.is_recording() => h.note(m, MarkKind::Edit, name),
            zx::LoadKind::Screen => {}
            zx::LoadKind::Snapshot => {
                h.begin(m, Origin { label: name.into(), deck: zx_history::Deck::Keep, restorable: true })
            }
            zx::LoadKind::Tape | zx::LoadKind::Recording => {
                h.begin(m, Origin::load(name, Some(Media { name: name.into(), data: Arc::new(data.to_vec()) })))
            }
            // Disks, ROMs (and kinds to come): hardware a state does not hold.
            _ => h.hardware_changed(m, name),
        }
        self.travel.replay_file = None;
        self.travel.dirty = true;
    }

    // ------------------------------------------------------------ rewind

    /// Holding Rewind: back through the whole history. False when the
    /// history is not there (the old rewind buffer takes over).
    pub(super) fn travel_rewind_step(&mut self) -> bool {
        if !self.travel_active() {
            return false;
        }
        let frames = self.settings.rewind_speed.max(1) as u64;
        let r = self.quiet(|e| e.travel.h.rewind(&mut e.machine, frames));
        self.travel.rewound = true;
        match r {
            Ok(_) => {
                self.debug_stopped = false;
                self.travel_show(true);
            }
            Err(e) => self.msg(Level::Error, format!("Rewind failed: {e}")),
        }
        self.publish_status(false);
        true
    }

    /// One frame back (RewindFrame).
    pub(super) fn travel_rewind_frame(&mut self) -> bool {
        if !self.travel_active() {
            return false;
        }
        let r = self.quiet(|e| e.travel.h.rewind(&mut e.machine, 1));
        match r {
            Ok(_) => self.travel_show(true),
            Err(e) => self.msg(Level::Error, format!("Rewind failed: {e}")),
        }
        self.publish_status(true);
        true
    }

    /// The old rewind buffer is not needed while the history runs.
    pub(super) fn travel_replaces_rewind(&self) -> bool {
        self.travel_on() && self.travel.h.is_recording()
    }

    /// Show the machine's picture after a jump (its sound: silence).
    fn travel_show(&mut self, silence: bool) {
        self.audio_buf.clear();
        self.machine.take_audio(&mut self.audio_buf);
        if silence
            && let Some(a) = &self.audio
            && (a.queued_frames() as f64) < self.pacer.target_frames()
        {
            let len = self.audio_buf.len() / 2;
            self.push_silence(len);
        }
        self.publish_frame();
    }

    // ------------------------------------------------------------ debugger

    /// A debugger command; true when it was done here (reverse steps).
    pub(super) fn travel_debug(&mut self, d: &DebugCmd) -> bool {
        if !self.travel_active() {
            return false;
        }
        match d {
            DebugCmd::StepBack => {
                self.travel_back(TravelCmd::StepBack);
                true
            }
            DebugCmd::BackFrame => {
                self.travel_back(TravelCmd::BackFrame);
                true
            }
            DebugCmd::Run | DebugCmd::Step | DebugCmd::StepOver | DebugCmd::StepOut | DebugCmd::RunTo(_) => {
                self.travel.h.before_run(&mut self.machine);
                false
            }
            _ => false,
        }
    }

    /// After a debugger command: a step is followed, an edit noted.
    pub(super) fn travel_debug_after(&mut self, d: &DebugCmd) {
        if !self.travel.h.is_recording() || !self.travel_on() {
            return;
        }
        let m = &self.machine;
        match d {
            DebugCmd::Run | DebugCmd::Step => self.travel.h.after_run(m),
            DebugCmd::Poke(a, v) => self.travel.h.note(m, MarkKind::Edit, format!("Poke ${a:04X},${v:02X}")),
            DebugCmd::PokeBank(b, a, v) => {
                self.travel.h.note(m, MarkKind::Edit, format!("Poke bank {b} ${a:04X},${v:02X}"))
            }
            DebugCmd::Write(_) => self.travel.h.note(m, MarkKind::Edit, "Assembled code"),
            DebugCmd::SetPc(pc) => self.travel.h.note(m, MarkKind::Edit, format!("PC set to ${pc:04X}")),
            DebugCmd::Call(a) => self.travel.h.note(m, MarkKind::Edit, format!("Call ${a:04X}")),
            _ => {}
        }
        self.travel.dirty = true;
    }

    /// The Source tab's step back by line (None: not here).
    pub(super) fn travel_step_back_line(&mut self) -> Option<Result<(), String>> {
        if !self.travel_active() {
            return None;
        }
        let r = self.quiet(|e| e.step_back_line_in_history());
        if r.is_ok() {
            self.debug_stopped = true;
            let pc = self.machine.cpu().pc;
            self.src.stop =
                Some(zxdb::Stop { kind: zxdb::StopKind::Step, pc, at: self.src.engine.location(pc), mid_line: false });
            self.travel_show(false);
        }
        Some(r)
    }

    fn step_back_line_in_history(&mut self) -> Result<(), String> {
        let here = self.travel.h.position();
        let pc = self.machine.cpu().pc;
        let from = self.src.engine.location(pc);
        let sp = self.machine.cpu().sp;
        let start = self.travel.h.start();
        let mut f = here.frame;
        // Up to ten seconds back.
        for _ in 0..500 {
            if Pos::frame(f) < start {
                break;
            }
            let n = if f == here.frame { here.sub } else { self.travel.h.frame_length(&mut self.machine, f)? };
            if n > 0 {
                self.travel.h.seek(&mut self.machine, Pos::frame(f))?;
                let base = self.machine.instruction_count();
                if let Some(k) = self.src.engine.last_statement_before(&mut self.machine, base + n, from.as_ref(), sp) {
                    self.travel.h.seek(&mut self.machine, Pos::new(f, k - base))?;
                    return Ok(());
                }
            }
            if f == 0 {
                break;
            }
            f -= 1;
        }
        self.travel.h.seek(&mut self.machine, here)?;
        Err("No earlier source line in the last ten seconds of the history".into())
    }

    /// Back by source line, over calls: lines in functions this one called
    /// (a deeper stack) are passed over.
    fn step_back_line_over_in_history(&mut self) -> Result<(), String> {
        let here = self.travel.h.position();
        let sp0 = self.machine.cpu().sp;
        for _ in 0..200 {
            if let Err(e) = self.step_back_line_in_history() {
                self.travel.h.seek(&mut self.machine, here)?;
                return Err(e);
            }
            if self.machine.cpu().sp >= sp0 {
                return Ok(());
            }
        }
        self.travel.h.seek(&mut self.machine, here)?;
        Err("No earlier source line of this function in reach (200 lines back)".into())
    }

    fn travel_back(&mut self, what: TravelCmd) {
        let r = self.quiet(|e| {
            let (h, m) = (&mut e.travel.h, &mut e.machine);
            match what {
                TravelCmd::StepBack => h.step_back(m),
                TravelCmd::StepBackOver => h.step_back_over(m),
                _ => h.back_frame(m),
            }
        });
        match r {
            Ok(_) => {
                self.debug_stopped = true;
                self.src.stop = None;
                self.travel_show(false);
            }
            Err(e) => self.msg(Level::Warning, e),
        }
        self.publish_status(true);
    }

    // ------------------------------------------------------------ the commands

    pub(super) fn travel_cmd(&mut self, c: TravelCmd) {
        let active = self.travel_active();
        match c {
            TravelCmd::Crash(c) if active => self.crash_cmd(c),
            TravelCmd::Seek(f) if active => {
                let r = self.quiet(|e| e.travel.h.seek(&mut e.machine, Pos::frame(f)));
                if let Err(e) = r {
                    self.msg(Level::Warning, e);
                }
                self.travel.scrubbing = true;
                if self.watch_debug.is_some() {
                    self.debug_stopped = true;
                    self.src.stop = None;
                }
                self.travel_show(false);
            }
            TravelCmd::ScrubEnd => {
                self.travel.scrubbing = false;
                if active && self.watch_debug.is_none() && self.travel.replay_file.is_none() {
                    self.travel_take_over();
                }
            }
            TravelCmd::TakeOver if active => {
                if self.travel.replay_file.is_some() {
                    self.msg(Level::Info, "Replay stopped; you have control");
                }
                self.travel_take_over();
            }
            TravelCmd::UndoDrop if active => match self.travel.h.undo_drop() {
                Some(end) => {
                    let r = self.quiet(|e| e.travel.h.seek(&mut e.machine, end));
                    match r {
                        Ok(p) => {
                            let at = p.describe(self.travel.h.frame_hz());
                            self.msg(Level::Info, format!("The dropped part is back (to {at})"));
                        }
                        Err(e) => self.msg(Level::Error, e),
                    }
                    self.travel_show(false);
                }
                None => self.msg(Level::Warning, "Nothing was dropped"),
            },
            TravelCmd::ReverseContinue if active => {
                let back = self.travel.h.position();
                match self.travel.h.search(&self.machine, SearchKind::Stop, 0) {
                    Ok(s) => self.travel.job = Some(Job::Reverse { s, back }),
                    Err(e) => self.msg(Level::Warning, e),
                }
            }
            TravelCmd::StepBack | TravelCmd::StepBackOver | TravelCmd::BackFrame if active => self.travel_back(c),
            TravelCmd::StepBackLineOver if active => {
                let r = self.quiet(|e| e.step_back_line_over_in_history());
                match r {
                    Ok(()) => {
                        self.debug_stopped = true;
                        let pc = self.machine.cpu().pc;
                        self.src.stop = Some(zxdb::Stop {
                            kind: zxdb::StopKind::Step,
                            pc,
                            at: self.src.engine.location(pc),
                            mid_line: false,
                        });
                        self.travel_show(false);
                    }
                    Err(e) => self.msg(Level::Warning, e),
                }
            }
            c @ (TravelCmd::Search { .. } | TravelCmd::ScreenWriter(_)) if active => {
                let back = self.travel.h.position();
                let screen_bank = if let TravelCmd::ScreenWriter(offset) = c { self.machine.displayed_screen_byte(offset).map(|(b,_)| b) } else { None };
                let (kind, addr, search) = match c {
                    TravelCmd::Search { kind, addr } => (kind, addr, self.travel.h.search(&self.machine, kind, addr)),
                    TravelCmd::ScreenWriter(offset) => (SearchKind::LastWrite, 0x4000u16.saturating_add(offset), self.travel.h.screen_writer(&self.machine, offset)),
                    _ => unreachable!(),
                };
                match search {
                    Ok(s) => {
                        self.travel.search =
                            Some(SearchView { screen_bank, kind, addr, done: false, progress: 0.0, hits: Vec::new(), error: None });
                        self.travel.hits.clear();
                        self.travel.job = Some(Job::Search { s, back });
                    }
                    Err(e) => {
                        self.travel.search = Some(SearchView {
                            screen_bank, kind,
                            addr,
                            done: true,
                            progress: 1.0,
                            hits: Vec::new(),
                            error: Some(e),
                        })
                    }
                }
            }
            TravelCmd::CancelSearch => {
                if let Some(job) = self.travel.job.take() {
                    let (Job::Search { back, .. } | Job::Reverse { back, .. }) = job;
                    let _ = self.quiet(|e| {
                        e.machine.set_write_watch(&[]);
                        e.travel.h.seek(&mut e.machine, back)
                    });
                    self.travel_show(false);
                }
                if let Some(s) = &mut self.travel.search
                    && !s.done
                {
                    s.done = true;
                    s.error = Some("Cancelled".into());
                }
            }
            TravelCmd::GoToHit(i) if active => {
                let Some(hit) = self.travel.hits.get(i).cloned() else { return };
                let r = self.quiet(|e| e.travel.h.locate_write(&mut e.machine, &hit));
                match r {
                    Ok(_) => {
                        self.debug_stopped = true;
                        self.src.stop = None;
                    }
                    Err(e) => self.msg(Level::Warning, e),
                }
                self.travel_show(false);
            }
            TravelCmd::SaveReplay(path) if active => {
                let creator = format!("Ferrite {}", env!("CARGO_PKG_VERSION"));
                match self.travel.h.save_replay(&self.machine, &creator) {
                    Ok(data) => match std::fs::write(&path, &data) {
                        Ok(()) => {
                            self.msg(Level::Info, format!("Replay saved to {} ({} KB)", path.display(), data.len() / 1024))
                        }
                        Err(e) => self.msg(Level::Error, format!("{}: {e}", path.display())),
                    },
                    Err(e) => self.msg(Level::Error, format!("Cannot save a replay: {e}")),
                }
            }
            TravelCmd::OpenReplay { name, data } => self.travel_open_replay(&name, &data),
            TravelCmd::ExportRzx(path) if active => {
                let r = self.quiet(|e| e.travel.h.export_rzx(&mut e.machine, ""));
                match r {
                    Ok(x) => match std::fs::write(&path, &x.data) {
                        Ok(()) => {
                            let mut text = format!("RZX exported to {} ({} frames)", path.display(), x.frames);
                            for n in &x.notes {
                                text.push_str("\n");
                                text.push_str(n);
                            }
                            // (Re-anchored where it differed: the RZX is right either way.)
                            let level = Level::Info;
                            self.msg(level, text);
                        }
                        Err(e) => self.msg(Level::Error, format!("{}: {e}", path.display())),
                    },
                    Err(e) => self.msg(Level::Error, format!("Cannot export an RZX: {e}")),
                }
                self.travel_show(false);
            }
            TravelCmd::Mark(label) if active => {
                self.travel.h.mark(MarkKind::Death, label);
                self.msg(Level::Info, "Marked this moment on the timeline (the Study's cheat finder uses it)");
            }
            TravelCmd::Clear => {
                self.travel.h.clear();
                self.travel.job = None;
                self.travel.replay_file = None;
            }
            _ => self.msg(Level::Warning, "Time travel is not available now (Rewind is off, or netplay)"),
        }
        self.travel.dirty = true;
        self.publish_status(true);
    }

    fn travel_open_replay(&mut self, name: &str, data: &[u8]) {
        if self.net.is_some() {
            self.msg(Level::Warning, "Replays can't be played during netplay");
            return;
        }
        if !self.settings.rewind || !self.rewind_supported {
            self.msg(Level::Warning, "Replays need Rewind on (Machine menu)");
            return;
        }
        let r = match file::parse(data) {
            Ok(r) => r,
            Err(e) => {
                self.msg(Level::Error, format!("{name}: {e}"));
                return;
            }
        };
        if self.machine.rzx_status().is_some() {
            self.machine.rzx_stop();
        }
        let res = self.quiet(|e| e.travel.h.play_replay(&mut e.machine, &r));
        match res {
            Ok(()) => {
                self.travel.replay_file = Some(name.to_string());
                self.travel.was_replaying = true;
                self.travel.reported = None;
                self.debug_stopped = false;
                self.paused = false;
                self.cheats.clear();
                self.status.cheat_file = None;
                let secs = r.seconds();
                self.msg(
                    Level::Info,
                    format!(
                        "Playing replay {name} ({}:{:02}); your input is ignored until it ends (Take over to play)",
                        secs as u64 / 60,
                        secs as u64 % 60
                    ),
                );
                self.travel_show(false);
            }
            Err(e) => self.msg(Level::Error, format!("{name}: {e}")),
        }
    }

    // ------------------------------------------------------------ jobs

    /// A search is running or the timeline is being dragged: the machine waits.
    pub(super) fn travel_busy(&self) -> bool {
        self.travel.job.is_some() || self.travel.scrubbing
    }

    /// A slice of the running search (about 20 ms).
    pub(super) fn travel_work(&mut self) {
        let Some(job) = self.travel.job.take() else {
            // Scrubbing: wait for the next position.
            self.publish_status(false);
            self.wait(0.005);
            return;
        };
        let (mut s, back, reverse) = match job {
            Job::Search { s, back } => (s, back, false),
            Job::Reverse { s, back } => (s, back, true),
        };
        let r = self.quiet(|e| e.travel.h.search_step(&mut e.machine, &mut s, Duration::from_millis(20)));
        match r {
            Ok(SearchOutcome::Progress(p)) => {
                if let Some(v) = &mut self.travel.search
                    && !reverse
                {
                    v.progress = p;
                }
                self.travel.job = Some(if reverse { Job::Reverse { s, back } } else { Job::Search { s, back } });
            }
            Ok(SearchOutcome::Done(hits)) if reverse => {
                let target = hits.first().map(|h| (h.pos, h.kind.clone()));
                let r = self.quiet(|e| e.travel.h.seek(&mut e.machine, target.as_ref().map_or(back, |t| t.0)));
                match (target, r) {
                    (Some((_, HitKind::Stop(reason))), Ok(_)) => {
                        self.debug_stopped = true;
                        self.src.stop = None;
                        self.shared.event(Event::DebugStop(reason));
                    }
                    (_, Err(e)) => self.msg(Level::Error, e),
                    _ => {
                        self.debug_stopped = true;
                        self.msg(Level::Info, "No earlier breakpoint or watchpoint hit in the history");
                    }
                }
                self.travel_show(false);
            }
            Ok(SearchOutcome::Done(hits)) => {
                let views: Vec<HitView> = hits.iter().map(|h| self.hit_view(h)).collect();
                self.travel.hits = hits;
                if let Some(v) = &mut self.travel.search {
                    v.done = true;
                    v.progress = 1.0;
                    v.hits = views;
                }
                let _ = self.quiet(|e| e.travel.h.seek(&mut e.machine, back));
                self.travel_show(false);
            }
            Err(e) => {
                self.machine.set_write_watch(&[]);
                let _ = self.quiet(|em| em.travel.h.seek(&mut em.machine, back));
                if let Some(v) = &mut self.travel.search {
                    v.done = true;
                    v.error = Some(e.clone());
                }
                if reverse {
                    self.msg(Level::Error, format!("Reverse continue failed: {e}"));
                }
                self.travel_show(false);
            }
        }
        self.travel.dirty = true;
        self.publish_status(true);
    }

    fn hit_view(&self, h: &Hit) -> HitView {
        let hz = self.travel.h.frame_hz();
        let mut when = h.pos.describe(hz);
        when.push_str(&format!(" (frame {}", h.pos.frame));
        if matches!(h.kind, HitKind::Cpu | HitKind::Machine) {
            when.push_str(&format!(", T {}", h.t));
        }
        when.push(')');
        let (what, pc, source) = match &h.kind {
            HitKind::Cpu => {
                let text = if self.machine.mapped_ram_bank(h.pc) == h.pc_bank {
                    self.machine.disassemble(h.pc).0
                } else {
                    "Instruction".into()
                };
                let bank = h.pc_bank.map(|b| format!(" (bank {b})")).unwrap_or_default();
                let source = self.src.engine.debug_info().and_then(|d| {
                    let paged = h.pc >= 0xC000 && !self.machine.model().is_48k_class();
                    let addr = zxc_debug::Addr { addr: h.pc, page: if paged { u16::from(h.pc_bank?) } else { 0 } };
                    d.describe(addr)
                });
                (format!("{text} at ${:04X}{bank}", h.pc), Some(h.pc), source)
            }
            HitKind::Machine => ("The tape loader (instant load)".to_string(), None, None),
            HitKind::Outside(_, label) => (format!("{label} (from outside the program)"), None, None),
            HitKind::Load(label) => (format!("Unchanged since \"{label}\" began"), None, None),
            HitKind::Stop(r) => (r.as_ref().map_or_else(|| "Stop".to_string(), describe_stop), None, None),
            HitKind::Turbo => ("Changed in this frame at turbo speed (the instruction is not known)".to_string(), None, None),
        };
        HitView { frame: h.pos.frame, when, what, pc, old: h.old, new: h.new, source }
    }

    // ------------------------------------------------------------ status

    /// For `Status::travel` (rebuilt a few times a second, or when asked).
    /// "Why did it crash?": the walk-back runs on this history, quietly;
    /// a moment of its evidence is a seek, stopped there.
    fn crash_cmd(&mut self, c: crate::crash::CrashCmd) {
        if let crate::crash::CrashCmd::GoTo { frame, sub } = c {
            let r = self.quiet(|e| e.travel.h.seek(&mut e.machine, Pos { frame, sub }));
            match r {
                Ok(_) => {
                    self.debug_stopped = true;
                    self.src.stop = None;
                }
                Err(e) => self.msg(Level::Warning, e),
            }
            self.travel_show(false);
            return;
        }
        let debug = self.src.engine.debug_info().cloned();
        let explain = matches!(c, crate::crash::CrashCmd::Explain { .. });
        self.quiet(|e| e.crash.command(&mut e.travel.h, &mut e.machine, debug.as_ref(), &c));
        if explain {
            // Held at the crash, where the walk-back left the machine.
            self.debug_stopped = true;
            self.src.stop = None;
        }
        self.travel_show(false);
    }

    pub(super) fn travel_status(&mut self, force: bool) -> Option<Arc<TravelStatus>> {
        let t = &mut self.travel;
        let due = force || t.dirty || t.status_at.elapsed() >= Duration::from_millis(250);
        if !due && t.status.is_some() {
            return t.status.clone();
        }
        if !t.dirty && t.status.is_some() && t.status_at.elapsed() < Duration::from_millis(250) {
            return t.status.clone();
        }
        t.dirty = false;
        t.status_at = Instant::now();
        let busy = t.job.as_ref().map(|j| match j {
            Job::Search { s, .. } => ("Searching the history".to_string(), s.progress()),
            Job::Reverse { s, .. } => ("Reverse continue".to_string(), s.progress()),
        });
        let st = TravelStatus {
            on: self.settings.rewind && self.rewind_supported && self.net.is_none(),
            history: t.h.status(),
            search: t.search.clone(),
            replay_file: t.replay_file.clone(),
            busy,
            scrubbing: t.scrubbing,
        };
        if t.status.as_deref() != Some(&st) {
            t.status = Some(Arc::new(st));
        }
        t.status.clone()
    }
}

/// Put the time travel status into `Status` (and the rewind figures, from
/// the history when it runs).
pub(super) fn travel_fill(s: &mut Status, t: Option<Arc<TravelStatus>>) {
    if let Some(t) = &t
        && t.history.recording
    {
        s.rewind_seconds = ((t.history.pos.frame.saturating_sub(t.history.start)) as f64 / t.history.frame_hz.max(1.0)) as f32;
        s.rewind_mb = t.history.bytes as f32 / (1024.0 * 1024.0);
    }
    s.travel = t;
}

#[cfg(test)]
#[path = "travel_tests.rs"]
mod travel_tests;
