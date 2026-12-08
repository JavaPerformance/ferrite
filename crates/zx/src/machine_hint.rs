//! Which machine a tape is best on: the clues a frontend uses to switch a
//! 16K/48K to a 128K-family machine (or a TC2048) before loading a tape,
//! and how sure they are ([`TapeVerdict::confidence`], a calibrated
//! probability; see `MACHINE_CHOICE.md` beside this crate's `Cargo.toml`).
//!
//! In order ([`TapeClues::decide`]):
//!
//! 1. Explicit and certain (100 %): the TZX hardware block (0x33), then
//!    the game project the tape belongs to (the frontend passes it in).
//!    Each can also *veto* (0 %): a hardware block or a project that runs
//!    on the 48K.
//! 2. A TOSEC-style machine tag in the file name: "(128K)", "(48K-128K)",
//!    "(+2A-+3)" ... (98 %), or a "(48K)" / "(16K)" veto (2 %).
//! 3. Evidence from running it, two trials in parallel, 3000 frames each
//!    with ENTER, SPACE, 0 and 1 pressed in turn every 250 frames from
//!    frame 500:
//!    * [`trial_run`]: on a 128K started in 128 BASIC (so the program sees
//!      a real 128K): the AY audible for 25 frames or more, or RAM banks 1,
//!      3, 4 or 6 written. Special paging through $1FFD points to the +2A,
//!      Timex screen modes through port $FF to the TC2048; ULAplus palette
//!      writes are reported (an option, not a machine). A program that
//!      locks the paging with a bank paged in has crashed: nothing counts.
//!    * [`probe_48k`]: on a 48K, the program's own look for a 128K: a
//!      $7FFD write (the 128K's decoding) with a bank or the second screen,
//!      or any access to the AY's ports ($FFFD, $BFFD). A write that only
//!      locks the paging or picks a ROM is "128K-aware" only.
//! 4. The code on the tape ([`CodeScan`]): AY register writes (`LD BC,$FFFD`
//!    with an `OUT (C),r` within 10 bytes, and `LD BC,$BFFD` + `OUT` or
//!    `LD B,$BF`); 128K paging (`LD BC,$7FFD` + `OUT`, or both
//!    `LD A,($5B5C)` and `LD ($5B5C),A`); $1FFD writes. Paging or $1FFD
//!    code alone is never enough to switch by itself (`firm: false`): the
//!    Game Kit's 48K builds page, 48K games lock the paging.
//! 5. Otherwise the 48K stays. The 16K is never chosen by guessing.
//!
//! Steps 3 and 4 give a probability from [`CALIBRATION`], measured per
//! combination of the four signals on a TOSEC collection with the tags as
//! the answer key.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use zx_tape::{HardwareInfo, Tape};

use crate::files::{self, FileKind};
use crate::tape_start::{
    machine_tags, DOES_NOT_RUN, FAMILY_128, PENTAGON, PLUS2, PLUS2A_PLUS3, USES_IT, ZX128, ZX128_SPANISH, ZX16, ZX48,
    ZX48_ISSUE1,
};
use crate::option_hint::{
    hardware_options, name_options, option_hints, scan_options, OptionHint, Peripheral, PortSignals, DEVICES, DEVICE_AY,
    DEVICE_COVOX, DEVICE_FULLER, DEVICE_MOUSE, DEVICE_SPECDRUM, DEVICE_TURBOSOUND, DEVICE_TURBOSOUND_VOICE, DEVICE_ULAPLUS,
    DEVICE_ULAPLUS_PROBE,
};
use crate::{Key, Machine, Model, Options, Tape128Mode};

/// Why a machine was chosen (or kept).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClueReason {
    /// TZX hardware info: a 128K-family machine "uses its special features".
    HardwareUses128k,
    /// TZX hardware info: the 48K "does not run" it.
    HardwareNot48k,
    /// TZX hardware info: only 128K-family machines run it.
    HardwareOnly128k,
    /// TZX hardware info: the 16K/48K runs it, no 128K uses its features.
    HardwareRuns48k,
    /// The game project's `best` (ferrite-game.toml).
    ProjectBest,
    /// The game project runs only on 128K-family machines.
    Project128k,
    /// The game project runs on the 48K and has no 128K `best`.
    ProjectRuns48k,
    /// A "(128K)"-style tag in the file name.
    Name128k,
    /// A "(48K-128K)" tag: runs on both, the 128K has the extras.
    Name48k128k,
    /// A "(48K)" or "(16K)" tag.
    Name48k,
    /// Trial run: the AY played.
    TrialAy,
    /// Trial run: RAM banks 1, 3, 4 or 6 were written.
    TrialBanks,
    /// Trial run: special paging through $1FFD.
    TrialSpecialPaging,
    /// Trial run: Timex screen modes through port $FF.
    TrialTimex,
    /// 48K probe: the program paged (or tried to page) the 128K's memory.
    ProbePaging,
    /// 48K probe: the program looked for the AY.
    ProbeAy,
    /// Code on the tape writes the AY's registers.
    CodeAy,
    /// Code on the tape pages the 128K's memory.
    CodePaging,
    /// Code on the tape writes the +2A/+3's port $1FFD.
    CodePlus3,
    /// A "(16K)" tag.
    Name16k,
    /// A "(TC2048)" tag.
    NameTimex,
    /// The library record (ZXDB) names the machine.
    LibraryRecord,
    /// The library record names a 16K/48K.
    LibraryRecord48k,
    /// 48K probe: the program locked the 128K's paging or picked a ROM
    /// only ("128K-aware"; not evidence).
    ProbeAware,
    /// Writes a 128K takes as $7FFD that are not paging: another port
    /// partially decoded (`OUT ($FD),A` with A < $80; not evidence).
    StrayPaging,
    /// Trial run: ULAplus palette writes (turn the option on).
    TrialUlaplus,
    /// Trial run: the program crashed (locked the paging with a bank paged
    /// in); the run does not count.
    TrialWild,
    /// The trials stopped at the time budget.
    TrialCutShort,
    /// A snapshot names its machine.
    FormatSnapshot,
    /// An input recording's snapshot names its machine.
    FormatRecording,
    /// A +3 disk.
    FormatDisk,
    /// A TR-DOS disk (Beta 128: the Pentagon's).
    FormatTrDos,
    /// A ROM image: its size gives the machine.
    FormatRom,
    /// A screen picture: any Spectrum.
    FormatScreen,
}

impl ClueReason {
    /// For a message: "Switched to 128K: {describe}".
    pub fn describe(self) -> &'static str {
        match self {
            ClueReason::HardwareUses128k => "this tape uses the 128K's features (TZX hardware info)",
            ClueReason::HardwareNot48k => "this tape does not run on the 48K (TZX hardware info)",
            ClueReason::HardwareOnly128k => "this tape lists only 128K machines (TZX hardware info)",
            ClueReason::HardwareRuns48k => "this tape runs on the 48K (TZX hardware info)",
            ClueReason::ProjectBest => "its game project is best on it (best in ferrite-game.toml)",
            ClueReason::Project128k => "its game project runs only on 128K machines (ferrite-game.toml)",
            ClueReason::ProjectRuns48k => "its game project runs on the 48K (ferrite-game.toml)",
            ClueReason::Name128k => "its file name marks it as a 128K title",
            ClueReason::Name48k128k => "its file name says (48K-128K): it supports the 128K, which usually has the extras",
            ClueReason::Name48k => "its file name marks it as a 48K title",
            ClueReason::TrialAy => "the game played the AY sound chip in a test run",
            ClueReason::TrialBanks => "the game used the 128K's extra memory in a test run",
            ClueReason::TrialSpecialPaging => "the game used the +2A/+3's special paging in a test run",
            ClueReason::TrialTimex => "the game used the Timex screen modes in a test run",
            ClueReason::ProbePaging => "on a 48K, the game tried to page the 128K's memory",
            ClueReason::ProbeAy => "on a 48K, the game looked for the AY sound chip",
            ClueReason::CodeAy => "the tape's code drives the AY sound chip",
            ClueReason::CodePaging => "the tape's code pages the 128K's memory",
            ClueReason::CodePlus3 => "the tape's code writes the +2A/+3's port $1FFD",
            ClueReason::Name16k => "its file name marks it as a 16K title",
            ClueReason::NameTimex => "its file name marks it as a Timex TC2048 title",
            ClueReason::LibraryRecord => "the library record (ZXDB) names this machine",
            ClueReason::LibraryRecord48k => "the library record (ZXDB) names a 48K",
            ClueReason::ProbeAware => "on a 48K, the game only locked the 128K's paging (128K-aware)",
            ClueReason::StrayPaging => "the game writes a port that a 128K takes as its paging port, by accident",
            ClueReason::TrialUlaplus => "the game wrote the ULAplus palette in a test run",
            ClueReason::TrialWild => "the game crashed in the 128K test run, which does not count",
            ClueReason::TrialCutShort => "the test runs stopped at the time limit",
            ClueReason::FormatSnapshot => "the snapshot names its machine",
            ClueReason::FormatRecording => "the recording's snapshot names its machine",
            ClueReason::FormatDisk => "a +3 disk",
            ClueReason::FormatTrDos => "a TR-DOS disk (Beta 128)",
            ClueReason::FormatRom => "the ROM image's size gives the machine",
            ClueReason::FormatScreen => "a screen picture fits any Spectrum",
        }
    }
}

/// One clue's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clue {
    /// Better on this machine (a 128K-family model, or the TC2048).
    Better(Model, ClueReason),
    /// It runs on the 16K/48K: keep it (a veto for the later clues).
    Stay(ClueReason),
}

impl Clue {
    /// A game project's clue: `better`, the 128K-family machine its tape
    /// should get (zx-pack's `Manifest::better_on_128k`), else a veto;
    /// `best` says whether the manifest names a `best`.
    pub fn project(better: Option<Model>, best: bool) -> Clue {
        match better {
            Some(m) if best => Clue::Better(m, ClueReason::ProjectBest),
            Some(m) => Clue::Better(m, ClueReason::Project128k),
            None => Clue::Stay(ClueReason::ProjectRuns48k),
        }
    }
}

/// What the code on a tape writes to machine-specific ports (see the
/// module documentation for the patterns).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CodeScan {
    pub ay: bool,
    pub paging: bool,
    pub plus3: bool,
    /// Hardware options (option_hint.rs): TurboSound's chip select,
    /// ULAplus's ports, the Kempston mouse's X and Y ports.
    pub turbosound: bool,
    pub ulaplus: bool,
    pub mouse: bool,
}

