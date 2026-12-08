//! Running one file headless: machine choice (`zx::assess`), loading with
//! the studio's defaults (ROM-trap fast loading, edge acceleration, tape
//! auto-play, frame skip), then a minute of play with the random-input
//! bot, recording what the classifier (`classify`) needs.

use std::time::Instant;

use zx::{Machine, Model, Tape128Mode};

use crate::bot::{Bot, Press, fnv};
use crate::image::{Image, ROM_48};
use crate::ocr::Sign;

/// How long things take, in emulated seconds.
#[derive(Clone, Debug)]
pub struct Settings {
    /// Play this long after loading (the play clock stops while the tape
    /// is active again).
    pub play_s: f64,
    /// Give up loading after this long with the tape active.
    pub load_cap_s: f64,
    /// A tape that has not started by then never will.
    pub start_cap_s: f64,
    /// The tape stopped this long: loading has finished.
    pub quiet_s: f64,
    /// Screenshots at these points of the play clock.
    pub shots_at: Vec<f64>,
    /// Give up a file after this much host time (a safety net).
    pub host_cap_s: f64,
    /// How a tape starts on a 128K-family machine the sweep chose
    /// (`--tape-policy`; the default is the studio's).
    pub tape_policy: TapePolicy,
    /// The ask band runs on the 48K instead of the assessment's best
    /// (`--ask 48k`).
    pub ask_on_48k: bool,
    /// Cross-checks on failures (`--no-checks` to measure policies faster).
    pub checks: bool,
    /// How standard-speed blocks load (`--load`).
    pub load: LoadPath,
}

/// How a tape's standard-speed (ROM) blocks load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadPath {
    /// The ROM-loader trap: a block arrives in one step, within an EAR
    /// sample of where the ROM would return.
    Trap,
    /// The ROM reads the real signal, with edge acceleration: exact.
    Exact,
}

impl LoadPath {
    pub fn id(self) -> &'static str {
        match self {
            LoadPath::Trap => "trap",
            LoadPath::Exact => "exact",
        }
    }

    pub fn from_id(s: &str) -> Option<LoadPath> {
        Some(match s {
            "trap" => LoadPath::Trap,
            "exact" => LoadPath::Exact,
            _ => return None,
        })
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            play_s: 60.0,
            load_cap_s: 1500.0,
            start_cap_s: 40.0,
            quiet_s: 4.0,
            shots_at: vec![5.0, 20.0, 60.0],
            host_cap_s: 120.0,
            tape_policy: TapePolicy::STUDIO,
            ask_on_48k: false,
            checks: true,
            load: LoadPath::Trap,
        }
    }
}

/// How a tape starts on a 128K-family machine (crates/zx/MACHINE_CHOICE.md,
/// "Tape start on the 128K"): the policies measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapePolicy {
    /// 128 BASIC always (the studio before 2026-12-07).
    Basic128,
    /// 48 BASIC (USR 0) always.
    Usr0,
    /// `Tape128Mode::Auto`: the tape decides (`zx::tape_start`; since
    /// 2026-12-07 a "(48K-128K)" name tag no longer asks for 128 BASIC by
    /// itself).
    Auto,
}

impl TapePolicy {
    /// The studio's policy (and the sweep's default): the studio leaves
    /// the 128K tape mode on Auto when it picks a 128K for a tape.
    pub const STUDIO: TapePolicy = TapePolicy::Auto;

    pub fn from_id(s: &str) -> Option<TapePolicy> {
        Some(match s {
            "128-basic" | "basic128" => TapePolicy::Basic128,
            "usr0" => TapePolicy::Usr0,
            "auto" => TapePolicy::Auto,
            _ => return None,
        })
    }

    /// The machine's tape mode on `model`.
    pub fn mode(self, model: Model) -> Tape128Mode {
        if model.is_48k_class() {
            return Tape128Mode::Auto;
        }
        match self {
            TapePolicy::Basic128 => Tape128Mode::Basic128,
            TapePolicy::Usr0 => Tape128Mode::Usr0,
            TapePolicy::Auto => Tape128Mode::Auto,
        }
    }
}

