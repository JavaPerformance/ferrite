//! ZX Spectrum machines.
//!
//! This is the whole interface the desktop frontend uses. Pixel output is a
//! fixed-size ARGB framebuffer covering the full visible border; sound is
//! interleaved stereo f32 at a rate the frontend chooses (and may nudge).
//!
//! Accuracy: per-model contention (memory, no-MREQ and I/O cycles), the ULA
//! drawn as the beam reaches each 8-pixel column (multicolour, border
//! effects), the floating bus, 128K/+2A/+3 paging, AY, ULAplus, joysticks,
//! Kempston mouse, real tape signal playback plus ROM traps.

#![forbid(unsafe_code)]

mod bus;
mod debug;
mod files;
mod ld_bytes;
mod machine;
mod machine_hint;
mod option_hint;
mod perf;
mod pok;
mod roms;
mod rzx;
mod snapshot;
mod state;
mod tape_start;
mod timing;
mod video;

pub use debug::{Condition, StopReason, TraceEntry, WatchKind, Watchpoint};
pub use machine::Machine;
// Time travel (docs/studio/S4.md): exact states, input registers, write watch.
pub use bus::{InputRegs, WriteHit, INPUT_REGS};
pub use machine::MachineExtras;
pub use machine_hint::{
    assess, probe_48k, short_name, tape_clues, trial_run, Assessment, AyUse, Budget, Clue, ClueReason, CodeScan, Evidence,
    Extras, Known, Probe48, TapeClues, TrialRun, CALIBRATION, CANDIDATES, NAME_TAG, TRIAL_FRAMES,
};
pub use machine_hint::{signals, SIGNAL_CODE_AY, SIGNAL_CODE_PAGING, SIGNAL_PROBE, SIGNAL_TRIAL_AY, SIGNAL_TRIAL_PAGING};
pub use option_hint::{
    DeviceUse, OptionEvidence, OptionHint, OptionReason, Peripheral, PortSignals, OPTION_CODE, OPTION_STRONG, OPTION_WEAK,
};
pub use perf::{
    AccessKind, AddrCost, CallKind, CallNode, ContentionAt, PerfBin, PerfConfig, PerfEvent, PerfFrame, PerfKind, RoutineCost,
    PERF_BIN_T, PERF_CONT_BLOCK, PERF_MAX_EVENTS, PERF_MAX_RACE_EVENTS,
};
pub use pok::{parse_pok, Poke, Trainer};

/// The CPU crate, re-exported so frontends can name `zx::z80::Z80`.
pub use z80;
/// The DivMMC crate (SD card images: `zx::divmmc::fat::card_image`).
pub use zx_divmmc as divmmc;
/// The Beta 128 crate (TR-DOS disk images: `zx::beta::Disk`).
pub use zx_beta as beta;
/// Interface 1 / Microdrives, ZX Printer, light guns.
pub use zx_peripherals as peripherals;
pub use zx_sound::{AyChip, StereoMode};
pub use zx_tape::BlockInfo;

/// Framebuffer size: 256x192 paper with a 48-pixel border left and right,
/// 48 lines above and 56 below (the whole border a PAL TV can show). The
/// Timex TC2048 doubles the width (see `Machine::framebuffer_size`).
pub const SCREEN_WIDTH: usize = 352;
pub const SCREEN_HEIGHT: usize = 296;
/// Where the 256x192 paper area starts inside the framebuffer.
pub const PAPER_X: usize = 48;
pub const PAPER_Y: usize = 48;

/// Machine models.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Model {
    Spectrum16k,
    #[default]
    Spectrum48k,
    Spectrum128k,
    SpectrumPlus2,
    SpectrumPlus2A,
    SpectrumPlus3,
    Pentagon128,
    /// Timex Computer 2048 (Portugal): a 48K with the SCLD's extra screen
    /// modes (second screen, 8x1 hi-colour, 512x192 hi-res) and a built-in
    /// Kempston interface.
    TimexTc2048,
}

