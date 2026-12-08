//! Whole-session time travel (docs/studio/S4.md).
//!
//! A [`History`] watches a [`zx::Machine`] being run and keeps what it
//! needs to put the machine back at any earlier point, exactly:
//!
//! * **inputs**: every change to the input registers (keys, joysticks,
//!   mouse) and the machine settings (options, CPU speed), stamped with
//!   the position where it happened;
//! * **keyframes**: a full machine state about once a second (and right
//!   after anything the inputs cannot describe: a reset, a poke, a quick
//!   load), stored as a compressed XOR delta against the previous one,
//!   with the exact tape position and the rest of [`zx::MachineExtras`];
//! * **markers**: loads, resets, breakpoint hits, deaths, for the timeline.
//!
//! Positions ([`Pos`]) count frames since the history began and
//! instructions into the frame. Seeking restores the nearest keyframe at or
//! before the target and replays the recorded inputs at full speed.
//! Running on from the past drops the old future, which is kept until the
//! next drop so an accidental resume can be undone.
//!
//! On top of seeking: reverse execution (reverse continue, step back,
//! step back over), "who last wrote this byte?", the writes to a byte and
//! "when did this byte become X?" ([`search`]), replay files for bug
//! reports ([`file`], `.fzr`) and RZX export ([`rzx`]).
//!
//! The machine passed to the recording calls must be the one being run;
//! the seeking and search calls replay on it (breakpoints may stay set:
//! a replay steps past them unless it is looking for them).

pub mod bot;
pub mod codec;
pub mod file;
mod history;
mod replay;
pub mod rzx;
pub mod search;
mod status;

use std::sync::Arc;

pub use bot::Bot;
pub use file::Replay;
pub use history::{History, Mode, Settings};
pub use rzx::RzxExport;
pub use search::{Hit, HitKind, Search, SearchKind, SearchOutcome};
pub use status::{HistoryStatus, MarkerInfo};

/// A place in the history: `frame` frames completed since the history
/// began, then `sub` instructions into the next frame (interrupts and
/// HALT cycles count as one each, as `Machine::instruction_count`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub frame: u64,
    pub sub: u64,
}

impl Pos {
    pub const fn frame(frame: u64) -> Pos {
        Pos { frame, sub: 0 }
    }

    pub const fn new(frame: u64, sub: u64) -> Pos {
        Pos { frame, sub }
    }

    /// "1:02.40" (frames at `hz`), with "+N" instructions when mid-frame.
    pub fn describe(self, hz: f64) -> String {
        let s = self.frame as f64 / hz.max(1.0);
        let m = (s / 60.0).floor();
        let mut t = format!("{}:{:05.2}", m as u64, s - m * 60.0);
        if self.sub > 0 {
            t.push_str(&format!(" +{} instr", self.sub));
        }
        t
    }
}

/// What a marker on the timeline stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkKind {
    /// A program was loaded (a new history segment starts here).
    Load,
    Reset,
    /// The machine was changed from outside: a poke, a cheat, a picture,
    /// an assembled routine, an option that needs a reset.
    Edit,
    /// A saved state was loaded (quick load, the AI designer's machine).
    Restore,
    /// Something changed the machine without telling the history (found
    /// by its counters): replay cannot cross this point backwards.
    Gap,
    /// A model change.
    Model,
    BreakpointHit,
    /// The game reported a death (Kit telemetry).
    Death,
    /// A replay file's hash did not match here.
    Diverged,
    /// Anything else a front end wants on the timeline.
    Note,
}

impl MarkKind {
    pub fn label(self) -> &'static str {
        match self {
            MarkKind::Load => "load",
            MarkKind::Reset => "reset",
            MarkKind::Edit => "edit",
            MarkKind::Restore => "state loaded",
            MarkKind::Gap => "gap",
            MarkKind::Model => "model change",
            MarkKind::BreakpointHit => "breakpoint",
            MarkKind::Death => "death",
            MarkKind::Diverged => "diverged",
            MarkKind::Note => "note",
        }
    }
}

/// A marker on the timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub pos: Pos,
    pub kind: MarkKind,
    pub label: String,
}

/// A file loaded into the machine, kept so that an earlier history
/// segment can be restored (its tape put back in the deck) and so that a
/// replay file can carry the tape the session reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub name: String,
    pub data: Arc<Vec<u8>>,
}

/// How a new history segment begins ([`History::begin`]).
#[derive(Clone, Debug)]
pub struct Origin {
    /// For the timeline ("game.tzx", "Reset", "Replay").
    pub label: String,
    /// What is in the tape deck from here on: `Keep` the deck as it was,
    /// `Insert` a tape (or another file to load again), `Empty` it.
    pub deck: Deck,
    /// The segment can be restored after a later load (false when its
    /// hardware cannot be put back: a peripheral was attached, a disk
    /// changed).
    pub restorable: bool,
}

#[derive(Clone, Debug)]
pub enum Deck {
    Keep,
    Insert(Media),
    Empty,
}

impl Origin {
    pub fn load(label: impl Into<String>, media: Option<Media>) -> Origin {
        Origin { label: label.into(), deck: media.map_or(Deck::Keep, Deck::Insert), restorable: true }
    }
}

/// Machine settings that are not part of a state but change what the
/// machine does: recorded when they change, put back when replaying.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub options: zx::Options,
    pub cpu_speed: u32,
}

impl Config {
    pub fn of(m: &zx::Machine) -> Config {
        Config { options: m.options().clone(), cpu_speed: m.cpu_speed() }
    }

    pub(crate) fn apply(&self, m: &mut zx::Machine) {
        if m.options() != &self.options {
            m.set_options(self.options.clone());
        }
        if m.cpu_speed() != self.cpu_speed {
            m.set_cpu_speed(self.cpu_speed);
        }
    }
}