/// What kind of file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Tape,
    Snapshot,
    /// Anything else `load_file` takes (ROM images, screens...), and the
    /// synthetic programs of the tests: running from the first frame.
    Instant,
}

pub fn media_of(name: &str) -> Media {
    let l = name.to_ascii_lowercase();
    match l.rsplit_once('.').map(|(_, e)| e).unwrap_or("") {
        "tzx" | "tap" | "pzx" | "csw" | "wav" => Media::Tape,
        "z80" | "slt" | "sna" | "szx" => Media::Snapshot,
        _ => Media::Instant,
    }
}

/// How sure machine choice was, in the studio's terms
/// (crates/ferrite/src/app/automodel.rs `plan`, defaults switch at 90 %,
/// ask from 60 %).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    /// The file's format or metadata decided (snapshots, TZX hardware info).
    Certain,
    /// The TOSEC name tag decided (98 %).
    Tag,
    /// Trials and code: sure enough to switch by itself.
    Switch,
    /// Trials and code: the studio would ask. The sweep runs `best`.
    Ask,
    /// The 16K/48K (the studio loads the tape as it is).
    Stay,
}

impl Band {
    pub fn id(self) -> &'static str {
        match self {
            Band::Certain => "certain",
            Band::Tag => "tag",
            Band::Switch => "switch",
            Band::Ask => "ask",
            Band::Stay => "stay",
        }
    }
}

/// The machine chosen for a file.
#[derive(Clone, Debug)]
pub struct Choice {
    /// The machine the file runs on.
    pub model: Model,
    /// `zx::assess`'s best and its probability.
    pub best: Model,
    pub confidence: f32,
    pub band: Band,
    /// "128K, 98 %: its name says (128K)".
    pub summary: String,
    /// How a tape starts on a 128K-family machine.
    pub tape_mode: Tape128Mode,
}

/// The machine for `name`/`data`, as the studio picks it from a 48K: the
/// assessment with full trials (deterministic; the two trials run one
/// after the other, so a worker stays one thread).
pub fn choose(name: &str, data: &[u8]) -> Result<Choice, String> {
    choose_with(name, data, &Settings::default())
}

/// `choose` with the tape policy and ask band of `s`.
pub fn choose_with(name: &str, data: &[u8], s: &Settings) -> Result<Choice, String> {
    let known = zx::Known { current: Some(Model::Spectrum48k), ..Default::default() };
    let budget = zx::Budget { parallel: false, ..zx::Budget::FULL };
    let a = zx::assess(name, data, &known, budget)?;
    let small = |m: Model| matches!(m, Model::Spectrum16k | Model::Spectrum48k);
    if !a.is_tape() {
        // Snapshots and the like: the file says (load_file switches).
        return Ok(Choice {
            model: a.best,
            best: a.best,
            confidence: a.confidence,
            band: Band::Certain,
            summary: a.summary(),
            tape_mode: Tape128Mode::Auto,
        });
    }
    let pct = a.confidence * 100.0;
    let (model, band) = if small(a.best) {
        (Model::Spectrum48k, if a.certain { Band::Certain } else if a.explicit { Band::Tag } else { Band::Stay })
    } else if a.certain {
        (a.best, Band::Certain)
    } else if a.explicit {
        (a.best, Band::Tag)
    } else if a.firm && pct >= 90.0 {
        (a.best, Band::Switch)
    } else if pct >= 60.0 {
        (if s.ask_on_48k { Model::Spectrum48k } else { a.best }, Band::Ask)
    } else {
        (Model::Spectrum48k, Band::Stay)
    };
    // How the studio starts a tape after a switch when its 128K tape mode
    // is Auto.
    let tape_mode = s.tape_policy.mode(model);
    Ok(Choice { model, best: a.best, confidence: a.confidence, band, summary: a.summary(), tape_mode })
}