impl Model {
    pub const ALL: [Model; 8] = [
        Model::Spectrum16k,
        Model::Spectrum48k,
        Model::Spectrum128k,
        Model::SpectrumPlus2,
        Model::SpectrumPlus2A,
        Model::SpectrumPlus3,
        Model::Pentagon128,
        Model::TimexTc2048,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Model::Spectrum16k => "ZX Spectrum 16K",
            Model::Spectrum48k => "ZX Spectrum 48K",
            Model::Spectrum128k => "ZX Spectrum 128K",
            Model::SpectrumPlus2 => "ZX Spectrum +2",
            Model::SpectrumPlus2A => "ZX Spectrum +2A",
            Model::SpectrumPlus3 => "ZX Spectrum +3",
            Model::Pentagon128 => "Pentagon 128",
            Model::TimexTc2048 => "Timex TC2048",
        }
    }

    /// Short stable identifier for config files and the command line.
    pub fn id(self) -> &'static str {
        match self {
            Model::Spectrum16k => "16k",
            Model::Spectrum48k => "48k",
            Model::Spectrum128k => "128k",
            Model::SpectrumPlus2 => "plus2",
            Model::SpectrumPlus2A => "plus2a",
            Model::SpectrumPlus3 => "plus3",
            Model::Pentagon128 => "pentagon",
            Model::TimexTc2048 => "tc2048",
        }
    }

    pub fn from_id(id: &str) -> Option<Model> {
        Model::ALL.into_iter().find(|m| m.id() == id)
    }

    /// CPU clock in Hz.
    pub fn cpu_hz(self) -> f64 {
        match self {
            Model::Spectrum16k | Model::Spectrum48k | Model::Pentagon128 | Model::TimexTc2048 => 3_500_000.0,
            _ => 3_546_900.0,
        }
    }

    /// T-states per video frame.
    pub fn frame_tstates(self) -> u32 {
        match self {
            Model::Spectrum16k | Model::Spectrum48k | Model::TimexTc2048 => 69_888,
            Model::Pentagon128 => 71_680,
            _ => 70_908,
        }
    }

    /// Video frames per second (about 50.08 on the 48K, 50.02 on the 128K).
    pub fn frame_hz(self) -> f64 {
        self.cpu_hz() / self.frame_tstates() as f64
    }

    pub fn has_ay(self) -> bool {
        !self.is_48k_class()
    }

    /// 16K, 48K and the 48K-compatible Timex TC2048: no paging, no AY.
    pub fn is_48k_class(self) -> bool {
        matches!(self, Model::Spectrum16k | Model::Spectrum48k | Model::TimexTc2048)
    }

    /// Width of the framebuffer this model produces (the Timex's 512-pixel
    /// hi-res mode needs twice the usual 352).
    pub fn framebuffer_width(self) -> usize {
        if self == Model::TimexTc2048 { 2 * SCREEN_WIDTH } else { SCREEN_WIDTH }
    }
}

/// The 40 keys of the Spectrum keyboard. `Caps` is CAPS SHIFT, `Sym` is
/// SYMBOL SHIFT.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[rustfmt::skip]
pub enum Key {
    Caps, Z, X, C, V,
    A, S, D, F, G,
    Q, W, E, R, T,
    N1, N2, N3, N4, N5,
    N0, N9, N8, N7, N6,
    P, O, I, U, Y,
    Enter, L, K, J, H,
    Space, Sym, M, N, B,
}

impl Key {
    /// Half-row (0-7, address line A8..A15) and bit (0-4) in the matrix.
    pub fn row_bit(self) -> (usize, u8) {
        let i = self as usize;
        (i / 5, (i % 5) as u8)
    }
}

/// Joystick interfaces. Inputs use the Kempston bit layout:
/// see the `JOY_*` constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JoystickKind {
    /// Port 0x1F, active high.
    Kempston,
    /// Sinclair 1 = Interface 2 left port (player 1; also the +2's
    /// joystick 1) = keys 6, 7, 8, 9, 0 (left, right, down, up, fire).
    Sinclair1,
    /// Sinclair 2 = Interface 2 right port (player 2) = keys 1, 2, 3, 4, 5.
    Sinclair2,
    /// Protek/AGF cursor joystick = keys 5, 8, 6, 7, 0.
    Cursor,
    /// Fuller box, port 0x7F, active low.
    Fuller,
}