/// The static clues of a tape ([`tape_clues`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TapeClues {
    /// The TZX hardware block, when it says something about the 16K/48K
    /// or the 128K family.
    pub hardware: Option<Clue>,
    /// A TOSEC machine tag in the file name (or the zip member's).
    pub name: Option<Clue>,
    pub code: CodeScan,
    /// The hardware options the TZX hardware block names, with its info
    /// (0 runs, 1 uses, 2 runs but does not use, 3 does not run) and
    /// the device it named.
    pub hardware_options: Vec<(Peripheral, u8, &'static str)>,
    /// The hardware options tags in the file name name.
    pub name_options: Vec<(Peripheral, String)>,
}

/// How a tape uses the AY sound chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AyUse {
    /// Not known: no trial ran and its code shows nothing.
    Unknown,
    /// No sign of it.
    None,
    /// It touches the AY (looks for it on a 48K, a little sound, or code
    /// that writes its registers) but played no music in the test run.
    Probes,
    /// It played the AY in the 128K test run (25 frames or more).
    Plays,
}

impl AyUse {
    pub fn id(self) -> &'static str {
        match self {
            AyUse::Unknown => "unknown",
            AyUse::None => "none",
            AyUse::Probes => "probes",
            AyUse::Plays => "plays",
        }
    }
}

/// Hardware a trial saw used that is not a 128K: options or other
/// machines, reported (never a switch by themselves).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    /// ULAplus palette writes: the ULAplus option shows its colours.
    pub ulaplus: bool,
    /// Timex screen modes through port $FF. Not trusted alone: a 16K and
    /// an untagged 48K tape of 600 measured did it too.
    pub timex: bool,
    /// The +2A/+3's special paging through $1FFD.
    pub special_paging: bool,
}

/// One piece of evidence.
#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    pub kind: ClueReason,
    /// The machine it points to (a 16K/48K for a veto).
    pub machine: Model,
    /// For people: "the AY was audible in 412 of 3000 frames of a test run
    /// on a 128K".
    pub detail: String,
    /// What it says on its own: the probability of `machine` it gives
    /// alone (1 for certain metadata, the calibrated value for a measured
    /// signal); 0 for a note that does not count.
    pub weight: f32,
}

/// The candidates an [`Assessment`] scores: the +2 counts as a 128K, the
/// +3 as a +2A.
pub const CANDIDATES: [Model; 6] = [
    Model::Spectrum16k,
    Model::Spectrum48k,
    Model::Spectrum128k,
    Model::SpectrumPlus2A,
    Model::Pentagon128,
    Model::TimexTc2048,
];

fn slot(m: Model) -> usize {
    match m {
        Model::Spectrum16k => 0,
        Model::Spectrum48k => 1,
        Model::Spectrum128k | Model::SpectrumPlus2 => 2,
        Model::SpectrumPlus2A | Model::SpectrumPlus3 => 3,
        Model::Pentagon128 => 4,
        Model::TimexTc2048 => 5,
    }
}

/// Which machine a file is best on, how sure, and why ([`assess`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Assessment {
    /// The best machine (a +2 or +3 only when a clue names it).
    pub best: Model,
    /// Its probability (`score(best)`).
    pub confidence: f32,
    /// A probability for each of [`CANDIDATES`] (they add up to 1).
    pub scores: [(Model, f32); 6],
    /// Explicit metadata decided (the file's format, the TZX hardware
    /// block, the project, the library record).
    pub certain: bool,
    /// Metadata or a name tag decided the machine: it needed no trials
    /// (they may still run, for the hardware options).
    pub explicit: bool,
    /// False when only paging or $1FFD code points past the 48K: never a
    /// switch by itself.
    pub firm: bool,
    /// The evidence, explicit first, then the trials and the code scan,
    /// then notes (weight 0).
    pub evidence: Vec<Evidence>,
    pub ay: AyUse,
    pub extras: Extras,
    /// The trials, when they ran.
    pub trial: Option<TrialRun>,
    pub probe: Option<Probe48>,
    /// The hardware options the tape uses (option_hint.rs), strongest
    /// first: only those with evidence.
    pub options: Vec<OptionHint>,
}

impl Assessment {
    /// An assessment of `best` with probability `confidence` (the rest on
    /// the 48K, or the 128K when `best` is a 16K/48K), nothing else known:
    /// for frontends' tests.
    pub fn new(best: Model, confidence: f32) -> Assessment {
        let mut scores = [0f32; 6];
        scores[slot(best)] = confidence;
        let other = if slot(best) <= 1 { 2 } else { 1 };
        scores[other] += 1.0 - confidence;
        let mut a = assessment(scores, false, true, Vec::new(), AyUse::Unknown, Extras::default(), None, None);
        a.best = best;
        a.confidence = confidence;
        a
    }

    /// A tape's assessment (not one certain from a file format).
    pub fn is_tape(&self) -> bool {
        !self.evidence.iter().any(|e| {
            matches!(
                e.kind,
                ClueReason::FormatSnapshot
                    | ClueReason::FormatRecording
                    | ClueReason::FormatDisk
                    | ClueReason::FormatTrDos
                    | ClueReason::FormatRom
                    | ClueReason::FormatScreen
            )
        })
    }

    /// The probability of `m`'s candidate (the +2 is a 128K, the +3 a +2A).
    pub fn score(&self, m: Model) -> f32 {
        self.scores[slot(m)].1
    }

    /// The probability that a 128K-family machine (128K, +2A/+3,
    /// Pentagon) is better than a 16K/48K.
    pub fn better_on_128k(&self) -> f32 {
        self.scores[2].1 + self.scores[3].1 + self.scores[4].1
    }

    /// The kinds of the evidence that counts (weight above 0).
    pub fn reasons(&self) -> Vec<ClueReason> {
        self.evidence.iter().filter(|e| e.weight > 0.0).map(|e| e.kind).collect()
    }

    /// The reasons for `best`, for a message ("this tape uses ...; ...").
    pub fn why(&self) -> String {
        let best = slot(self.best);
        let why: Vec<&str> =
            self.evidence.iter().filter(|e| e.weight > 0.0 && slot(e.machine) == best).map(|e| e.kind.describe()).collect();
        if why.is_empty() {
            if best <= 1 { "nothing on it needs more than a 48K".into() } else { "the evidence together".into() }
        } else {
            why.join("; ")
        }
    }

    /// "128K, 97 %" (the percentage rounded down, so 99.6 % is not 100).
    pub fn headline(&self) -> String {
        format!("{}, {} %", short_name(self.best), (self.confidence * 100.0).floor() as u32)
    }

    /// "128K, 97 %: the game played the AY sound chip in a test run; ...".
    pub fn summary(&self) -> String {
        format!("{}: {}", self.headline(), self.why())
    }
}

/// "ZX Spectrum 128K" -> "128K", "Pentagon 128" stays.
pub fn short_name(m: Model) -> &'static str {
    let n = m.name();
    n.strip_prefix("ZX Spectrum ").unwrap_or(n)
}

/// P(better on a 128K) for each combination of the five measured signals
/// ([`signals`]). Measured by `tests/machine_hint.rs`'s `measure` on a
/// TOSEC collection; see MACHINE_CHOICE.md beside this crate's Cargo.toml.
pub const CALIBRATION: [f32; 32] = [
    0.07, 0.76, 0.55, 0.76, 0.65, 0.93, 0.66, 0.93, 0.67, 0.82, 0.67, 0.82, 0.67, 0.96, 0.67, 0.96, //
    0.33, 0.76, 0.83, 0.83, 0.72, 0.93, 0.83, 0.93, 0.90, 0.90, 0.90, 0.90, 0.90, 0.96, 0.91, 0.98,
];
/// The signals' bits in a [`CALIBRATION`] index.
pub const SIGNAL_TRIAL_AY: usize = 1;
pub const SIGNAL_TRIAL_PAGING: usize = 2;
pub const SIGNAL_PROBE: usize = 4;
pub const SIGNAL_CODE_AY: usize = 8;
pub const SIGNAL_CODE_PAGING: usize = 16;

/// The [`CALIBRATION`] index of what the trials and the code scan saw:
/// the 128K trial heard the AY play (1) or saw the extra RAM or special
/// paging used (2), the 48K probe fired (4), AY code (8), paging code
/// (16). A crashed trial counts for nothing.
pub fn signals(trial: Option<&TrialRun>, probe: Option<&Probe48>, code: CodeScan) -> usize {
    let trial = trial.filter(|t| !t.wild);
    let mut i = 0;
    if trial.is_some_and(|t| t.ay_frames >= MIN_FRAMES) {
        i |= SIGNAL_TRIAL_AY;
    }
    if trial.is_some_and(|t| t.banks != 0 || t.special_paging) {
        i |= SIGNAL_TRIAL_PAGING;
    }
    if probe.is_some_and(|p| p.fired()) {
        i |= SIGNAL_PROBE;
    }
    if code.ay {
        i |= SIGNAL_CODE_AY;
    }
    if code.paging {
        i |= SIGNAL_CODE_PAGING;
    }
    i
}
/// A machine tag in the file name.
pub const NAME_TAG: f32 = 0.98;

/// The tape inside `data` (unzipped as `Machine::load_file` would on
/// `model`) and its static clues. None when it is not a tape.
pub fn tape_clues(name: &str, data: &[u8], model: Model) -> Option<TapeClues> {
    let (inner_name, inner) = match files::unzip(data, !model.is_48k_class()) {
        Some(Ok((n, d))) => (n, d),
        Some(Err(_)) => return None,
        None => (name.to_string(), data.to_vec()),
    };
    if files::detect(&inner_name, &inner) != Some(FileKind::Tape) {
        return None;
    }
    let tape = Tape::from_bytes(&inner, &inner_name).ok()?;
    let blocks: Vec<&[u8]> = (0..tape.blocks().len()).filter_map(|i| tape.block_data(i)).collect();
    let mut name_options = name_options(name);
    if name_options.is_empty() {
        name_options = crate::option_hint::name_options(&inner_name);
    }
    Some(TapeClues {
        hardware: hardware_clue(tape.hardware()),
        name: name_clue(name).or_else(|| name_clue(&inner_name)),
        code: scan_code(&blocks),
        hardware_options: hardware_options(tape.hardware()),
        name_options,
    })
}