/// One sample of the machine (every `SAMPLE` frames).
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub frame: u64,
    /// On the play clock (loading had finished).
    pub play: bool,
    /// The displayed screen's hash (bitmap, attributes, border).
    pub hash: u64,
    pub pc: u16,
    pub sp: u16,
    pub iff1: bool,
    pub halted: bool,
    /// The 48 BASIC ROM is paged in.
    pub rom48: bool,
    /// Sitting in the 48 BASIC editor's key wait (not INPUT).
    pub editor: bool,
    pub tape_playing: bool,
    /// Keyboard port reads since the previous sample.
    pub kb_reads: u32,
    /// ERR_NR ($5C3A) with the 48 BASIC ROM paged: the last report's code
    /// minus one ($FF: none).
    pub err_nr: u8,
    /// In the 48 BASIC ROM's start-up RAM check (a reset, or NEW).
    pub ram_check: bool,
    /// The tape's current block.
    pub tape_block: u32,
    /// Running in a 48K ROM's free space ($386E-$3CFF, all $FF there;
    /// the 128K's 48 BASIC ROM has code in it).
    pub wild: bool,
}

/// Frames between samples.
pub const SAMPLE: u64 = 5;
/// Sign appearances kept per run.
pub const MAX_SIGNS: usize = 64;

/// The CPU at the end.
#[derive(Clone, Debug, Default)]
pub struct Regs {
    pub pc: u16,
    pub sp: u16,
    pub iy: u16,
    pub i: u8,
    pub im: u8,
    pub iff1: bool,
    pub halted: bool,
}

/// Everything a run recorded.
#[derive(Clone, Debug)]
pub struct Trace {
    pub hz: f64,
    pub media: Media,
    pub model: Model,
    /// Frames run in all.
    pub frames: u64,
    /// The tape's block count, and where it ended.
    pub tape_blocks: usize,
    pub tape_block_end: usize,
    pub tape_playing_end: bool,
    /// The first frame the tape was active (playing or a block read).
    pub tape_started: Option<u64>,
    /// The first frame loading had finished (the play clock started).
    pub load_end: Option<u64>,
    /// Frames on the play clock.
    pub play_frames: u64,
    /// The load cap ran out (the tape active all along).
    pub cap_hit: bool,
    /// The host time cap ran out.
    pub host_cap_hit: bool,
    pub samples: Vec<Sample>,
    /// Each appearance of a sign (it was not on the previous reading):
    /// (frame, sign). At most `MAX_SIGNS`.
    pub signs: Vec<(u64, Sign)>,
    /// DI + HALT runs of 50 frames or more: (first frame, frames).
    pub di_halts: Vec<(u64, u64)>,
    pub presses: Vec<Press>,
    /// Presses that changed a screen still for a second or more within a
    /// second.
    pub responses: u32,
    /// Screen changes on the play clock.
    pub changes: u32,
    /// The last screen change (frame).
    pub last_change: u64,
    pub regs: Regs,
    /// Executed address ranges in the final frame (inclusive).
    pub exec: Vec<(u16, u16)>,
    /// The readable lines on the screen at the end.
    pub text: Vec<String>,
    /// All bitmap bytes alike, or ink = paper everywhere.
    pub blank: bool,
    /// "BASIC program" evidence: the share of play samples with PC in
    /// the ROM before the first trouble.
    pub rom_share: f32,
    /// Screenshots: (label, image).
    pub shots: Vec<(String, Image)>,
}

/// Bytes of the 48 BASIC ROM's editor key wait (WAIT-KEY to CALL-SUB);
/// the 128K's ROM 1 and the +2A/+3's ROM 3 have the same.
const ROM48_PROBE: std::ops::Range<usize> = 0x15D4..0x1600;

pub(crate) fn rom48_paged(m: &Machine) -> bool {
    ROM48_PROBE.clone().all(|a| m.peek(a as u16) == ROM_48[a])
}

/// The CPU is in the ROM's tape loader (LD-BYTES to LD-EDGE, $0556-$0604)
/// with the 48 BASIC ROM paged.
pub(crate) fn in_rom_loader(m: &Machine) -> bool {
    (0x0556..=0x0604).contains(&m.cpu().pc) && rom48_paged(m)
}