pub const JOY_RIGHT: u8 = 0x01;
pub const JOY_LEFT: u8 = 0x02;
pub const JOY_DOWN: u8 = 0x04;
pub const JOY_UP: u8 = 0x08;
pub const JOY_FIRE: u8 = 0x10;

/// Snapshot formats that can be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotFormat {
    /// zx-state (Spectaculator/Fuse), the most complete.
    Szx,
    /// .z80 version 3.
    Z80,
    /// .sna (48K or 128K).
    Sna,
}

impl SnapshotFormat {
    pub fn extension(self) -> &'static str {
        match self {
            SnapshotFormat::Szx => "szx",
            SnapshotFormat::Z80 => "z80",
            SnapshotFormat::Sna => "sna",
        }
    }
}

/// Machine options that can be changed at any time. Fields may be added:
/// construct it with `..Default::default()` (or modify a clone of
/// `Machine::options()`).
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Issue 2 keyboard (affects EAR/MIC read-back on port 0xFE; some old
    /// games need it).
    pub issue2: bool,
    /// Load standard-speed tape blocks instantly through a ROM trap.
    pub tape_fast_load: bool,
    /// SAVE writes its blocks to the saved tape
    /// ([`Machine::take_saved_tape`]) at once through a ROM trap, whatever
    /// `tape_fast_load` says. Off, the ROM saves in real time to the MIC
    /// output, which nothing records.
    pub tape_fast_save: bool,
    /// Start the tape when a ROM or custom loader starts polling EAR, stop
    /// it when loading has finished.
    pub tape_auto_play: bool,
    /// While the tape is playing and the CPU is in a loader's edge-detection
    /// loop, skip ahead to the next edge (turbo loaders load in seconds; the
    /// result is identical).
    pub tape_accelerate: bool,
    /// Mix the tape signal into the sound output.
    pub tape_sound: bool,
    pub ay_chip: AyChip,
    pub ay_stereo: StereoMode,
    /// 0.0 - 1.0.
    pub beeper_volume: f32,
    pub ay_volume: f32,
    /// Kempston mouse on ports 0xFADF/0xFBDF/0xFFDF.
    pub kempston_mouse: bool,
    /// ULAplus 64-colour palette (ports 0xBF3B/0xFF3B).
    pub ulaplus: bool,
    /// "Late" ULA timings (some 48K and 128K boards: the ULA runs one
    /// T-state later relative to the CPU). Early timings are the default.
    pub late_timings: bool,
    /// TurboSound: a second AY (write 0xFF / 0xFE to port 0xFFFD to choose
    /// the chip). On the 16K/48K the card brings both AYs, on the 128K
    /// ports, whatever `ay_on_48k` says.
    pub turbosound: bool,
    /// An AY on the 48K/16K (Melodik / Fuller-style add-on on the 128K
    /// ports 0xFFFD/0xBFFD).
    pub ay_on_48k: bool,
    /// Specdrum 8-bit sample DAC on port 0xDF (write).
    pub specdrum: bool,
    /// Covox 8-bit sample DAC on port 0xFB (write), as on Pentagons.
    pub covox: bool,
    /// How `load_file` starts a tape on the 128K models (128K, +2, +2A,
    /// +3, Pentagon 128).
    pub tape_128_mode: Tape128Mode,
}

/// How a tape is started on the 128K models (see [`TapeStart`]).
///
/// The 128 BASIC ROM keeps its ROM-switching routine and system variables
/// at 0x5B00-0x5BFF (the 48K's printer buffer). Many 48K games load over
/// that area; in 128 BASIC the next ROM switch then jumps into game data
/// and the game crashes, on a real 128K too. Owners loaded them from 48
/// BASIC entered with `USR 0`, which leaves 128K paging and the AY usable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Tape128Mode {
    /// Decide per tape: the TZX hardware block (0x33) first, then 128-only
    /// BASIC in the tape's first program (PLAY, SPECTRUM, RAM disk `!`),
    /// else USR 0.
    #[default]
    Auto,
    /// The 128K menu's tape loader: 128 BASIC (+3 BASIC on the +2A/+3).
    Basic128,
    /// 48 BASIC entered as `USR 0` does from 128 BASIC: the 48 BASIC ROM
    /// (ROM 1, ROM 3 on the +2A/+3) paged, paging not locked, so a 128K
    /// game can still page memory and play the AY.
    Usr0,
    /// The 128K's 48 BASIC mode: 48 BASIC ROM and bank zero, paging locked until reset.
    Basic48,
}