impl TapeClues {
    /// The clues that decide without running anything: the hardware
    /// block, `project` (the game project the tape belongs to), the name
    /// tag. Some: the trials are not needed.
    pub fn explicit(&self, project: Option<Clue>) -> Option<Clue> {
        self.hardware.or(project).or(self.name)
    }

    /// The whole decision (module documentation): `outside` as in
    /// [`TapeClues::explicit`] (the project, else the library record), the
    /// trials if they ran (one cut short by its deadline counts with what
    /// it saw).
    pub fn decide(&self, outside: Option<Clue>, trial: Option<&TrialRun>, probe: Option<&Probe48>) -> Assessment {
        let mut ev = Vec::new();
        let mut scores = [0f32; 6];
        let mut firm = true;
        let mut certain = false;
        let from_name = self.hardware.is_none() && outside.is_none();
        let trial = trial.filter(|t| t.frames > 0);
        let probe = probe.filter(|p| p.frames > 0);
        match self.explicit(outside) {
            Some(Clue::Better(model, reason)) => {
                let p = if from_name { NAME_TAG } else { 1.0 };
                scores[slot(model)] = p;
                scores[1] += 1.0 - p;
                certain = !from_name;
                ev.push(Evidence { kind: reason, machine: model, detail: reason.describe().into(), weight: p });
            }
            Some(Clue::Stay(reason)) => {
                let model = if reason == ClueReason::Name16k { Model::Spectrum16k } else { Model::Spectrum48k };
                let p = if from_name { NAME_TAG } else { 1.0 };
                scores[slot(model)] = p;
                scores[if model == Model::Spectrum16k { 1 } else { 2 }] += 1.0 - p;
                certain = !from_name;
                ev.push(Evidence { kind: reason, machine: model, detail: reason.describe().into(), weight: p });
            }
            None => {
                let index = signals(trial, probe, self.code);
                let special = trial.is_some_and(|t| !t.wild && t.special_paging);
                let target = if special { Model::SpectrumPlus2A } else { Model::Spectrum128k };
                let p = CALIBRATION[index];
                scores[slot(target)] = p;
                scores[1] = 1.0 - p;
                firm = index & !SIGNAL_CODE_PAGING != 0;
                let mut push = |bit: usize, kind: ClueReason, machine: Model, detail: String| {
                    if index & bit != 0 {
                        ev.push(Evidence { kind, machine, detail, weight: CALIBRATION[bit] });
                    }
                };
                if let Some(t) = trial {
                    let detail = format!("the AY was audible in {} of {} frames of a test run on a 128K", t.ay_frames, t.frames);
                    push(SIGNAL_TRIAL_AY, ClueReason::TrialAy, Model::Spectrum128k, detail);
                    if special {
                        let detail = "a test run switched on the +2A/+3's special paging ($1FFD)".into();
                        push(SIGNAL_TRIAL_PAGING, ClueReason::TrialSpecialPaging, target, detail);
                    } else {
                        let banks: Vec<String> = (0..8).filter(|b| t.banks & 1 << b != 0).map(|b| b.to_string()).collect();
                        let detail = format!("a test run on a 128K wrote its extra RAM (bank {})", banks.join(", "));
                        push(SIGNAL_TRIAL_PAGING, ClueReason::TrialBanks, target, detail);
                    }
                }
                if let Some(pr) = probe {
                    let detail = if pr.ay_access != 0 {
                        format!("on a 48K, the game accessed the AY's ports {} times", pr.ay_access)
                    } else {
                        let values: Vec<String> = (0..64).filter(|v| pr.paging_values & 1 << v != 0).map(|v| format!("${v:02X}")).collect();
                        format!(
                            "on a 48K, the game paged with $7FFD: {} writes with a bank in {} frames (values {})",
                            pr.paging_banks,
                            pr.paging_frames,
                            values.join(", ")
                        )
                    };
                    push(SIGNAL_PROBE, pr.reason(), Model::Spectrum128k, detail);
                }
                let detail = "the tape's code writes the AY's registers (LD BC,$FFFD ... OUT (C))".into();
                push(SIGNAL_CODE_AY, ClueReason::CodeAy, Model::Spectrum128k, detail);
                let detail = "the tape's code writes the 128K's paging port $7FFD".into();
                push(SIGNAL_CODE_PAGING, ClueReason::CodePaging, Model::Spectrum128k, detail);
            }
        }
        // Notes: they do not count, but say what was seen.
        let note = |kind: ClueReason, machine: Model, detail: String| Evidence { kind, machine, detail, weight: 0.0 };
        if self.code.plus3 {
            ev.push(note(ClueReason::CodePlus3, Model::SpectrumPlus2A, "the tape's code writes the +2A/+3's port $1FFD".into()));
        }
        if let Some(p) = probe.filter(|p| !p.fired() && p.paging_any != 0) {
            let detail = format!("on a 48K, the game wrote $7FFD {} times without a bank (locking the paging: 128K-aware)", p.paging_any);
            ev.push(note(ClueReason::ProbeAware, Model::Spectrum48k, detail));
        }
        let stray = probe.map_or((0, 0), |p| (p.paging_stray, p.stray_port));
        let stray = if stray.0 == 0 { trial.filter(|t| !t.wild).map_or((0, 0), |t| (t.stray, t.stray_port)) } else { stray };
        if stray.0 != 0 {
            let port = stray.1;
            let detail = format!(
                "the game wrote ${port:04X} and the like {} times: a 128K takes it as its paging port $7FFD (A15 and A1 low), \
                 but it is another port, not paging",
                stray.0
            );
            ev.push(note(ClueReason::StrayPaging, Model::Spectrum48k, detail));
        }
        let mut extras = Extras::default();
        if let Some(t) = trial {
            if t.wild {
                ev.push(note(ClueReason::TrialWild, Model::Spectrum48k, ClueReason::TrialWild.describe().into()));
            } else {
                extras = Extras { ulaplus: t.ulaplus(), timex: t.timex_frames >= MIN_FRAMES, special_paging: t.special_paging };
            }
        }
        if extras.timex {
            let detail = "the game set Timex screen modes through port $FF in a test run (not trusted alone)".into();
            ev.push(note(ClueReason::TrialTimex, Model::TimexTc2048, detail));
        }
        if extras.ulaplus {
            let detail = format!("the game wrote {} ULAplus palette entries in a test run: turn on ULAplus", trial.map_or(0, |t| t.ulaplus_writes));
            ev.push(note(ClueReason::TrialUlaplus, Model::Spectrum48k, detail));
        }
        let ran = [trial.map(|t| (t.frames, t.complete)), probe.map(|p| (p.frames, p.complete))];
        if let Some(frames) = ran.iter().flatten().filter(|r| !r.1).map(|r| r.0).min() {
            let detail = format!("the test runs stopped at the time limit ({frames} of {TRIAL_FRAMES} frames)");
            ev.push(note(ClueReason::TrialCutShort, Model::Spectrum48k, detail));
        }
        let heard = trial.is_some_and(|t| !t.wild && t.ay_frames >= MIN_FRAMES);
        let touched = probe.is_some_and(|p| p.ay_access != 0) || trial.is_some_and(|t| !t.wild && t.ay_frames != 0) || self.code.ay;
        let ay = if heard {
            AyUse::Plays
        } else if touched {
            AyUse::Probes
        } else if trial.is_some() || probe.is_some() {
            AyUse::None
        } else {
            AyUse::Unknown
        };
        let mut a = assessment(scores, certain, firm, ev, ay, extras, trial.copied(), probe.copied());
        a.explicit = self.explicit(outside).is_some();
        let project = matches!(
            outside,
            Some(Clue::Better(_, ClueReason::ProjectBest | ClueReason::Project128k) | Clue::Stay(ClueReason::ProjectRuns48k))
        );
        let c = self.code;
        a.options = option_hints(
            &self.hardware_options,
            &self.name_options,
            (c.turbosound, c.ulaplus, c.mouse),
            trial.filter(|t| !t.wild).map(|t| &t.ports),
            probe.map(|p| &p.ports),
            project,
        );
        a
    }
}

/// The best candidate (a tie keeps the 48K), and the model a clue named
/// for it (a +2, a +3) where there is one.
fn assessment(
    scores: [f32; 6],
    certain: bool,
    firm: bool,
    evidence: Vec<Evidence>,
    ay: AyUse,
    extras: Extras,
    trial: Option<TrialRun>,
    probe: Option<Probe48>,
) -> Assessment {
    let mut best = 1;
    for (i, &p) in scores.iter().enumerate() {
        if p > scores[best] {
            best = i;
        }
    }
    let model = evidence.iter().find(|e| e.weight > 0.0 && slot(e.machine) == best).map_or(CANDIDATES[best], |e| e.machine);
    Assessment {
        best: model,
        confidence: scores[best],
        scores: std::array::from_fn(|i| (CANDIDATES[i], scores[i])),
        certain,
        explicit: certain,
        firm,
        evidence,
        ay,
        extras,
        trial,
        probe,
        options: Vec::new(),
    }
}

// ------------------------------------------------------------ the clues

/// TZX ID -> model, in the order a 128K-family machine is preferred.
const MODELS_128: [(u8, Model); 5] = [
    (ZX128, Model::Spectrum128k),
    (ZX128_SPANISH, Model::Spectrum128k),
    (PLUS2, Model::SpectrumPlus2),
    (PLUS2A_PLUS3, Model::SpectrumPlus2A),
    (PENTAGON, Model::Pentagon128),
];