/// The ROM's loader is reading a tape that still has something on it
/// (playing, or stopped with blocks left for auto-play to start). At the
/// end of the tape the program waits for a tape that never comes, and a
/// player presses BREAK.
pub(crate) fn loading_from_tape(m: &Machine) -> bool {
    in_rom_loader(m) && m.tape_summary().is_some_and(|t| t.playing || t.current < t.blocks)
}

/// PCs of the 48 BASIC editor waiting for a key (WAIT-KEY, INPUT-AD,
/// CALL-SUB, CALL-JUMP, KEY-INPUT, and the IM 1 keyboard scan).
pub(crate) fn editor_pc(pc: u16) -> bool {
    matches!(pc, 0x15D4..=0x1600 | 0x162C..=0x162D | 0x10A8..=0x10DB | 0x0038..=0x0052 | 0x028E..=0x0310 | 0x031E..=0x0366)
}

fn peek16(m: &Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8
}

/// The 48 BASIC editor is editing a command line: its error handler
/// (ED-ERROR, $107F) is on the error stack (ERR_SP), and it is not an
/// INPUT (FLAGX bit 5). Programs that call the ROM's key routines
/// themselves do not have this.
pub(crate) fn in_editor(m: &Machine) -> bool {
    let err_sp = peek16(m, 0x5C3D);
    peek16(m, err_sp) == 0x107F && m.peek(0x5C71) & 0x20 == 0
}

/// The displayed screen and the border, hashed fast.
pub fn screen_hash(scr: &[u8], border: u8) -> u64 {
    let mut h = 0x9E37_79B9_7F4A_7C15u64 ^ border as u64;
    for c in scr.chunks_exact(8) {
        let v = u64::from_le_bytes(c.try_into().unwrap());
        h = (h ^ v).wrapping_mul(0xFF51_AFD7_ED55_8CCD).rotate_left(29);
    }
    h
}

/// Nothing shown: all bitmap bytes alike, or ink = paper everywhere.
pub fn blank(scr: &[u8]) -> bool {
    let attr = &scr[6144..6912];
    attr.iter().all(|&a| (a & 7) == ((a >> 3) & 7)) || scr[..6144].iter().all(|&b| b == scr[0])
}

/// The ranges (inclusive) of `bit` set in an access map. The executed
/// bit marks opcode fetches only, so gaps of up to 3 bytes (operands)
/// are joined.
pub fn ranges(map: &[u8], bit: u8) -> Vec<(u16, u16)> {
    let mut out: Vec<(u16, u16)> = Vec::new();
    for (a, &v) in map.iter().enumerate() {
        if v & bit != 0 {
            let a = a as u16;
            match out.last_mut() {
                Some((_, e)) if *e as u32 + 4 >= a as u32 => *e = a,
                _ => out.push((a, a)),
            }
        }
    }
    out
}

/// A debugging timeline (one line per second), when asked for.
pub type Log = Option<Vec<String>>;

/// Play `m` (with its media loaded, or a program in place for
/// `Media::Instant`): load, then the play clock with the bot.
pub fn play(m: &mut Machine, media: Media, s: &Settings, seed: u64, log: &mut Log) -> Trace {
    play_timed(m, media, s, seed, log, Instant::now()).0
}

/// [`play`], also giving the host time from `t0` to the end of loading
/// (the first frame of the play clock), in milliseconds.
pub fn play_timed(m: &mut Machine, media: Media, s: &Settings, seed: u64, log: &mut Log, t0: Instant) -> (Trace, Option<u64>) {
    let mut loaded_ms = None;
    // The loop is `recorder::Recorder` (shared with the playtester,
    // docs/studio/S5.md) driven by the random bot.
    let mut rec = crate::recorder::Recorder::new(m, media, s);
    let mut bot = Bot::new(seed);
    let mut bot_on = false;
    loop {
        let turn = rec.before_frame(m);
        if turn.play {
            loaded_ms.get_or_insert_with(|| t0.elapsed().as_millis() as u64);
        }
        // A player keeps off the keys while the ROM's loader reads the
        // tape: SPACE there is BREAK ("D BREAK - CONT repeats"), which the
        // ROM trap never shows because it loads at once.
        if turn.play && !loading_from_tape(m) {
            bot_on = true;
            if bot.step(m, turn.frame, turn.still) {
                rec.pressed(turn);
            }
        } else if bot_on {
            bot.release(m);
            bot_on = false;
        }
        let mut st = m.run_frame();
        while st.breakpoint {
            st = m.run_frame();
        }
        if rec.after_frame(m, log) {
            break;
        }
    }
    bot.release(m);
    (rec.finish(m, std::mem::take(&mut bot.presses)), loaded_ms)
}