impl Tape128Mode {
    pub const ALL: [Tape128Mode; 4] = [Tape128Mode::Auto, Tape128Mode::Basic128, Tape128Mode::Usr0, Tape128Mode::Basic48];

    pub fn name(self) -> &'static str {
        match self {
            Tape128Mode::Auto => "Auto",
            Tape128Mode::Basic128 => "128 BASIC",
            Tape128Mode::Usr0 => "USR 0",
            Tape128Mode::Basic48 => "48 BASIC",
        }
    }

    /// Short stable identifier for config files and the command line.
    pub fn id(self) -> &'static str {
        match self {
            Tape128Mode::Auto => "auto",
            Tape128Mode::Basic128 => "128-basic",
            Tape128Mode::Usr0 => "usr0",
            Tape128Mode::Basic48 => "48-basic",
        }
    }

    /// Use the 48 BASIC ROM and its keyword-entry keyboard.
    pub fn uses_48_basic(self) -> bool {
        matches!(self, Self::Basic48 | Self::Usr0)
    }

    pub fn from_id(id: &str) -> Option<Tape128Mode> {
        Tape128Mode::ALL.into_iter().find(|m| m.id() == id)
    }
}

/// Why a tape was started in its mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TapeStartReason {
    /// `Options::tape_128_mode` (or `Machine::restart_tape`) asked for it.
    Chosen,
    /// TZX hardware block: does not run on this model.
    HardwareDoesNotRun,
    /// TZX hardware block: only 16K/48K machines listed.
    Hardware48kOnly,
    /// TZX hardware block: uses this model's 128K features.
    HardwareUses128k,
    /// A BASIC program on the tape has this 128 BASIC command (`PLAY`,
    /// `SPECTRUM`, or a RAM disk `LOAD !` and the like).
    Basic128Keyword(&'static str),
    /// Code on the tape pages the 128K's memory (port 0x7FFD or BANK_M).
    Pages128k,
    /// The file name has a 128K machine tag only, as in "(128K)".
    Name128k,
    /// The file name says it runs on the 48K as well, as in "(48K-128K)",
    /// and nothing on the tape needs 128 BASIC: USR 0.
    Name48k128k,
    /// A known 48K game whose I/O writes would page its code out on a 128K.
    NeedsPagingLock,
    /// None of the above: nothing on the tape needs 128 BASIC.
    No128Basic,
}

/// How [`Machine::load_file`] (or [`Machine::restart_tape`]) started a tape
/// on a 128K model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TapeStart {
    /// The resolved start mode (never `Auto`).
    pub mode: Tape128Mode,
    pub reason: TapeStartReason,
}

impl TapeStart {
    /// Why, as the end of a sentence: "nothing on the tape needs 128 BASIC".
    pub fn reason_text(&self) -> String {
        match self.reason {
            TapeStartReason::Chosen => "chosen in the settings".into(),
            TapeStartReason::HardwareDoesNotRun => "the tape's hardware info says it does not run on this model".into(),
            TapeStartReason::Hardware48kOnly => "the tape's hardware info lists only the 16K/48K".into(),
            TapeStartReason::HardwareUses128k => "the tape's hardware info says it uses the 128K's features".into(),
            TapeStartReason::Basic128Keyword(k) => format!("its BASIC uses {k}"),
            TapeStartReason::Pages128k => "its code pages the 128K's memory".into(),
            TapeStartReason::Name128k => "its file name marks it as a 128K title".into(),
            TapeStartReason::Name48k128k => "its file name says it runs on the 48K too, and nothing on the tape needs 128 BASIC".into(),
            TapeStartReason::NeedsPagingLock => "the game needs the 128K paging register locked".into(),
            TapeStartReason::No128Basic => "nothing on the tape needs 128 BASIC".into(),
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Options {
            issue2: false,
            tape_fast_load: true,
            tape_fast_save: true,
            tape_auto_play: true,
            tape_accelerate: true,
            tape_sound: true,
            ay_chip: AyChip::Ay8912,
            ay_stereo: StereoMode::Abc,
            beeper_volume: 0.8,
            ay_volume: 0.8,
            kempston_mouse: false,
            ulaplus: false,
            late_timings: false,
            turbosound: false,
            ay_on_48k: false,
            specdrum: false,
            covox: false,
            tape_128_mode: Tape128Mode::Auto,
        }
    }
}

/// What a frame did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStatus {
    /// The frame stopped early at a breakpoint (the debugger should open);
    /// the next `run_frame` continues the same frame.
    pub breakpoint: bool,
    /// A tape is playing and the program is reading it. The frontend may
    /// run frames faster than real time ("fast-forward while loading").
    pub tape_loading: bool,
}