/// The hardware block's answer (computers only).
fn hardware_clue(hw: &[HardwareInfo]) -> Option<Clue> {
    let computers: Vec<(u8, u8)> = hw.iter().filter(|h| h.hw_type == 0).map(|h| (h.hw_id, h.info)).collect();
    let info = |id: u8| computers.iter().find(|c| c.0 == id).map(|c| c.1);
    if let Some(&(_, m)) = MODELS_128.iter().find(|(id, _)| info(*id) == Some(USES_IT)) {
        return Some(Clue::Better(m, ClueReason::HardwareUses128k));
    }
    // A 128K-family machine it runs on (listed), the 128K if none is listed.
    let any_128 = computers.iter().any(|c| FAMILY_128.contains(&c.0));
    let runs_128 = MODELS_128.iter().find(|(id, _)| info(*id).is_some_and(|i| i != DOES_NOT_RUN)).map(|&(_, m)| m);
    let k48 = [ZX48, ZX48_ISSUE1].iter().find_map(|&id| info(id));
    if k48 == Some(DOES_NOT_RUN) {
        return match (runs_128, any_128) {
            (Some(m), _) => Some(Clue::Better(m, ClueReason::HardwareNot48k)),
            (None, false) => Some(Clue::Better(Model::Spectrum128k, ClueReason::HardwareNot48k)),
            // Neither runs it: made for some other machine.
            (None, true) => None,
        };
    }
    let runs_48 = [ZX16, ZX48, ZX48_ISSUE1].iter().any(|&id| info(id).is_some_and(|i| i != DOES_NOT_RUN));
    if runs_48 {
        return Some(Clue::Stay(ClueReason::HardwareRuns48k));
    }
    runs_128.map(|m| Clue::Better(m, ClueReason::HardwareOnly128k))
}

/// A TOSEC machine tag: one with a 128K-family machine gives it (the
/// 128K first, then the +2, the +2A/+2B, the +3, the Pentagon or
/// Scorpion); one of only "16K"/"48K" keeps the 48K.
fn name_clue(name: &str) -> Option<Clue> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_uppercase();
    if base.contains("(TC2048)") {
        return Some(Clue::Better(Model::TimexTc2048, ClueReason::NameTimex));
    }
    let tags = machine_tags(name);
    for tag in &tags {
        let has = |m: &str| tag.iter().any(|t| t == m);
        let model = if has("128K") {
            Model::Spectrum128k
        } else if has("+2") {
            Model::SpectrumPlus2
        } else if has("+2A") || has("+2B") {
            Model::SpectrumPlus2A
        } else if has("+3") {
            Model::SpectrumPlus3
        } else if tag.iter().any(|t| t.starts_with("PENTAGON") || t == "SCORPION") {
            Model::Pentagon128
        } else {
            continue;
        };
        let reason = if has("16K") || has("48K") { ClueReason::Name48k128k } else { ClueReason::Name128k };
        return Some(Clue::Better(model, reason));
    }
    if tags.is_empty() {
        None
    } else if tags.iter().all(|t| t.iter().all(|m| m == "16K")) {
        Some(Clue::Stay(ClueReason::Name16k))
    } else {
        Some(Clue::Stay(ClueReason::Name48k))
    }
}

/// `OUT (C),r` is ED 41/49/51/59/61/69/79.
fn is_out_c(w: &[u8]) -> bool {
    w[0] == 0xED && matches!(w[1], 0x41 | 0x49 | 0x51 | 0x59 | 0x61 | 0x69 | 0x79)
}

/// `pattern` (3 bytes) followed within 10 bytes by an `OUT (C),r`.
fn near_out(d: &[u8], pattern: [u8; 3]) -> bool {
    (0..d.len().saturating_sub(2)).any(|i| {
        d[i..i + 3] == pattern && {
            let w = &d[i + 3..(i + 13).min(d.len())];
            w.windows(2).any(is_out_c)
        }
    })
}

fn contains(d: &[u8], pattern: &[u8]) -> bool {
    d.windows(pattern.len()).any(|w| w == pattern)
}

/// The static code scan over every block's bytes.
pub(crate) fn scan_code(blocks: &[&[u8]]) -> CodeScan {
    let any = |f: &dyn Fn(&[u8]) -> bool| blocks.iter().any(|d| f(d));
    let ay_select = any(&|d| near_out(d, [0x01, 0xFD, 0xFF]));
    let ay_data = any(&|d| near_out(d, [0x01, 0xFD, 0xBF]) || contains(d, &[0x06, 0xBF]));
    let paging = any(&|d| near_out(d, [0x01, 0xFD, 0x7F]))
        || (any(&|d| contains(d, &[0x3A, 0x5C, 0x5B])) && any(&|d| contains(d, &[0x32, 0x5C, 0x5B])));
    let (turbosound, ulaplus, mouse) = scan_options(blocks, near_out);
    CodeScan { ay: ay_select && ay_data, paging, plus3: any(&|d| near_out(d, [0x01, 0xFD, 0x1F])), turbosound, ulaplus, mouse }
}

// ------------------------------------------------------------ trial run

/// Frames a trial run lasts after the tape is inserted (60 s emulated).
pub const TRIAL_FRAMES: u32 = 3000;
/// Frames of AY sound (or Timex screen mode) that count as using it.
const MIN_FRAMES: u32 = 25;
/// ULAplus palette entries written that count.
const MIN_ULAPLUS: u32 = 8;
/// The RAM banks watched: the 128K's extra memory, without bank 7 (128
/// BASIC's workspace changes it for every tape).
const BANKS: [u8; 4] = [1, 3, 4, 6];

/// The 48K BASIC ROM's `OUT (C),A` of the OUT command and `IN A,(C)` of
/// the IN function: there the ROM runs the program's own BASIC.
const BASIC_OUT: u16 = 0x1E7D;
const BASIC_IN: u16 = 0x34AB;

/// Machine-specific port accesses seen on the bus (recorded while a trial
/// runs). Only the program's count, never the ROM's: the instruction is
/// in RAM (on a 128K in 128 BASIC, not the ROM's routines at $5B00), or
/// it is BASIC's OUT command or IN function (`OUT 32765,17`). The one
/// exception: the 128K ROM paging the RAM disk's banks (1, 3, 4, 6) for
/// a 128 BASIC program (`SAVE !`, `LOAD !`), which is the program's doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PortUse {
    /// The 128K ROM's paging routines live at $5B00-$5BFF (a 128K started
    /// in 128 BASIC): accesses from there are the system's.
    pub system_5b00: bool,
    /// A $1FFD write (+2A/+3 decoding, high byte $1F) with special paging
    /// (bit 0) on.
    pub special_paging: bool,
    /// The last value written to the Timex SCLD port ($xxFF).
    pub scld: u8,
    ulaplus_register: u8,
    /// ULAplus palette entries written ($FF3B with a palette register).
    pub ulaplus_palette: u32,
    /// A $7FFD write that locked the paging with a bank or the second
    /// screen paged in: no program does that on purpose (one locks to look
    /// like a 48K: bank 0, screen 5); a crashed one writes such values.
    /// (Any source, any port the 128K decodes as $7FFD.)
    pub wild_paging: bool,
    /// Deliberate paging: the program's writes to $7FFD at its full
    /// address (high byte $7F, A1 low) of a sensible value (bits 6 and 7
    /// clear, not locking a bank in). However many: a copy between banks
    /// pages back and forth thousands of times a frame.
    pub paging: u32,
    /// Of those, with a bank or the second screen (`v & 0x0F`).
    pub paging_banks: u32,
    /// The values written deliberately (bit n: value n).
    pub paging_values: u64,
    /// Frames with deliberate paging writes.
    pub paging_frames: u32,
    /// The 128K ROM paged a RAM disk bank in (not its start-up memory
    /// clear below $0100).
    pub ram_disk: u32,
    /// The program's other writes that a 128K takes as $7FFD (A15 and A1
    /// low): Ultimate's `OUT ($FD),A` with A < $80 writes $7EFD, $5E50...
    /// a partial-decoding accident, not paging.
    pub paging_stray: u32,
    /// The lowest stray port (for the evidence).
    pub stray_port: u16,
    /// Deliberate AY accesses: the program's register selects (OUT $FFFD
    /// of 0-15), and its data writes ($BFFD) and reads (IN $FFFD) after
    /// one. (`OUT ($FD),A` of $BF writes $BFFD without a select.)
    pub ay_access: u32,
    ay_selected: bool,
    frame_paged: bool,
    /// The hardware options' ports ([`PortSignals`]), with the values the
    /// DACs were written (bit n: value n) and this frame's devices (bit n:
    /// `PortSignals::device(n)`).
    pub signals: PortSignals,
    specdrum_values: [u64; 4],
    covox_values: [u64; 4],
    mouse_axes: u8,
    frame_devices: u16,
    /// TurboSound: the second AY is selected, and its register.
    chip2: bool,
    chip2_register: u8,
    /// ULAplus palette registers written (bit n: entry n).
    ulaplus_entries: u64,
}

impl PortUse {
    /// The access comes from the program (see the type).
    fn program(&self, pc: u16, rom48: bool) -> bool {
        if pc < 0x4000 {
            rom48 && (pc == BASIC_OUT || pc == BASIC_IN)
        } else {
            !(self.system_5b00 && (0x5B00..0x5C00).contains(&pc))
        }
    }

    /// `port` and `value` were written by the instruction at `pc` (`rom48`:
    /// the 48K BASIC ROM is paged in).
    pub(crate) fn write(&mut self, port: u16, value: u8, pc: u16, rom48: bool) {
        if port & 0x8002 == 0 {
            self.wild_paging |= value & 0x20 != 0 && value & 0x0F != 0;
        }
        if !self.program(pc, rom48) {
            if port == 0x7FFD && pc >= 0x0100 && BANKS.contains(&(value & 7)) {
                self.ram_disk += 1;
            }
            return;
        }
        if port & 0x8002 == 0 {
            let wild = value & 0x20 != 0 && value & 0x0F != 0;
            if port >> 8 == 0x7F && value & 0xC0 == 0 && !wild {
                self.paging += 1;
                self.paging_banks += (value & 0x0F != 0) as u32;
                self.paging_values |= 1 << value;
                self.frame_paged = true;
            } else {
                if self.paging_stray == 0 || port < self.stray_port {
                    self.stray_port = port;
                }
                self.paging_stray += 1;
            }
        }
        if port >> 8 == 0x1F && port & 0xF002 == 0x1000 && value & 1 != 0 {
            self.special_paging = true;
        }
        if port == 0xFFFD && value < 16 {
            self.ay_selected = true;
            self.ay_access += 1;
            self.device(DEVICE_AY);
            self.chip2_register = value;
        } else if port == 0xBFFD && self.ay_selected {
            self.ay_access += 1;
            self.device(DEVICE_AY);
            if self.chip2 && (8..=10).contains(&self.chip2_register) && value & 0x1F != 0 {
                self.device(DEVICE_TURBOSOUND_VOICE);
            }
        } else if port == 0xFFFD && value >= 0xFE {
            // TurboSound: $FE selects the second AY, $FF the first.
            self.chip2 = value == 0xFE;
            self.chip2_register = 0xFF;
            if self.chip2 {
                self.device(DEVICE_TURBOSOUND);
            }
        }
        if port & 0xFF == 0xFF {
            self.scld = value;
        }
        if port == 0xBF3B {
            self.ulaplus_register = value;
            self.device(DEVICE_ULAPLUS_PROBE);
        } else if port == 0xFF3B && self.ulaplus_register & 0xC0 == 0 {
            self.ulaplus_palette += 1;
            self.ulaplus_entries |= 1 << (self.ulaplus_register & 0x3F);
            self.device(DEVICE_ULAPLUS);
        } else if port == 0xFF3B && self.ulaplus_register == 0x40 && value & 1 != 0 {
            // The mode group: the palette switched on.
            self.signals.ulaplus_mode = true;
        }
        if port & 0xFF == 0xDF {
            self.specdrum_values[value as usize >> 6] |= 1 << (value & 63);
            self.device(DEVICE_SPECDRUM);
        } else if port & 0xFF == 0xFB {
            self.covox_values[value as usize >> 6] |= 1 << (value & 63);
            self.device(DEVICE_COVOX);
        }
    }