/// The result of one file.
#[derive(Clone, Debug)]
pub struct Run {
    pub choice: Option<Choice>,
    pub trace: Option<Trace>,
    /// Set when the run could not happen or panicked: (outcome id, detail).
    pub failure: Option<(&'static str, String)>,
    pub host_ms: u64,
    /// Host time from loading the file to the end of loading (the first
    /// frame of the play clock), when loading ended.
    pub load_host_ms: Option<u64>,
}

/// Choose the machine, load `name`/`data` on it and play it.
pub fn run_file(name: &str, data: &[u8], s: &Settings, log: &mut Log) -> Run {
    run_file_on(name, data, s, Force::default(), log)
}

/// Diagnosis: run on this machine / in this 128K tape mode instead.
#[derive(Clone, Copy, Debug, Default)]
pub struct Force {
    pub machine: Option<Model>,
    pub tape_mode: Option<Tape128Mode>,
    /// Load through the real tape signal (no ROM traps).
    pub no_traps: bool,
    /// Load with the ROM traps even when the settings say exact.
    pub traps: bool,
    /// No edge acceleration for custom loaders.
    pub no_accel: bool,
}

/// `run_file`, on `machine` when given (diagnosis: the choice is still
/// made and recorded).
pub fn run_file_on(name: &str, data: &[u8], s: &Settings, force: Force, log: &mut Log) -> Run {
    let t0 = Instant::now();
    // FERRITE_SWEEP_SEED (a number) gives the bot other keys: a title that
    // fails under every seed is not the bot's luck.
    let seed = fnv(data) ^ std::env::var("FERRITE_SWEEP_SEED").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut log2: Log = log.as_ref().map(|_| Vec::new());
        let mut choice = match choose_with(name, data, s) {
            Ok(c) => c,
            Err(e) => return (None, None, Some(("file-error", e)), None, log2),
        };
        if let Some(m) = force.machine {
            choice.model = m;
            choice.tape_mode = s.tape_policy.mode(m);
        }
        if let Some(t) = force.tape_mode {
            choice.tape_mode = t;
        }
        let machine = |mode: Tape128Mode| {
            let mut m = Machine::new(choice.model);
            m.set_options(zx::Options {
                tape_sound: false,
                tape_128_mode: mode,
                tape_fast_load: (s.load == LoadPath::Trap && !force.no_traps) || force.traps,
                tape_accelerate: !force.no_accel,
                ..Default::default()
            });
            m.set_frame_skip(true);
            m
        };
        let mut m = machine(choice.tape_mode);
        let media = media_of(name);
        let t_load = Instant::now();
        if let Err(e) = m.load_file(name, data) {
            return (Some(choice), None, Some(("file-error", e)), None, log2);
        }
        let (tr, loaded_ms) = play_timed(&mut m, media, s, seed, &mut log2, t_load);
        (Some(choice), Some(tr), None, loaded_ms, log2)
    }));
    let host_ms = t0.elapsed().as_millis() as u64;
    match r {
        Ok((choice, trace, failure, load_host_ms, log2)) => {
            if let (Some(l), Some(l2)) = (log.as_mut(), log2) {
                l.extend(l2);
            }
            Run { choice, trace, failure, host_ms, load_host_ms }
        }
        Err(e) => {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "panic".into());
            Run { choice: None, trace: None, failure: Some(("emulator-panic", msg)), host_ms, load_host_ms: None }
        }
    }
}