/// How a frame's CPU time was spent (see `Machine::set_frame_usage`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameUsage {
    /// T-states in the frame.
    pub total: u32,
    /// T-states spent running instructions (including their wait states).
    pub busy: u32,
    /// T-states spent halted (waiting for the next interrupt).
    pub halted: u32,
    /// Wait states inserted by contention (part of `busy`).
    pub contention: u32,
    /// Busy T-states per scanline (index 0 = the line where the frame's
    /// interrupt happens; a 48K frame has 312 lines of 224 T-states).
    pub busy_per_line: Vec<u16>,
}

/// Result of [`Machine::load_file`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadInfo {
    pub kind: LoadKind,
    /// The machine model was changed to run the file (e.g. a 128K snapshot).
    pub model_changed: Option<Model>,
    /// Non-fatal notes for the status line.
    pub message: Option<String>,
    /// A tape started on a 128K model: in which mode, and why.
    pub tape_start: Option<TapeStart>,
}

/// More kinds may be added: match with a wildcard arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadKind {
    Snapshot,
    /// Inserted (and, if the machine was just reset, started with LOAD "").
    Tape,
    /// A .scr screen dump copied into screen memory.
    Screen,
    /// An .rzx input recording: it plays back until it ends (or
    /// `rzx_stop`), then the machine carries on under user control.
    Recording,
    /// A +3 disk image, inserted in drive A: (the model switches to the +3).
    Disk,
    /// A ROM image (custom ROM, or an Interface 2 cartridge for the 48K):
    /// the machine was power-cycled with it; `remove_custom_rom` undoes it.
    Rom,
}

/// One +3 disk drive, for the UI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriveStatus {
    /// File name of the inserted image.
    pub name: Option<String>,
    pub inserted: bool,
    /// Written to since inserted / last saved.
    pub modified: bool,
    pub write_protected: bool,
    /// The drive is being accessed (drive light).
    pub active: bool,
}

/// The inputs a program has read since the probe was last reset: what the
/// frontend's controls panel shows ("this game reads Q-T, A-G and SPACE",
/// "it reads a Kempston joystick").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputProbe {
    /// Keyboard half-rows selected by reads of port 0xFE, bit n for the
    /// row selected by address line A(8+n): 0 CAPS SHIFT-V, 1 A-G, 2 Q-T,
    /// 3 1-5 (also Sinclair 2 / right), 4 0-6 (Sinclair 1 / left), 5 P-Y,
    /// 6 ENTER-H, 7 SPACE-B. A read with all rows selected ("any key") sets
    /// all eight.
    pub rows: u8,
    /// Keyboard port reads counted (saturating).
    pub keyboard_reads: u32,
    /// The Kempston joystick port (A5-A7 low, e.g. 0x1F) was read.
    pub kempston: bool,
    /// The Fuller Box joystick port (0x7F) was read.
    pub fuller: bool,
}

/// RZX playback / recording state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RzxStatus {
    pub playing: bool,
    pub recording: bool,
    /// Frames played or recorded so far.
    pub frame: usize,
    /// Total frames of the recording being played (0 while recording).
    pub frames: usize,
    /// Frames whose fetch count or port reads did not match the recording
    /// (the playback has drifted from the recording machine).
    pub desyncs: usize,
}

/// Cheap tape deck summary (no block list).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TapeSummary {
    pub blocks: usize,
    pub current: usize,
    pub playing: bool,
}

/// Tape deck state for the tape browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TapeStatus {
    pub blocks: Vec<BlockInfo>,
    pub current: usize,
    pub playing: bool,
}