    /// One access to device `n` (`PortSignals::device`).
    fn device(&mut self, n: usize) {
        self.signals.device_mut(n).count += 1;
        self.frame_devices |= 1 << n;
    }

    /// `port` was read by the instruction at `pc`.
    pub(crate) fn read(&mut self, port: u16, pc: u16, rom48: bool) {
        if !self.program(pc, rom48) {
            return;
        }
        if port == 0xFFFD && self.ay_selected {
            self.ay_access += 1;
            self.device(DEVICE_AY);
        }
        match port {
            0xFBDF => self.mouse_axes |= 1,
            0xFFDF => self.mouse_axes |= 2,
            _ => {}
        }
        if matches!(port, 0xFBDF | 0xFFDF | 0xFADF) {
            self.device(DEVICE_MOUSE);
        } else if port & 0xFF == 0x7F {
            self.device(DEVICE_FULLER);
        } else if port == 0xFF3B {
            self.device(DEVICE_ULAPLUS_PROBE);
        }
    }

    /// A frame ended.
    pub(crate) fn end_frame(&mut self) {
        self.paging_frames += self.frame_paged as u32;
        self.frame_paged = false;
        for n in 0..DEVICES {
            if self.frame_devices & 1 << n != 0 {
                self.signals.device_mut(n).frames += 1;
            }
        }
        self.frame_devices = 0;
    }

    /// The devices' port use as the trials report it.
    pub(crate) fn port_signals(&self) -> PortSignals {
        let distinct = |v: &[u64; 4]| v.iter().map(|w| w.count_ones()).sum::<u32>() as u16;
        let mut s = self.signals;
        s.specdrum.values = distinct(&self.specdrum_values);
        s.covox.values = distinct(&self.covox_values);
        s.mouse_xy = self.mouse_axes == 3;
        s.ulaplus.values = self.ulaplus_entries.count_ones() as u16;
        s
    }

    /// The program paged deliberately: with a bank or the second screen,
    /// or through the 128K ROM's RAM disk.
    pub(crate) fn paged(&self) -> bool {
        self.paging_banks != 0 || self.ram_disk != 0
    }

    /// A Timex screen mode is on: second screen, hi-colour or hi-res.
    fn timex_mode(&self) -> bool {
        matches!(self.scld & 7, 1 | 2 | 6)
    }
}

/// What a trial run saw ([`trial_run`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrialRun {
    /// Frames run after the tape went in.
    pub frames: u32,
    /// All [`TRIAL_FRAMES`] ran (false: the deadline came first).
    pub complete: bool,
    /// Frames with an AY channel audible (volume, and its tone or noise on).
    pub ay_frames: u32,
    /// RAM banks 1, 3, 4, 6 written (bit n: bank n).
    pub banks: u8,
    pub special_paging: bool,
    /// Frames with a Timex screen mode set through port $FF.
    pub timex_frames: u32,
    pub ulaplus_writes: u32,
    /// The program locked the paging with a bank or the second screen
    /// paged in ([`PortUse`]): it went wild (a 48K game crashing in 128
    /// BASIC), and nothing the run saw counts.
    pub wild: bool,
    /// The program paged deliberately ([`PortUse`]: $7FFD at its full
    /// address, sensible values; or the 128K ROM's RAM disk). Without it
    /// the extra RAM written does not count (`banks` stays 0).
    pub paged: bool,
    /// Writes the 128K took as $7FFD that were not deliberate paging
    /// (partial decoding of another port), and the lowest port.
    pub stray: u32,
    pub stray_port: u16,
    /// The hardware options' ports the program used.
    pub ports: PortSignals,
}

impl TrialRun {
    /// The machine the run points to: the +2A for special paging, the
    /// 128K for the AY or the extra banks. (Timex screen modes are only
    /// reported: see [`Extras`].)
    pub fn verdict(&self) -> Option<(Model, ClueReason)> {
        if self.wild {
            None
        } else if self.special_paging {
            Some((Model::SpectrumPlus2A, ClueReason::TrialSpecialPaging))
        } else if self.ay_frames >= MIN_FRAMES {
            Some((Model::Spectrum128k, ClueReason::TrialAy))
        } else if self.banks != 0 {
            Some((Model::Spectrum128k, ClueReason::TrialBanks))
        } else {
            None
        }
    }

    /// ULAplus palette writes were seen.
    pub fn ulaplus(&self) -> bool {
        !self.wild && self.ulaplus_writes >= MIN_ULAPLUS
    }
}

/// What [`probe_48k`] saw: the program's own look for a 128K.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probe48 {
    /// Frames run after the tape went in.
    pub frames: u32,
    /// All the frames ran (false: the deadline came first).
    pub complete: bool,
    /// Deliberate $7FFD writes ([`PortUse`]: full address, sensible
    /// values) with a bank or the second screen: the program tried to page.
    pub paging_banks: u32,
    /// Deliberate $7FFD writes of any value (locking the paging or picking
    /// a ROM only: "128K-aware", not evidence on its own).
    pub paging_any: u32,
    /// The values written deliberately (bit n: value n).
    pub paging_values: u64,
    /// Frames with deliberate writes.
    pub paging_frames: u32,
    /// Writes a 128K would take as $7FFD that are not deliberate paging
    /// (partial decoding of another port: a note), and the lowest one.
    pub paging_stray: u32,
    pub stray_port: u16,
    /// Deliberate AY accesses: register selects (OUT $FFFD of 0-15) and
    /// the data writes and reads after one.
    pub ay_access: u32,
    /// The hardware options' ports the program used.
    pub ports: PortSignals,
}

impl Probe48 {
    /// The program tried to page or looked for the AY.
    pub fn fired(&self) -> bool {
        self.paging_banks != 0 || self.ay_access != 0
    }

    /// Its reason (the AY first).
    pub fn reason(&self) -> ClueReason {
        if self.ay_access != 0 { ClueReason::ProbeAy } else { ClueReason::ProbePaging }
    }
}

/// A machine of its own for a trial: `model`, frame skip on, no tape
/// sound, booted for 100 frames.
fn trial_machine(model: Model, tape_128_mode: Tape128Mode) -> Machine {
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(Options { tape_128_mode, tape_sound: false, ..Default::default() });
    for _ in 0..100 {
        m.run_frame();
    }
    m
}

/// Load the tape (with the port recorder on) and run up to `frames`
/// frames, pressing ENTER, SPACE, 0 and 1 in turn every 250 frames from
/// frame 500, calling `each` after every frame. Returns the frames run and
/// whether all ran (the deadline is checked every 32 frames).
fn run_tape(
    m: &mut Machine,
    name: &str,
    data: &[u8],
    frames: u32,
    deadline: Option<Instant>,
    mut each: impl FnMut(&mut Machine),
) -> Result<(u32, bool), String> {
    let system_5b00 = !matches!(m.model(), Model::Spectrum16k | Model::Spectrum48k);
    m.bus.port_use = Some(Box::new(PortUse { system_5b00, ..PortUse::default() }));
    let info = m.load_file(name, data)?;
    if info.kind != crate::LoadKind::Tape {
        return Err(format!("{name} is not a tape"));
    }
    let keys = [Key::Enter, Key::Space, Key::N0, Key::N1];
    let mut audio = Vec::new();
    for f in 0..frames {
        if f >= 500 && f % 250 == 0 {
            m.key(keys[(f / 250) as usize % keys.len()], true);
        }
        if f >= 500 && f % 250 == 5 {
            for k in keys {
                m.key(k, false);
            }
        }
        m.run_frame();
        m.take_audio(&mut audio);
        audio.clear();
        if let Some(u) = m.bus.port_use.as_deref_mut() {
            u.end_frame();
        }
        each(m);
        if f % 32 == 31 && f + 1 < frames && deadline.is_some_and(|d| Instant::now() >= d) {
            return Ok((f + 1, false));
        }
    }
    Ok((frames, true))
}

/// Load the tape (`name`, `data`: any file `Machine::load_file` takes) on
/// a 128K of its own, started in 128 BASIC with fast loading (turbo
/// blocks play in real time), and run `frames` frames (stopping early
/// once `deadline` passes), keys as in the module documentation. About
/// 0.15 s of CPU for 3000 frames in an optimised build.
pub fn trial_run(name: &str, data: &[u8], frames: u32, deadline: Option<Instant>) -> Result<TrialRun, String> {
    let mut m = trial_machine(Model::Spectrum128k, Tape128Mode::Basic128);
    let before: Vec<Vec<u8>> = BANKS.iter().map(|&b| m.ram_bank(b).to_vec()).collect();
    let mut r = TrialRun::default();
    (r.frames, r.complete) = run_tape(&mut m, name, data, frames, deadline, |m| {
        if let Some(regs) = m.ay_registers() {
            let mixer = regs[7];
            let audible = (0..3).any(|c| regs[8 + c] & 0x1F != 0 && ((mixer >> c) & 1 == 0 || (mixer >> (c + 3)) & 1 == 0));
            r.ay_frames += audible as u32;
        }
        if m.bus.port_use.as_deref().is_some_and(|u| u.timex_mode()) {
            r.timex_frames += 1;
        }
    })?;
    if let Some(u) = m.bus.port_use.take() {
        r.special_paging = u.special_paging;
        r.ulaplus_writes = u.ulaplus_palette;
        r.wild = u.wild_paging;
        r.paged = u.paged();
        (r.stray, r.stray_port) = (u.paging_stray, u.stray_port);
        r.ports = u.port_signals();
    }
    // The extra RAM only counts when the program paged it in on purpose
    // (a stray write can page a bank in, and the game's ordinary writes
    // then land there).
    for (&b, old) in BANKS.iter().zip(&before) {
        if r.paged && m.ram_bank(b) != old.as_slice() {
            r.banks |= 1 << b;
        }
    }
    Ok(r)
}

/// Load the tape on a 48K of its own and record the program's own look
/// for a 128K ([`Probe48`]): deliberate $7FFD writes and AY accesses
/// ([`PortUse`]; a BASIC loader's `OUT 32765,n` counts too). Same keys, frames and
/// deadline as [`trial_run`]; about 0.13 s of CPU.
pub fn probe_48k(name: &str, data: &[u8], frames: u32, deadline: Option<Instant>) -> Result<Probe48, String> {
    let mut m = trial_machine(Model::Spectrum48k, Tape128Mode::Auto);
    let mut r = Probe48::default();
    (r.frames, r.complete) = run_tape(&mut m, name, data, frames, deadline, |_| {})?;
    if let Some(u) = m.bus.port_use.take() {
        (r.paging_banks, r.paging_any, r.paging_values) = (u.paging_banks, u.paging, u.paging_values);
        (r.paging_frames, r.paging_stray, r.stray_port) = (u.paging_frames, u.paging_stray, u.stray_port);
        r.ay_access = u.ay_access;
        r.ports = u.port_signals();
    }
    Ok(r)
}

// ------------------------------------------------------------ assess

/// What a frontend knows besides the file ([`assess`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Known {
    /// The machine the file would load on: a zip's member is picked for
    /// it as `Machine::load_file` would (default: a 48K).
    pub current: Option<Model>,
    /// The game project the file belongs to (its `best` / `models`).
    pub project: Option<Clue>,
    /// The library record's machine (ZXDB), when opened from the library.
    pub library: Option<Model>,
}

/// How much running [`assess`] may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Frames for each trial (0: no trials, only the static clues).
    pub frames: u32,
    /// Wall time for the trials together; they stop there and count what
    /// they saw (not deterministic then, and not cached).
    pub time: Option<Duration>,
    /// Run the two trials on two threads (else one after the other).
    pub parallel: bool,
}

impl Budget {
    /// A frontend loading a tape: both trials in parallel, 0.3 s at most.
    pub const INTERACTIVE: Budget = Budget { frames: TRIAL_FRAMES, time: Some(Duration::from_millis(300)), parallel: true };
    /// Full trials, no time limit: deterministic.
    pub const FULL: Budget = Budget { frames: TRIAL_FRAMES, time: None, parallel: true };
    /// No trials: metadata, name and code only (microseconds).
    pub const STATIC: Budget = Budget { frames: 0, time: None, parallel: false };
}

/// Completed trials by content (hash of the unzipped file and its
/// extension, and the frames): (128K trial, 48K probe).
type Trials = (Option<TrialRun>, Option<Probe48>);
static CACHE: Mutex<Option<HashMap<u64, Trials>>> = Mutex::new(None);
/// Entries kept before the cache starts over.
const CACHE_MAX: usize = 512;

/// Which machine `name`/`data` (any file `Machine::load_file` takes) is
/// best on, how sure, and why (module documentation). Snapshots, disks,
/// ROM images and recordings are certain from their format; tapes run the
/// layers: explicit metadata (TZX hardware block, `known.project`,
/// `known.library`), the name tag, the two trials (on private machines,
/// within `budget`), the code scan, else the 48K. The 16K only from
/// metadata or a tag. No I/O; completed trials are cached by content, so
/// assessing a file again is instant.
pub fn assess(name: &str, data: &[u8], known: &Known, budget: Budget) -> Result<Assessment, String> {
    let current = known.current.unwrap_or(Model::Spectrum48k);
    let (name, data) = match files::unzip(data, !current.is_48k_class()) {
        Some(inner) => inner?,
        None => (name.to_string(), data.to_vec()),
    };
    let certain = |model: Model, kind: ClueReason| {
        let mut scores = [0f32; 6];
        scores[slot(model)] = 1.0;
        let ev = vec![Evidence { kind, machine: model, detail: kind.describe().into(), weight: 1.0 }];
        Ok(assessment(scores, true, true, ev, AyUse::Unknown, Extras::default(), None, None))
    };
    if data.starts_with(b"RZX!") {
        let rzx = crate::rzx::parse(&data)?;
        let (ext, snap) = rzx.segments.first().and_then(|s| s.snapshot.clone()).ok_or("the recording has no snapshot")?;
        return certain(snapshot_model(&ext, &snap)?, ClueReason::FormatRecording);
    }
    match files::detect(&name, &data).ok_or("unrecognised file type")? {
        FileKind::Sna => certain(snapshot_model("sna", &data)?, ClueReason::FormatSnapshot),
        FileKind::Z80 => {
            let model = snapshot_model("z80", &data)?;
            let mut a: Assessment = certain(model, ClueReason::FormatSnapshot)?;
            a.options = crate::option_hint::z80_option_hints(&data, model);
            Ok(a)
        }
        FileKind::Szx => certain(snapshot_model("szx", &data)?, ClueReason::FormatSnapshot),
        FileKind::Disk => certain(Model::SpectrumPlus3, ClueReason::FormatDisk),
        FileKind::TrDos => certain(Model::Pentagon128, ClueReason::FormatTrDos),
        FileKind::Rom => match data.len() {
            0x4000 => certain(Model::Spectrum48k, ClueReason::FormatRom),
            0x8000 => certain(Model::Spectrum128k, ClueReason::FormatRom),
            0x10000 => certain(Model::SpectrumPlus3, ClueReason::FormatRom),
            n => Err(format!("a ROM image is 16, 32 or 64 KB (this is {n} bytes)")),
        },
        FileKind::Scr => certain(Model::Spectrum48k, ClueReason::FormatScreen),
        FileKind::Tape => {
            let clues = tape_clues(&name, &data, current).ok_or("not a readable tape")?;
            let library = known.library.map(|m| {
                if m.is_48k_class() && m != Model::TimexTc2048 {
                    Clue::Stay(ClueReason::LibraryRecord48k)
                } else {
                    Clue::Better(m, ClueReason::LibraryRecord)
                }
            });
            let outside = known.project.or(library);
            // An explicit clue decides the machine, but the trials still
            // run for the hardware options; not for a game project's tape
            // (it decides its own hardware) or a library play.
            if budget.frames == 0 || known.project.is_some() || known.library.is_some() {
                return Ok(clues.decide(outside, None, None));
            }
            let (trial, probe) = trials(&name, &data, budget);
            Ok(clues.decide(outside, trial.as_ref(), probe.as_ref()))
        }
    }
}

fn snapshot_model(ext: &str, data: &[u8]) -> Result<Model, String> {
    Ok(match ext {
        "sna" => crate::snapshot::load_sna(data)?.model,
        "z80" => crate::snapshot::load_z80(data)?.model,
        "szx" => crate::snapshot::load_szx(data)?.model,
        other => return Err(format!("snapshot type '{other}' is not supported")),
    })
}

/// `f`'s answer; None when it fails or panics (a tape the emulator
/// cannot run).
fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok().and_then(Result::ok)
}

/// Both trials (cached when both completed). A trial that fails or
/// panics gives None.
fn trials(name: &str, data: &[u8], budget: Budget) -> Trials {
    let key = {
        let mut h = DefaultHasher::new();
        data.hash(&mut h);
        files::extension(name).hash(&mut h);
        budget.frames.hash(&mut h);
        h.finish()
    };
    if let Some(hit) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|c| c.get(&key).copied())) {
        return hit;
    }
    let deadline = budget.time.map(|t| Instant::now() + t);
    let trial = || guarded(|| trial_run(name, data, budget.frames, deadline));
    let probe = || guarded(|| probe_48k(name, data, budget.frames, deadline));
    let (t, p) = if budget.parallel {
        std::thread::scope(|s| {
            let p = s.spawn(probe);
            let t = trial();
            (t, p.join().ok().flatten())
        })
    } else {
        (trial(), probe())
    };
    if t.is_some_and(|t| t.complete) && p.is_some_and(|p| p.complete)
        && let Ok(mut c) = CACHE.lock()
    {
        let c = c.get_or_insert_with(HashMap::new);
        if c.len() >= CACHE_MAX {
            c.clear();
        }
        c.insert(key, (t, p));
    }
    (t, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hw(entries: &[(u8, u8)]) -> Vec<HardwareInfo> {
        entries.iter().map(|&(hw_id, info)| HardwareInfo { hw_type: 0, hw_id, info }).collect()
    }

    #[test]
    fn hardware_block() {
        use ClueReason::*;
        let b = |e: &[(u8, u8)]| hardware_clue(&hw(e));
        // Glimmerwood's: the 128K uses its features.
        assert_eq!(b(&[(0, 3), (1, 0), (3, 1)]), Some(Clue::Better(Model::Spectrum128k, HardwareUses128k)));
        // zx-pack's model = "48k": runs on both, a veto.
        assert_eq!(b(&[(1, 0), (3, 0)]), Some(Clue::Stay(HardwareRuns48k)));
        // model = "128k": uses the 128K, the 48K does not run.
        assert_eq!(b(&[(3, 1), (1, 3)]), Some(Clue::Better(Model::Spectrum128k, HardwareUses128k)));
        // The 48K does not run it: the listed 128K-family machine, else the 128K.
        assert_eq!(b(&[(1, 3), (8, 0)]), Some(Clue::Better(Model::Pentagon128, HardwareNot48k)));
        assert_eq!(b(&[(1, 3)]), Some(Clue::Better(Model::Spectrum128k, HardwareNot48k)));
        assert_eq!(b(&[(1, 3), (3, 3), (6, 1)]), None, "a Timex title: neither runs it");
        // Uses a +2A/+3, the 128K does not run it.
        assert_eq!(b(&[(3, 3), (5, 1)]), Some(Clue::Better(Model::SpectrumPlus2A, HardwareUses128k)));
        // Only 128K machines listed.
        assert_eq!(b(&[(3, 0), (4, 0)]), Some(Clue::Better(Model::Spectrum128k, HardwareOnly128k)));
        // The 48K "uses its features" (best on the 48K): stays.
        assert_eq!(b(&[(1, 1), (3, 0)]), Some(Clue::Stay(HardwareRuns48k)));
        assert_eq!(b(&[(0, 0)]), Some(Clue::Stay(HardwareRuns48k)), "a 16K title");
        // Other hardware only (a joystick), or nothing.
        assert_eq!(hardware_clue(&[HardwareInfo { hw_type: 3, hw_id: 0, info: 1 }]), None);
        assert_eq!(b(&[]), None);
    }

    #[test]
    fn name_tags() {
        use ClueReason::*;
        assert_eq!(name_clue("Game (1987)(Pub)(128K).tzx"), Some(Clue::Better(Model::Spectrum128k, Name128k)));
        assert_eq!(name_clue("Game (1987)(Pub)(48K-128K)[a].tap"), Some(Clue::Better(Model::Spectrum128k, Name48k128k)));
        assert_eq!(name_clue("Game (1990)(Pub)(+2A-+3).tzx"), Some(Clue::Better(Model::SpectrumPlus2A, Name128k)));
        assert_eq!(name_clue("Game (1990)(Pub)(+3).tzx"), Some(Clue::Better(Model::SpectrumPlus3, Name128k)));
        assert_eq!(name_clue("Demo (1997)(Group)(Pentagon 128K).tap"), Some(Clue::Better(Model::Pentagon128, Name128k)));
        assert_eq!(name_clue("Game (1985)(Pub)(48K).tzx"), Some(Clue::Stay(Name48k)));
        assert_eq!(name_clue("Game (1983)(Pub)(16K).tap"), Some(Clue::Stay(Name16k)));
        assert_eq!(name_clue("Game (1983)(Pub)(16K-48K).tap"), Some(Clue::Stay(Name48k)));
        assert_eq!(name_clue("Demo (1984)(Pub)(TC2048).tap"), Some(Clue::Better(Model::TimexTc2048, NameTimex)));
        assert_eq!(name_clue("Game (1985)(Pub).tzx"), None);
        assert_eq!(name_clue("Writer (1986)(Pub)(Graphtext 128).tap"), None);
        assert_eq!(name_clue("/games (128K)/Game (1985)(Pub).tzx"), None, "directories do not count");
    }

    /// A block of `code` (flag and checksum around it, as on a tape).
    fn block(code: &[u8]) -> Vec<u8> {
        let mut b = vec![0xFF, 0x00, 0x00];
        b.extend_from_slice(code);
        b.push(0);
        b
    }

    #[test]
    fn code_scan() {
        let scan = |code: &[u8]| scan_code(&[&block(code)]);
        // LD BC,$FFFD: LD A,7: OUT (C),A: LD B,$BF: LD A,$38: OUT (C),A
        let ay = [0x01, 0xFD, 0xFF, 0x3E, 0x07, 0xED, 0x79, 0x06, 0xBF, 0x3E, 0x38, 0xED, 0x79];
        assert_eq!(scan(&ay), CodeScan { ay: true, ..CodeScan::default() });
        // LD BC,$BFFD + OUT as the data port.
        let ay2 = [0x01, 0xFD, 0xFF, 0xED, 0x51, 0x00, 0x01, 0xFD, 0xBF, 0xED, 0x59];
        assert!(scan(&ay2).ay);
        // Register select only, or no OUT within 10 bytes: no.
        assert!(!scan(&[0x01, 0xFD, 0xFF, 0x3E, 0x07, 0xED, 0x79]).ay);
        let far = [0x01, 0xFD, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xED, 0x79, 0x06, 0xBF];
        assert!(!scan(&far).ay);
        // The select in one block, the data port in another: yes.
        let a = block(&[0x01, 0xFD, 0xFF, 0xED, 0x79]);
        let b = block(&[0x06, 0xBF]);
        assert!(scan_code(&[&a, &b]).ay);
        // Paging: LD BC,$7FFD + OUT, or BANK_M read and written.
        assert!(scan(&[0x01, 0xFD, 0x7F, 0x3E, 0x10, 0xED, 0x79]).paging);
        assert!(!scan(&[0x01, 0xFD, 0x7F, 0xC9]).paging, "no OUT: no");
        assert!(scan(&[0x3A, 0x5C, 0x5B, 0xF6, 0x10, 0x32, 0x5C, 0x5B]).paging);
        assert!(!scan(&[0x3A, 0x5C, 0x5B, 0xC9]).paging, "read only: no");
        // +3: LD BC,$1FFD + OUT.
        assert_eq!(scan(&[0x01, 0xFD, 0x1F, 0x3E, 0x04, 0xED, 0x79]), CodeScan { plus3: true, ..CodeScan::default() });
        // ULAplus's ports are not the AY's (they are ULAplus's).
        assert_eq!(scan(&[0x01, 0x3B, 0xBF, 0xED, 0x79, 0x01, 0x3B, 0xFF, 0xED, 0x79]), CodeScan { ulaplus: true, ..CodeScan::default() });
    }

    fn clues(hardware: Option<Clue>, name: Option<Clue>, code: CodeScan) -> TapeClues {
        TapeClues { hardware, name, code, hardware_options: Vec::new(), name_options: Vec::new() }
    }

    /// The order: explicit clues (and their vetoes), the name tag, then
    /// the trials and the code scan weighed together.
    #[test]
    fn decision_order() {
        use ClueReason::*;
        let ay = CodeScan { ay: true, paging: true, ..CodeScan::default() };
        let paging = CodeScan { paging: true, ..CodeScan::default() };
        let trial_ay = TrialRun { ay_frames: 100, complete: true, frames: TRIAL_FRAMES, ..TrialRun::default() };
        let quiet = TrialRun { complete: true, frames: TRIAL_FRAMES, ..TrialRun::default() };
        let probe_ay = Probe48 { ay_access: 40, complete: true, frames: TRIAL_FRAMES, ..Probe48::default() };
        let probe_aware = Probe48 { paging_any: 1, complete: true, frames: TRIAL_FRAMES, ..Probe48::default() };
        let k48 = Model::Spectrum48k;
        let k128 = Model::Spectrum128k;
        let short = |v: &Assessment| (v.best, v.confidence, v.certain, v.reasons());
        // The hardware block's veto beats the project, the name, the trials and the code.
        let c = clues(Some(Clue::Stay(HardwareRuns48k)), Some(Clue::Better(k128, Name128k)), ay);
        let v = c.decide(Some(Clue::Better(k128, ProjectBest)), Some(&trial_ay), Some(&probe_ay));
        assert_eq!(short(&v), (k48, 1.0, true, vec![HardwareRuns48k]));
        assert_eq!(v.ay, AyUse::Plays, "the trials still tell about the AY");
        // The project beats the name; its veto beats the trials and the code (hwtest, Vector's 48K tape).
        let c = clues(None, Some(Clue::Better(k128, Name128k)), ay);
        let v = c.decide(Some(Clue::Better(Model::Pentagon128, ProjectBest)), None, None);
        assert_eq!(short(&v), (Model::Pentagon128, 1.0, true, vec![ProjectBest]));
        assert_eq!((v.score(Model::Pentagon128), v.better_on_128k()), (1.0, 1.0));
        let c = clues(None, None, ay);
        let v = c.decide(Some(Clue::Stay(ProjectRuns48k)), Some(&trial_ay), Some(&probe_ay));
        assert_eq!(short(&v), (k48, 1.0, true, vec![ProjectRuns48k]));
        assert!(c.explicit(Some(Clue::Stay(ProjectRuns48k))).is_some(), "no trial needed");
        // The name tag: 98 % either way, not certain; a "(48K)" tag vetoes the trials and the code.
        let c = clues(None, Some(Clue::Better(Model::SpectrumPlus3, Name128k)), CodeScan::default());
        let v = c.decide(None, None, None);
        assert_eq!(short(&v), (Model::SpectrumPlus3, NAME_TAG, false, vec![Name128k]));
        assert_eq!(v.headline(), "+3, 98 %");
        let c = clues(None, Some(Clue::Stay(Name48k)), ay);
        let v = c.decide(None, Some(&trial_ay), Some(&probe_ay));
        assert_eq!(short(&v), (k48, NAME_TAG, false, vec![Name48k]));
        assert!(v.summary().starts_with("48K, 98 %: its file name"), "{}", v.summary());
        let v = clues(None, Some(Clue::Stay(Name16k)), CodeScan::default()).decide(None, None, None);
        assert_eq!((v.best, v.score(k48)), (Model::Spectrum16k, 1.0 - NAME_TAG));
        // No explicit clue: every signal is listed, and the table weighs them.
        let c = clues(None, None, ay);
        let v = c.decide(None, Some(&trial_ay), Some(&probe_ay));
        assert_eq!(v.reasons(), vec![TrialAy, ProbeAy, CodeAy, CodePaging]);
        assert_eq!((v.better_on_128k(), v.score(k48)), (CALIBRATION[1 | 4 | 8 | 16], 1.0 - CALIBRATION[1 | 4 | 8 | 16]));
        assert!(v.firm && !v.certain);
        assert!(v.evidence[0].detail.contains("100 of 3000 frames"), "{:?}", v.evidence[0]);
        let total: f32 = v.scores.iter().map(|s| s.1).sum();
        assert!((total - 1.0).abs() < 1e-6);
        let c = clues(None, None, paging);
        let v = c.decide(None, Some(&quiet), Some(&probe_aware));
        assert_eq!((v.reasons(), v.better_on_128k(), v.firm), (vec![CodePaging], CALIBRATION[16], false), "aware only: no evidence");
        assert!(v.evidence.iter().any(|e| e.kind == ProbeAware && e.weight == 0.0));
        let v = c.decide(None, Some(&trial_ay), None);
        assert_eq!((v.reasons(), v.better_on_128k(), v.firm), (vec![TrialAy, CodePaging], CALIBRATION[17], true));
        let c = clues(None, None, CodeScan { ay: true, ..CodeScan::default() });
        let v = c.decide(None, None, None);
        assert_eq!((v.better_on_128k(), v.ay), (CALIBRATION[8], AyUse::Probes), "no trials (timed out)");
        let c = clues(None, None, CodeScan { plus3: true, ..CodeScan::default() });
        let v = c.decide(None, None, None);
        assert_eq!((v.best, v.firm, v.reasons()), (k48, false, vec![]), "never a +3 on that alone");
        assert_eq!(v.evidence[0].kind, CodePlus3);
        let v = clues(None, None, CodeScan::default()).decide(None, Some(&quiet), Some(&Probe48::default()));
        assert_eq!((v.best, v.better_on_128k(), v.reasons().len(), v.ay), (k48, CALIBRATION[0], 0, AyUse::None));
        assert!(v.summary().starts_with("48K, "), "{}", v.summary());
        // The trial's own verdicts, and its machine.
        let t = |r: TrialRun| r.verdict();
        assert_eq!(t(TrialRun { banks: 1 << 3, ..quiet }), Some((k128, TrialBanks)));
        assert_eq!(t(TrialRun { special_paging: true, ay_frames: 500, ..quiet }), Some((Model::SpectrumPlus2A, TrialSpecialPaging)));
        assert_eq!(t(TrialRun { timex_frames: 30, ..quiet }), None, "Timex modes are only reported");
        assert_eq!(t(TrialRun { ay_frames: 24, ..quiet }), None, "a blip is not use");
        let blip = clues(None, None, CodeScan::default()).decide(None, Some(&TrialRun { ay_frames: 24, ..quiet }), None);
        assert_eq!(blip.ay, AyUse::Probes);
        let v = clues(None, None, CodeScan::default()).decide(None, Some(&TrialRun { special_paging: true, ..quiet }), None);
        assert_eq!((v.score(Model::SpectrumPlus2A), v.extras.special_paging), (CALIBRATION[2], true));
        let v = clues(None, None, CodeScan::default()).decide(None, Some(&TrialRun { ulaplus_writes: 64, timex_frames: 99, ..quiet }), None);
        assert_eq!(v.extras, Extras { ulaplus: true, timex: true, special_paging: false });
        assert_eq!((v.best, v.score(Model::TimexTc2048), v.reasons().len()), (k48, 0.0, 0));
        // A crashed run counts for nothing; a cut-short one is noted.
        let v = clues(None, None, CodeScan::default()).decide(None, Some(&TrialRun { banks: 0x40, wild: true, ..quiet }), None);
        assert_eq!((v.best, v.evidence[0].kind), (k48, TrialWild));
        let short_run = TrialRun { frames: 640, complete: false, ..trial_ay };
        let v = clues(None, None, CodeScan::default()).decide(None, Some(&short_run), None);
        assert_eq!(v.reasons(), vec![TrialAy]);
        assert!(v.evidence.iter().any(|e| e.kind == TrialCutShort && e.detail.contains("640 of 3000")));
        // The probe: paging with a bank, or any AY access.
        assert!(Probe48 { paging_banks: 1, ..Probe48::default() }.fired());
        assert_eq!(Probe48 { paging_banks: 1, ..Probe48::default() }.reason(), ProbePaging);
        assert!(!probe_aware.fired());
    }

    /// Snapshots, disks, ROMs and screens are certain from their format;
    /// a library record and a project are explicit for a tape.
    #[test]
    fn assess_formats_and_known() {
        use ClueReason::*;
        let one = |name: &str, data: &[u8]| assess(name, data, &Known::default(), Budget::STATIC).unwrap();
        // A 48K .sna (49179 bytes) and a 128K one (131103).
        let mut sna = vec![0u8; 49_179];
        sna[23] = 0xFF;
        sna[24] = 0x7F;
        let a = one("game.sna", &sna);
        assert_eq!((a.best, a.confidence, a.certain, a.reasons()), (Model::Spectrum48k, 1.0, true, vec![FormatSnapshot]));
        let a = one("game.sna", &vec![0u8; 131_103]);
        assert_eq!(a.best, Model::Spectrum128k);
        let a = one("game.dsk", b"EXTENDED CPC DSK File\r\nDisk-Info\r\n");
        assert_eq!((a.best, a.reasons()), (Model::SpectrumPlus3, vec![FormatDisk]));
        assert_eq!(one("game.trd", &[0; 256]).best, Model::Pentagon128);
        assert_eq!(one("x.rom", &[0; 0x8000]).best, Model::Spectrum128k);
        assert_eq!(one("x.scr", &[0; 6912]).best, Model::Spectrum48k);
        assert!(assess("x.bin", &[1, 2, 3], &Known::default(), Budget::STATIC).is_err());
        // A tape with no clues: the 48K, nothing known about the AY.
        let tap = [0x13, 0x00, 0x00, 0x00, b'x', b' ', b' ', b' ', b' ', b' ', b' ', b' ', b' ', b' ', 1, 0, 0, 0x80, 0, 0x80, 0x00];
        let a = one("x.tap", &tap);
        assert_eq!((a.best, a.certain, a.ay), (Model::Spectrum48k, false, AyUse::Unknown));
        // The library record decides; the project before it.
        let lib = |m: Model| Known { library: Some(m), ..Known::default() };
        let a = assess("x.tap", &tap, &lib(Model::Spectrum128k), Budget::FULL).unwrap();
        assert_eq!((a.best, a.certain, a.reasons(), a.trial), (Model::Spectrum128k, true, vec![LibraryRecord], None));
        let a = assess("x.tap", &tap, &lib(Model::Spectrum48k), Budget::FULL).unwrap();
        assert_eq!((a.best, a.reasons()), (Model::Spectrum48k, vec![LibraryRecord48k]));
        let known = Known { project: Some(Clue::Stay(ProjectRuns48k)), ..lib(Model::Spectrum128k) };
        assert_eq!(assess("x.tap", &tap, &known, Budget::FULL).unwrap().reasons(), vec![ProjectRuns48k]);
    }

    /// The calibration is a probability table that rises with evidence.
    #[test]
    fn calibration_table() {
        for (i, &p) in CALIBRATION.iter().enumerate() {
            assert!((0.0..=1.0).contains(&p), "{i}: {p}");
            // Adding a signal never lowers it.
            for bit in 0..5 {
                if i & (1 << bit) == 0 {
                    assert!(CALIBRATION[i | 1 << bit] >= p, "{i} + bit {bit}");
                }
            }
        }
    }

    #[test]
    fn port_use() {
        let mut u = PortUse::default();
        // From the program (RAM).
        let w = |u: &mut PortUse, port: u16, v: u8| u.write(port, v, 0x8000, false);
        w(&mut u, 0x1FFD, 0x04);
        assert!(!u.special_paging, "ROM select, motor: not special paging");
        w(&mut u, 0x11FD, 0x11);
        assert!(!u.special_paging, "OUT ($FD),A of $11: not $1FFD");
        w(&mut u, 0x1FFD, 0x01);
        assert!(u.special_paging);
        w(&mut u, 0x00FF, 0x02);
        assert!(u.timex_mode());
        w(&mut u, 0x00FF, 0x00);
        assert!(!u.timex_mode());
        w(&mut u, 0xBF3B, 0x40);
        w(&mut u, 0xFF3B, 0x01);
        assert_eq!(u.ulaplus_palette, 0, "mode group, not palette");
        w(&mut u, 0xBF3B, 0x05);
        w(&mut u, 0xFF3B, 0xE0);
        assert_eq!(u.ulaplus_palette, 1);
        // Paging locked like a 48K, then locked with bank 6 and screen 7
        // (Terra Force (16K) crashing in 128 BASIC).
        w(&mut u, 0x7FFD, 0x30);
        assert!(!u.wild_paging);
        w(&mut u, 0x7FFD, 0xFE);
        assert!(u.wild_paging);
        let quiet = TrialRun { banks: 1 << 6, wild: true, ..TrialRun::default() };
        assert_eq!(quiet.verdict(), None);

        // Deliberate paging: full address, a few writes a frame.
        let mut u = PortUse::default();
        for _ in 0..3 {
            w(&mut u, 0x7FFD, 0x11);
            w(&mut u, 0x7FFD, 0x10);
            u.end_frame();
        }
        assert!(u.paged());
        assert_eq!((u.paging, u.paging_banks, u.paging_frames, u.paging_stray), (6, 3, 3, 0));
        assert_eq!(u.paging_values, 1 << 0x10 | 1 << 0x11);
        // Atic Atac: OUT ($FD),A with A = $7E, $5E (a 128K pages bank 6
        // in): not paging. A copy between banks at the full address is,
        // however often it pages.
        let mut u = PortUse::default();
        w(&mut u, 0x7EFD, 0x7E);
        w(&mut u, 0x5E50, 0x5E);
        assert!(!u.paged());
        assert_eq!((u.paging_stray, u.stray_port), (2, 0x5E50));
        for _ in 0..1000 {
            w(&mut u, 0x7FFD, 0x11);
            w(&mut u, 0x7FFD, 0x10);
        }
        u.end_frame();
        assert!(u.paged());
        assert_eq!((u.paging, u.paging_frames, u.paging_stray), (2000, 1, 2));
        // The ROM's own accesses never count; BASIC's OUT command does.
        let mut u = PortUse { system_5b00: true, ..PortUse::default() };
        u.write(0x7FFD, 0x17, 0x5B0E, false);
        u.write(0x7FFD, 0x17, 0x00CF, false);
        u.write(0xFFFD, 0x07, 0x0100, false);
        u.end_frame();
        assert_eq!((u.paging, u.ay_access), (0, 0));
        u.write(0x7FFD, 0x13, BASIC_OUT, true);
        u.write(0x7FFD, 0x13, BASIC_OUT, false);
        u.end_frame();
        assert_eq!(u.paging, 1, "BASIC's OUT only with the 48K BASIC ROM paged");
        // The 128K ROM's RAM disk (not its start-up memory clear).
        let mut u = PortUse { system_5b00: true, ..PortUse::default() };
        u.write(0x7FFD, 0x01, 0x00CF, false);
        assert!(!u.paged());
        u.write(0x7FFD, 0x04, 0x1C7B, false);
        assert!(u.paged() && u.paging == 0);
        // AY: data writes count after a register select only (Underwurlde
        // writes $BFFD through OUT ($FD),A of $BF).
        let mut u = PortUse::default();
        w(&mut u, 0xBFFD, 0xBF);
        u.read(0xFFFD, 0x8000, false);
        w(&mut u, 0xFFFD, 0xFF);
        assert_eq!(u.ay_access, 0);
        w(&mut u, 0xFFFD, 0x07);
        w(&mut u, 0xBFFD, 0x38);
        u.read(0xFFFD, 0x8000, false);
        assert_eq!(u.ay_access, 3);
    }
}
