//! The emulation thread.
//!
//! It owns the `zx::Machine` (created on the thread, so the machine need not
//! be `Send`), the gamepads and the producer end of the audio ring. The UI
//! thread talks to it with [`Command`]s and reads back a [`Status`], the
//! newest framebuffer and [`Event`]s. Running the machine on its own thread
//! keeps the sound fed while the window is being dragged, a file dialog is
//! open, or the compositor stops calling us back for a hidden window.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::audio::AudioSink;
use crate::config::{Config, CpuSpeed, Engine, FastAudio, Joystick, Speed};
use crate::input::gamepad::{Gamepads, PadInfo, PadState};
use crate::input::keyboard::ALL_KEYS;
use crate::pacing::{self, Decision, Pacer};
use crate::rewind::Rewind;

#[cfg(feature = "ai")]
mod ai;
#[cfg(feature = "llvm")]
mod basic;
mod debug;
mod net;
mod beta_save;
pub use beta_save::BetaFormat;
mod periph;
mod record;
mod source;
// Whole-session time travel (docs/studio/S4.md).
mod travel;
// The performance view's lab (S1 phases 2-3).
mod perf_jobs;

pub use debug::{Breakpoint, DebugCmd, DebugSnapshot, DebugView, describe_stop};
use debug::{DebugCache, History};
pub use net::{NetCmd, NetConfig, NetStatus};
pub use periph::{BetaStatus, DivmmcStatus, If1Status, PeriphCmd, PrinterStatus, beta_drive_name};
use record::Recorders;
pub use record::{RecKind, ffmpeg_available};
pub use source::{HeadlessSource, SourceCmd, SourceStatus};
pub use travel::{HitView, SearchView, TravelCmd, TravelStatus};

/// Highest CPU turbo while a tape is loading (see `cap_turbo_while_loading`).
const TAPE_TURBO_CAP: u32 = 8;

/// Settings the emulation thread needs (sent again whenever they change).
#[derive(Clone, Debug, PartialEq)]
pub struct EmuSettings {
    pub latency_s: f64,
    pub fast_forward: Speed,
    pub fast_audio: FastAudio,
    pub auto_fast_forward: bool,
    pub rewind: bool,
    pub rewind_seconds: u32,
    pub rewind_memory_mb: u32,
    pub rewind_speed: u32,
    pub gamepad_default: Joystick,
    pub gamepads: std::collections::BTreeMap<String, Joystick>,
    pub deadzone: f32,
    /// Pad button bindings (`InputCfg::pad_buttons`).
    pub pad_buttons: std::collections::BTreeMap<String, String>,
    /// Pads and the mouse joystick follow the joystick the game reads.
    pub joystick_auto: bool,
    pub cpu_speed: CpuSpeed,
    pub engine: Engine,
    pub native_basic: bool,
    pub exact_arithmetic: bool,
    /// Run-ahead frames (0-3).
    pub run_ahead: u32,
    /// Measure frame usage for the always-on budget bar.
    pub budget_overlay: bool,
}

impl EmuSettings {
    pub fn from_config(cfg: &Config) -> EmuSettings {
        EmuSettings {
            latency_s: cfg.audio.latency_ms as f64 / 1000.0,
            fast_forward: cfg.speed.fast_forward,
            fast_audio: cfg.speed.fast_audio,
            auto_fast_forward: cfg.tape.auto_fast_forward,
            rewind: cfg.speed.rewind,
            rewind_seconds: cfg.speed.rewind_seconds,
            rewind_memory_mb: cfg.speed.rewind_memory_mb,
            rewind_speed: cfg.speed.rewind_speed,
            gamepad_default: cfg.input.gamepad_default,
            gamepads: cfg.input.gamepads.clone(),
            deadzone: cfg.input.gamepad_deadzone,
            pad_buttons: cfg.input.pad_buttons.clone(),
            joystick_auto: cfg.input.joystick_auto,
            cpu_speed: cfg.machine.cpu_speed,
            engine: cfg.machine.engine,
            native_basic: cfg.machine.native_basic,
            exact_arithmetic: cfg.machine.exact_arithmetic,
            run_ahead: cfg.speed.run_ahead,
            budget_overlay: cfg.video.budget_overlay,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapeCmd {
    Play,
    Stop,
    Rewind,
    Seek(usize),
    Eject,
}

impl TapeCmd {
    /// Apply a deck control and acknowledge Play only if the tape can run.
    pub fn apply(self, machine: &mut zx::Machine) -> Option<Event> {
        match self {
            Self::Play => {
                machine.tape_play();
                if machine.tape_summary().is_some_and(|t| t.playing) {
                    return Some(Event::TapePlaying);
                }
            }
            Self::Stop => machine.tape_stop(),
            Self::Rewind => machine.tape_rewind(),
            Self::Seek(block) => machine.tape_seek(block),
            Self::Eject => machine.tape_eject(),
        }
        None
    }
}

pub enum Command {
    /// Spectrum keys held on the PC keyboard (bit per `zx::Key`).
    Keys(u64),
    /// Keyboard-emulated joystick: interface and `JOY_*` bits.
    KeyJoystick(Joystick, u8),
    /// The mouse as a joystick: its interface (None: the gamepads'),
    /// `JOY_*` bits (0x20 fire 2) and Spectrum keys from bound buttons.
    MouseJoystick {
        joystick: Option<Joystick>,
        bits: u8,
        keys: u64,
    },
    /// Back one frame in the rewind history.
    RewindFrame,
    /// Relative mouse movement (Spectrum pixels) and buttons.
    Mouse {
        dx: i32,
        dy: i32,
        buttons: u8,
    },
    LoadFile {
        name: String,
        data: Vec<u8>,
    },
    DebugTest { name: String, state: Arc<Vec<u8>>, info: Option<Arc<zxc_debug::DebugInfo>> },
    /// The next `LoadFile` starts a tape on a 128K model in this mode
    /// instead of the configured one (the library's "load in USR 0 mode").
    TapeModeOnce(zx::Tape128Mode),
    /// Rewind the tape and load it again from a reset in this mode.
    RestartTape(zx::Tape128Mode),
    SaveSnapshot {
        path: PathBuf,
        format: zx::SnapshotFormat,
    },
    SaveRecordedTape {
        path: PathBuf,
    },
    ClearRecordedTape,
    QuickSave {
        slot: u8,
        path: Option<PathBuf>,
    },
    QuickLoad {
        slot: u8,
        path: Option<PathBuf>,
    },
    /// Load a .pok cheat file (replaces the current cheats).
    LoadCheats {
        name: String,
        data: Vec<u8>,
    },
    /// Apply (`on`) or revert a trainer; `value` for trainers that ask for one.
    SetCheat {
        index: usize,
        on: bool,
        value: u8,
    },
    /// +3 disk drives (0 = A:, 1 = B:).
    DiskInsert {
        drive: usize,
        name: String,
        data: Vec<u8>,
    },
    DiskInsertBlank(usize),
    /// Write the drive's image to a file (and mark it saved).
    DiskSave {
        drive: usize,
        path: PathBuf,
    },
    DiskEject(usize),
    DiskWriteProtect(usize, bool),
    /// Write the screen as a 6912-byte .scr.
    SaveScreen {
        path: PathBuf,
    },
    /// Write the inserted tape as audio (File > Export > Tape as audio).
    ExportTapeWav {
        path: PathBuf,
        options: zx_tape::WavOptions,
    },
    /// Start recording input to an RZX file.
    RzxRecord,
    /// Stop recording and write the RZX file.
    RzxSave {
        path: PathBuf,
    },
    /// Stop RZX playback (the user takes over) or abandon a recording.
    RzxStop,
    SetModel(zx::Model),
    Reset {
        hard: bool,
    },
    Nmi,
    SetPaused(bool),
    TogglePause,
    SetSpeed(Speed),
    /// Fast-forward key held.
    FastForward(bool),
    ToggleFastForward,
    /// Rewind key held.
    Rewind(bool),
    SetOptions(zx::Options),
    SetSettings(EmuSettings),
    /// Replace the audio output (e.g. after the device came back), or drop it.
    SetAudio(Option<AudioSink>),
    Tape(TapeCmd),
    Debug(DebugCmd),
    /// Source-level debugging (breakpoints by line, steps by line, the
    /// source profile).
    Source(SourceCmd),
    /// The printer window is open (publish the paper).
    WatchPrinter(bool),
    /// Which optional data the UI wants in `Status`.
    Watch {
        tape: bool,
        debug: Option<DebugView>,
    },
    /// The performance view is on screen (Statistics, its overlay, the
    /// frame timeline): record frames and publish `Status::perf`.
    WatchPerf(bool),
    Perf(PerfCmd),
    /// Pace by the display: one frame every `k` vertical blanks (`None`: off).
    DisplaySync(Option<u32>),
    /// The display reached a vertical blank (display sync).
    Vblank,
    /// Start recording to `path`; GIFs keep every `gif_every`-th frame;
    /// `crop` is the visible part in 352-wide picture units.
    StartRecording {
        kind: RecKind,
        path: PathBuf,
        gif_every: u32,
        crop: [u32; 4],
    },
    StopRecording(RecKind),
    /// Back to the model's own ROM.
    RemoveCustomRom,
    /// DivMMC and Beta 128.
    Periph(PeriphCmd),
    Net(NetCmd),
    /// Test mode: stop after this frame (deterministic screenshots).
    StopAtFrame(u64),
    /// Put a picture on the Spectrum's screen (graphics studio).
    PutScreen(ScreenPut),
    /// The AI designer starts a request: pause and send the machine's
    /// model and state.
    #[cfg(feature = "ai")]
    AiBegin(std::sync::mpsc::Sender<(zx::Model, Vec<u8>)>),
    /// Show the designer's machine while it works.
    #[cfg(feature = "ai")]
    AiShow(ferrite_ai::SharedWorkspace),
    /// The request is over: take its machine's state (if any) and resume.
    #[cfg(feature = "ai")]
    AiEnd(Option<ferrite_ai::SharedWorkspace>),
    /// Whole-session time travel (timeline, reverse debugging, replays).
    Travel(TravelCmd),
    Quit,
}

/// The performance view's settings.
#[derive(Clone, Debug, PartialEq)]
pub enum PerfCmd {
    /// The running program's Kit telemetry (from its build's symbols and
    /// debug info), if any.
    Telemetry(Option<crate::perf::Telemetry>),
    /// Frames per update to meet (None: the frame module's rate, or the
    /// cadence seen most often).
    Target(Option<u32>),
    /// Start the statistics again.
    Reset,
    /// The lab: replays, A/B, the game loop, the model matrix, the report.
    Lab(crate::perf_lab::LabCmd, crate::perf_lab::Names),
}

/// A picture for the Spectrum's screen.
#[derive(Debug, Clone, PartialEq)]
pub enum ScreenPut {
    /// A .scr: 6912 bytes.
    Standard(Vec<u8>),
    /// Timex hi-colour: 6144 bitmap bytes, then 6144 attribute bytes (TC2048).
    HiColour(Vec<u8>),
    /// ULAplus: a .scr and 64 palette bytes (GRB332).
    UlaPlus(Vec<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub enum Event {
    Message(Level, String),
    Loaded {
        name: String,
        info: zx::LoadInfo,
    },
    /// `run_frame` stopped early (breakpoint, watchpoint, finished step).
    DebugStop(Option<zx::StopReason>),
    /// `StopAtFrame` reached.
    Stopped(u64),
    /// The user pressed Play and the deck is playing.
    TapePlaying,
    /// `RestartTape` done: how the tape now starts (None on the 48K models).
    TapeRestarted(Option<zx::TapeStart>),
    /// Bytes from the Interface 1's RS232 port.
    Rs232(Vec<u8>),
    /// A gamepad button bound to a command went down or up.
    Command(crate::ui::keys::Command, bool),
}

/// Frame budget: how the last frame's T-states were spent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageInfo {
    pub total: u32,
    pub busy: u32,
    pub halted: u32,
    pub contention: u32,
    /// Busy T-states per scanline (index 0 = the interrupt's line).
    pub lines: Arc<Vec<u16>>,
    /// Scanline index of framebuffer row 0.
    pub first_line: i32,
}

impl UsageInfo {
    /// The machine's last frame (frame usage measured).
    pub fn of(m: &zx::Machine) -> Option<UsageInfo> {
        let u = m.frame_usage()?;
        Some(UsageInfo {
            total: u.total,
            busy: u.busy,
            halted: u.halted,
            contention: u.contention,
            lines: Arc::new(u.busy_per_line.clone()),
            first_line: first_paper_line(m.model()) - zx::PAPER_Y as i32,
        })
    }
}

/// Scanline (from the interrupt) at which the 256x192 paper starts.
pub fn first_paper_line(m: zx::Model) -> i32 {
    match m {
        zx::Model::Spectrum128k | zx::Model::SpectrumPlus2 | zx::Model::SpectrumPlus2A | zx::Model::SpectrumPlus3 => 63,
        zx::Model::Pentagon128 => 80,
        _ => 64,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheatInfo {
    pub name: String,
    pub asks_value: bool,
    pub applied: bool,
}

#[derive(Clone, Debug, Default)]
pub struct AudioStatus {
    pub device_rate: u32,
    /// Smoothed queue level (ring + device chunk), ms.
    pub queue_ms: f32,
    pub target_ms: f32,
    /// Queue plus the device's own output latency, ms.
    pub latency_ms: f32,
    /// Rate correction in parts per million.
    pub correction_ppm: f32,
    pub underruns: u64,
    pub callback_frames: u32,
}

/// What the running program has read lately (the Controls tab): the
/// keyboard half-rows, the Kempston and Fuller joystick ports, over the
/// last few seconds of play (reset by loads, resets and model changes; a
/// tape being loaded does not count).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputSeen {
    /// Keyboard half-rows read (bit n: the row selected by A(8+n)).
    pub rows: u8,
    pub kempston: bool,
    pub fuller: bool,
    pub reads: u32,
    /// Share of frames that ended with the PC in the ROM (BASIC, the
    /// editor, a program waiting in a ROM routine).
    pub rom_share: f32,
    /// Seconds of play this covers.
    pub seconds: f32,
    /// Spectrum keys held now, per half-row (joystick mappings included).
    pub keys: [u8; 8],
    /// Counts loads, resets and model changes (the probe starts again).
    pub generation: u32,
}

/// The joystick a game reads, from what it was seen reading: the Kempston
/// or Fuller port; else the Sinclair rows (6-0, then 1-5), but only when
/// the game reads no other row (a menu reading 1-5 among other keys is
/// not a joystick, and a pad on Sinclair 2 would press its options). The
/// cursor joystick (5-8) reads like both Sinclair rows: never picked.
pub fn auto_joystick(seen: &InputSeen) -> Option<Joystick> {
    const NUMBER_ROWS: u8 = 0x18;
    if seen.kempston {
        Some(Joystick::Kempston)
    } else if seen.fuller {
        Some(Joystick::Fuller)
    } else if seen.rows == 0 || seen.rows & !NUMBER_ROWS != 0 {
        None
    } else if seen.rows & 0x10 != 0 {
        Some(Joystick::Sinclair1)
    } else {
        Some(Joystick::Sinclair2)
    }
}

/// Frames per probe window, and windows kept (about three seconds).
const PROBE_FRAMES: u32 = 50;
const PROBE_WINDOWS: usize = 3;

#[derive(Default)]
struct InputWatch {
    /// Finished windows: the probe, frames, frames ending in the ROM.
    windows: std::collections::VecDeque<(zx::InputProbe, u32, u32)>,
    frames: u32,
    rom: u32,
    generation: u32,
}

impl InputWatch {
    fn restart(&mut self, m: &mut zx::Machine) {
        self.windows.clear();
        self.frames = 0;
        self.rom = 0;
        self.generation = self.generation.wrapping_add(1);
        m.reset_input_probe();
    }

    fn frame(&mut self, m: &mut zx::Machine, loading: bool) {
        if loading {
            // The tape loader reads the EAR port: not the game's controls.
            if !self.windows.is_empty() || self.frames > 0 {
                self.restart(m);
            } else {
                m.reset_input_probe();
            }
            return;
        }
        self.frames += 1;
        if m.cpu().pc < 0x4000 {
            self.rom += 1;
        }
        if self.frames >= PROBE_FRAMES {
            self.windows.push_back((m.input_probe(), self.frames, self.rom));
            while self.windows.len() > PROBE_WINDOWS {
                self.windows.pop_front();
            }
            self.frames = 0;
            self.rom = 0;
            m.reset_input_probe();
        }
    }

    fn seen(&self, m: &zx::Machine) -> InputSeen {
        let cur = m.input_probe();
        let (mut p, mut frames, mut rom) = (cur, self.frames, self.rom);
        for (w, f, r) in &self.windows {
            p.rows |= w.rows;
            p.kempston |= w.kempston;
            p.fuller |= w.fuller;
            p.keyboard_reads = p.keyboard_reads.saturating_add(w.keyboard_reads);
            frames += f;
            rom += r;
        }
        InputSeen {
            rows: p.rows,
            kempston: p.kempston,
            fuller: p.fuller,
            reads: p.keyboard_reads,
            rom_share: if frames > 0 { rom as f32 / frames as f32 } else { 0.0 },
            seconds: frames as f32 / m.model().frame_hz() as f32,
            keys: m.key_matrix(),
            generation: self.generation,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    /// The joystick the game is seen reading (pads and the mouse joystick
    /// follow it when `joystick_auto`).
    pub auto_joystick: Option<Joystick>,
    pub model: zx::Model,
    pub paused: bool,
    /// Stopped by the debugger (breakpoint, Break, step).
    pub debug_stopped: bool,
    pub speed: Speed,
    pub fast_forward: bool,
    pub rewinding: bool,
    pub tape_loading: bool,
    /// Measured emulation speed, percent of real time.
    pub speed_pct: f32,
    pub frame: u64,
    /// Average / worst `run_frame` time over the last half second, ms.
    pub frame_ms: f32,
    pub frame_ms_max: f32,
    pub audio: Option<AudioStatus>,
    /// CPU speed multiplier in effect (turbo; 1 = real machine).
    pub cpu_multiplier: u32,
    /// Effective CPU clock, MHz.
    pub cpu_mhz: f32,
    pub engine: String,
    /// Native BASIC in the status line ("BASIC native", its speedup...).
    pub basic: Option<String>,
    /// The AI designer has the machine.
    pub ai: bool,
    /// Frames are paced by the display's vertical blank.
    pub display_synced: bool,
    pub has_custom_rom: bool,
    pub divmmc: Option<DivmmcStatus>,
    pub if1: Option<If1Status>,
    pub printer: Option<PrinterStatus>,
    pub light_gun: Option<zx::peripherals::LightGunKind>,
    pub beta: Option<BetaStatus>,
    pub net: Option<NetStatus>,
    /// The last frame's CPU usage (frame budget meter).
    pub usage: Option<UsageInfo>,
    /// The performance view's numbers and timeline (while it is watched).
    pub perf: Option<Arc<crate::perf::PerfStatus>>,
    /// Source-level debugging (when there is a build or a breakpoint).
    pub source: Option<Arc<SourceStatus>>,
    /// Active recordings and their length (s).
    pub recording: Vec<(RecKind, f32)>,
    /// Run-ahead in effect, and its cost per frame (ms).
    pub runahead_active: bool,
    pub runahead_ms: f32,
    pub rewind_available: bool,
    pub rewind_seconds: f32,
    pub rewind_mb: f32,
    pub recorded_tape_bytes: usize,
    /// RZX playback or recording in progress.
    pub rzx: Option<zx::RzxStatus>,
    /// +3 drives A: and B: (None on other models).
    pub disks: Option<[zx::DriveStatus; 2]>,
    /// Loaded .pok file and its trainers.
    pub cheat_file: Option<String>,
    pub cheats: Vec<CheatInfo>,
    /// A tape is in the deck / playing (always published).
    pub tape_inserted: bool,
    /// How the tape in the deck was started on a 128K model.
    pub tape_start: Option<zx::TapeStart>,
    pub tape_playing: bool,
    /// A tape loaded now would start (the machine sits in its ROM, or
    /// was just reset): the moment machine choice may switch models.
    pub tape_would_start: bool,
    /// Full tape state, only while the tape browser is open.
    pub tape: Option<zx::TapeStatus>,
    pub debug: Option<DebugSnapshot>,
    pub gamepads: Vec<PadInfo>,
    /// The keys and joysticks the program reads (Controls tab).
    pub input: InputSeen,
    /// The session history: timeline, searches, replay (docs/studio/S4.md).
    pub travel: Option<Arc<TravelStatus>>,
    /// A crash the detector saw and its walk-back (docs/studio/S8.md).
    pub crash: Option<Arc<crate::crash::CrashStatus>>,
}

pub struct FrameBuf {
    pub pixels: Vec<u32>,
    /// Framebuffer size (704 wide on the Timex TC2048, 352 otherwise).
    pub width: u32,
    pub height: u32,
    /// Increments with every published frame.
    pub seq: u64,
}

pub struct Shared {
    pub frame: Mutex<FrameBuf>,
    /// Notified after every published frame (display sync waits on it).
    pub frame_cv: std::sync::Condvar,
    status: Mutex<Status>,
    events: Mutex<Vec<Event>>,
    wake_pending: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
}

/// Lock, recovering the data if another thread panicked while holding it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn new(model: zx::Model, wake: Box<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(Self {
            frame: Mutex::new(FrameBuf {
                pixels: vec![0xFF00_0000; zx::SCREEN_WIDTH * zx::SCREEN_HEIGHT],
                width: zx::SCREEN_WIDTH as u32,
                height: zx::SCREEN_HEIGHT as u32,
                seq: 0,
            }),
            frame_cv: std::sync::Condvar::new(),
            status: Mutex::new(Status { model, ..Status::default() }),
            events: Mutex::new(Vec::new()),
            wake_pending: AtomicBool::new(false),
            wake,
        })
    }

    fn wake(&self) {
        if !self.wake_pending.swap(true, Ordering::AcqRel) {
            (self.wake)();
        }
    }

    fn event(&self, e: Event) {
        lock(&self.events).push(e);
        self.wake();
    }
}

/// Show a message from any thread.
pub fn post_message(shared: &Shared, level: Level, text: String) {
    shared.event(Event::Message(level, text));
}

/// The UI thread's handle.
pub struct EmuHandle {
    tx: Sender<Command>,
    pub shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl EmuHandle {
    /// Start the thread. `wake` is called (from the emulation thread) when a
    /// new frame or event is available; it is not called again until
    /// `clear_wake` has been called.
    pub fn spawn(
        model: zx::Model,
        options: zx::Options,
        settings: EmuSettings,
        audio: Option<AudioSink>,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> EmuHandle {
        let shared = Shared::new(model, wake);
        let (tx, rx) = mpsc::channel();
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name("emulation".into())
            .spawn(move || {
                let emu = Emu::new(model, options, settings, audio, rx, sh);
                emu.run();
            })
            .expect("spawning the emulation thread");
        EmuHandle { tx, shared, thread: Some(thread) }
    }

    pub fn send(&self, cmd: Command) {
        // The thread only stops on Quit; a send error means it is gone.
        let _ = self.tx.send(cmd);
    }

    /// A sender for other threads (e.g. building a card image).
    pub fn sender(&self) -> Sender<Command> {
        self.tx.clone()
    }

    pub fn clear_wake(&self) {
        self.shared.wake_pending.store(false, Ordering::Release);
    }

    pub fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut *lock(&self.shared.events))
    }

    pub fn status(&self) -> MutexGuard<'_, Status> {
        lock(&self.shared.status)
    }

    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    pub fn shutdown(&mut self) {
        self.send(Command::Quit);
        if let Some(t) = self.thread.take()
            && t.join().is_err()
        {
            log::error!("the emulation thread panicked");
        }
    }
}

impl Drop for EmuHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---------------------------------------------------------------------------

/// Crossfade length when stitching sound fragments together (sample frames).
const XFADE: usize = 64;

struct Emu {
    machine: zx::Machine,
    rx: Receiver<Command>,
    shared: Arc<Shared>,
    audio: Option<AudioSink>,
    pacer: Pacer,
    epoch: Instant,
    settings: EmuSettings,

    rewind: Rewind,
    rewind_supported: bool,
    rewind_hold: bool,
    rewind_next: f64,

    gamepads: Option<Gamepads>,
    pad_state: PadState,
    keys_kbd: u64,
    keys_applied: u64,
    key_joy: (Joystick, u8),
    /// The mouse joystick: interface (None: the pads'), bits, keys.
    mouse_joy: (Option<Joystick>, u8, u64),
    /// The joystick the game is seen reading (for `joystick_auto`).
    auto_joy: Option<Joystick>,
    joy_applied: [u8; 6],
    mouse: (i32, i32, u8),
    mouse_dirty: bool,

    paused: bool,
    debug_stopped: bool,
    stop_at: Option<u64>,
    speed: Speed,
    ff_hold: bool,
    ff_toggle: bool,
    tape_loading: bool,
    /// The previous loop iteration ran in real time (else resync the clock).
    realtime: bool,

    audio_buf: Vec<f32>,
    push_buf: Vec<f32>,
    /// Held-back end of the last fragment in skip mode (for the crossfade).
    tail: Vec<f32>,

    user_breakpoints: Vec<Breakpoint>,
    /// The breakpoints given to the machine (the user's and internal ones).
    applied_breakpoints: Vec<u16>,
    src: source::SourceState,
    #[cfg(feature = "llvm")]
    basic: Option<basic::NativeBasic>,
    #[cfg(feature = "ai")]
    ai_ws: Option<ferrite_ai::SharedWorkspace>,
    #[cfg(feature = "ai")]
    ai_was_paused: bool,
    watchpoints: Vec<zx::Watchpoint>,
    trace_cap: usize,
    profiling: bool,
    history: History,
    travel: travel::Travel,
    /// "Why did it crash?" (S8): the detector beside the history.
    crash: crate::crash::CrashWatch,
    dbg: DebugCache,
    recorders: Recorders,
    /// Run-ahead: smoothed cost (s) and when it may be retried after being
    /// too expensive; smoothed frame time (s).
    runahead_cost: f64,
    runahead_retry: Option<Instant>,
    frame_dt: f64,
    cheats: Vec<(zx::Trainer, bool)>,
    recorded_tape: Vec<u8>,
    quick_slots: [Option<Vec<u8>>; crate::config::QUICK_SLOTS as usize],

    watch_tape: bool,
    watch_debug: Option<DebugView>,
    tape_dirty: bool,
    /// `Command::TapeModeOnce`, for the next `LoadFile`.
    tape_mode_once: Option<zx::Tape128Mode>,
    input_watch: InputWatch,

    // Statistics.
    stat_start: Instant,
    stat_frames: u32,
    stat_time: Duration,
    stat_max: Duration,
    last_status: Instant,
    status: Status,
    next_pacing_log: f64,
    first_settings: bool,
    /// Loudest sample since the last pacing log (diagnostics).
    peak: f32,
    scratch_audio: Vec<f32>,
    /// Visible part of the picture for recordings (352-wide units).
    rec_crop: [u32; 4],
    quit: bool,
    net: Option<net::Net>,
    card_names: [Option<String>; 2],
    beta_names: [Option<String>; 4],
    beta_writes: beta_save::BetaWrites,
    beta_save_hold: bool,
    basic_rom_only: bool,
    beta_cat_at: Instant,
    mdr_names: [Option<String>; 8],
    printer_alphacom: bool,
    printer_rows: usize,
    printer_at: Instant,
    light_gun: Option<zx::peripherals::LightGunKind>,
    /// The printer window wants the paper image.
    watch_printer: bool,
    usage_on: bool,
    access_on: bool,
    /// The performance view: watched (recording), its numbers.
    watch_perf: bool,
    perf: crate::perf::PerfTracker,
    lab: crate::perf_lab::LabEngine,
    /// The build's telemetry as the UI sent it (the lab's loop goes in
    /// with it).
    perf_kit: Option<crate::perf::Telemetry>,
    /// Display sync: frames per vertical blank count, pending vblanks.
    display_sync: Option<u32>,
    vblanks: u32,
    last_vblank: f64,
    synced: bool,
    /// Adaptive turbo: smoothed frame time (s) and frames since the last change.
    turbo_dt: Option<f64>,
    turbo_frames: u32,
    /// CPU turbo is held at `TAPE_TURBO_CAP` while a tape loads.
    turbo_capped: bool,
    last_pad_poll: Instant,
    last_publish: Instant,
}

impl Emu {
    fn new(
        model: zx::Model,
        options: zx::Options,
        settings: EmuSettings,
        audio: Option<AudioSink>,
        rx: Receiver<Command>,
        shared: Arc<Shared>,
    ) -> Emu {
        let mut machine = zx::Machine::new(model);
        machine.set_options(options);
        let rate = audio.as_ref().map_or(48_000, |a| a.rate) as f64;
        machine.set_sample_rate(rate);
        let pacer = Pacer::new(model.frame_hz(), rate, settings.latency_s);
        let epoch = audio.as_ref().map_or_else(Instant::now, |a| a.stats.epoch);
        let mut gamepads = Gamepads::new();
        if let Some(g) = &mut gamepads {
            g.default = settings.gamepad_default;
            g.map = settings.gamepads.clone();
            g.deadzone = settings.deadzone;
            g.buttons = settings.pad_buttons.clone();
        }
        let mut emu = Emu {
            machine,
            rx,
            shared,
            audio,
            pacer,
            epoch,
            rewind: Rewind::new(1, 1),
            rewind_supported: true,
            rewind_hold: false,
            rewind_next: 0.0,
            gamepads,
            pad_state: PadState::default(),
            keys_kbd: 0,
            keys_applied: 0,
            key_joy: (Joystick::None, 0),
            mouse_joy: (None, 0, 0),
            auto_joy: None,
            joy_applied: [0; 6],
            mouse: (0, 0, 0),
            mouse_dirty: false,
            paused: false,
            debug_stopped: false,
            stop_at: None,
            speed: Speed::Normal,
            ff_hold: false,
            ff_toggle: false,
            tape_loading: false,
            realtime: false,
            audio_buf: Vec::with_capacity(8192),
            push_buf: Vec::with_capacity(8192),
            tail: Vec::new(),
            user_breakpoints: Vec::new(),
            applied_breakpoints: Vec::new(),
            src: source::SourceState::new(),
            #[cfg(feature = "llvm")]
            basic: None,
            #[cfg(feature = "ai")]
            ai_ws: None,
            #[cfg(feature = "ai")]
            ai_was_paused: false,
            watchpoints: Vec::new(),
            trace_cap: 0,
            profiling: false,
            history: History::new(),
            travel: travel::Travel::new(),
            crash: crate::crash::CrashWatch::new(),
            dbg: DebugCache::new(),
            recorders: Recorders::default(),
            runahead_cost: 0.0,
            runahead_retry: None,
            frame_dt: 0.0,
            cheats: Vec::new(),
            recorded_tape: Vec::new(),
            quick_slots: Default::default(),
            watch_tape: false,
            watch_debug: None,
            input_watch: InputWatch::default(),
            tape_dirty: true,
            tape_mode_once: None,
            stat_start: Instant::now(),
            stat_frames: 0,
            stat_time: Duration::ZERO,
            stat_max: Duration::ZERO,
            last_status: Instant::now(),
            status: Status { model, ..Status::default() },
            next_pacing_log: 0.0,
            first_settings: true,
            peak: 0.0,
            scratch_audio: Vec::new(),
            rec_crop: crate::config::Border::Full.crop(),
            quit: false,
            net: None,
            card_names: [None, None],
            beta_names: Default::default(),
            beta_writes: Default::default(),
            beta_save_hold: false,
            basic_rom_only: false,
            beta_cat_at: Instant::now(),
            mdr_names: Default::default(),
            printer_alphacom: false,
            printer_rows: usize::MAX,
            printer_at: Instant::now(),
            light_gun: None,
            watch_printer: false,
            usage_on: false,
            access_on: false,
            watch_perf: false,
            perf: crate::perf::PerfTracker::new(),
            lab: Default::default(),
            perf_kit: None,
            display_sync: None,
            vblanks: 0,
            last_vblank: f64::NEG_INFINITY,
            synced: false,
            turbo_dt: None,
            turbo_frames: 0,
            turbo_capped: false,
            last_pad_poll: Instant::now(),
            last_publish: Instant::now(),
            settings: settings.clone(),
        };
        emu.apply_settings(settings);
        emu.update_resume_threshold();
        emu
    }

    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    fn run(mut self) {
        while !self.quit {
            loop {
                match self.rx.try_recv() {
                    Ok(cmd) => self.handle(cmd),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => self.quit = true,
                }
                if self.quit {
                    return;
                }
            }
            self.finish_beta_writes();
            if self.beta_save_hold {
                self.wait(0.01);
                continue;
            }
            self.check_audio();
            self.poll_inputs();
            // A history search, or the timeline being dragged: the machine waits.
            if self.travel_busy() {
                self.travel_work();
                continue;
            }
            let producing =
                !(self.paused || self.debug_stopped || self.stop_at.is_some_and(|f| self.machine.frame_count() >= f))
                    && self.effective_speed().factor().is_some()
                    && !(self.rewind_hold && self.rewind_supported && self.settings.rewind);
            if let Some(a) = &self.audio {
                a.stats.idle.store(!producing, Ordering::Relaxed);
            }

            if self.rewind_hold
                && self.rewind_supported
                && self.settings.rewind
                && !self.rzx_active()
                && self.net.is_none()
            {
                self.realtime = false;
                let now = self.now();
                if now >= self.rewind_next {
                    self.rewind_next = now.max(self.rewind_next) + self.pacer.frame_period();
                    self.rewind_step();
                } else {
                    self.wait((self.rewind_next - now).min(0.01));
                }
                continue;
            }
            if self.paused || self.debug_stopped || self.stop_at.is_some_and(|f| self.machine.frame_count() >= f) {
                self.realtime = false;
                #[cfg(feature = "ai")]
                self.ai_mirror();
                self.publish_status(false);
                self.wait(0.02);
                continue;
            }

            match self.effective_speed().factor() {
                None => {
                    // As fast as possible, silent.
                    self.realtime = false;
                    self.run_frames(1, FrameAudio::Discard, true);
                }
                Some(n) => {
                    let now = self.now();
                    if !self.realtime {
                        self.realtime = true;
                        self.pacer.resync(now);
                        self.flush_tail();
                    }
                    let queued = self.queued(now);
                    let starved = self.audio.as_ref().is_some_and(|a| a.stats.starved.load(Ordering::Relaxed));
                    // Display sync while vertical blanks keep coming (a hidden
                    // window gets none: fall back to the clock).
                    let k = self.display_sync.unwrap_or(1);
                    self.synced = n == 1
                        && self.display_sync.is_some()
                        && now - self.last_vblank < 3.0 * self.pacer.frame_period();
                    let decision = if self.synced {
                        let ready = self.vblanks >= k;
                        let d = self.pacer.poll_synced(now, queued, starved, ready);
                        if d == Decision::Run && ready {
                            self.vblanks -= k;
                        }
                        d
                    } else {
                        self.pacer.poll(now, queued, starved)
                    };
                    match decision {
                        Decision::Run => {
                            if let (Some(q), Some(a)) = (queued, &self.audio) {
                                let ratio = self.pacer.frame_done(q);
                                self.machine.set_sample_rate(a.rate as f64 * ratio);
                            }
                            let mode = match (queued, n) {
                                (Some(q), _) if self.pacer.overfull(q) => FrameAudio::Discard,
                                (None, _) => FrameAudio::Discard,
                                (_, 1) => FrameAudio::Play,
                                _ => match self.settings.fast_audio {
                                    FastAudio::Mute => FrameAudio::Silence,
                                    FastAudio::Skip => FrameAudio::Fragment,
                                },
                            };
                            self.run_frames(n, mode, false);
                        }
                        Decision::Wait(d) => self.wait(d),
                        Decision::Refill(frames) => self.push_silence(frames),
                    }
                    self.log_pacing(now, queued);
                }
            }
        }
    }

    fn log_pacing(&mut self, now: f64, queued: Option<f64>) {
        if now < self.next_pacing_log || !log::log_enabled!(log::Level::Debug) {
            return;
        }
        self.next_pacing_log = now + 1.0;
        let s = self.pacer.stats;
        let (under, cb, dev) = self.audio.as_ref().map_or((0, 0, 0), |a| {
            (
                a.stats.underruns.load(Ordering::Relaxed),
                a.stats.last_frames.load(Ordering::Relaxed),
                a.stats.device_latency_us.load(Ordering::Relaxed),
            )
        });
        log::debug!(
            "pacing: q={:.0} avg={:.0} target={:.0} ratio={:.5} clock={} guard={} refills={} resyncs={} underruns={} cb_frames={} dev_latency_us={} peak={:.3}",
            queued.unwrap_or(-1.0),
            self.pacer.queue_avg().unwrap_or(-1.0),
            self.pacer.target_frames(),
            self.pacer.ratio(),
            s.clock,
            s.guard,
            s.refills,
            s.resyncs,
            under,
            cb,
            dev,
            std::mem::take(&mut self.peak)
        );
    }

    fn effective_speed(&self) -> Speed {
        if self.net.is_some() {
            Speed::Normal
        } else if self.ff_hold || self.ff_toggle {
            self.settings.fast_forward
        } else if self.tape_loading && self.settings.auto_fast_forward {
            Speed::Unlimited
        } else {
            self.speed
        }
    }

    /// Sample frames queued for playback (ring + unplayed part of the device chunk).
    fn queued(&self, now: f64) -> Option<f64> {
        let a = self.audio.as_ref()?;
        let st = &a.stats;
        let ring = a.queued_frames() as f64;
        let chunk = st.last_frames.load(Ordering::Relaxed) as f64;
        let since = now - st.last_callback_ns.load(Ordering::Relaxed) as f64 * 1e-9;
        Some(pacing::queued_estimate(ring, chunk, since, a.rate as f64))
    }

    /// Sleep up to `seconds`, waking early for commands.
    fn wait(&mut self, seconds: f64) {
        let d = Duration::from_secs_f64(seconds.max(0.0));
        // Channel timeouts are coarse on some systems: sleep the last
        // stretch with the (high resolution) thread sleep.
        let coarse = d.saturating_sub(Duration::from_millis(2));
        if !coarse.is_zero() {
            match self.rx.recv_timeout(coarse) {
                Ok(cmd) => {
                    self.handle(cmd);
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.quit = true;
                    return;
                }
            }
        }
        let rest = d.saturating_sub(coarse);
        if !rest.is_zero() {
            std::thread::sleep(rest);
        }
    }

    fn check_audio(&mut self) {
        if self.audio.as_ref().is_some_and(|a| a.stats.failed.load(Ordering::Relaxed)) {
            log::warn!("audio device failed; pacing by timer");
            self.audio = None;
            self.realtime = false;
        }
    }

    fn update_resume_threshold(&self) {
        if let Some(a) = &self.audio {
            let t = (self.pacer.target_frames() * 0.5) as u32;
            a.stats.resume_frames.store(t.max(64), Ordering::Relaxed);
        }
    }

    fn apply_settings(&mut self, s: EmuSettings) {
        self.pacer.set_latency(s.latency_s);
        self.update_resume_threshold();
        let frames = (s.rewind_seconds as f64 * self.machine.model().frame_hz()) as usize;
        self.rewind.configure(frames, s.rewind_memory_mb as usize * 1024 * 1024);
        if !s.rewind {
            self.rewind.clear();
        }
        if let Some(g) = &mut self.gamepads {
            g.default = s.gamepad_default;
            g.map = s.gamepads.clone();
            g.deadzone = s.deadzone;
            g.buttons = s.pad_buttons.clone();
        }
        if s.engine != self.settings.engine || self.first_settings {
            match make_engine(s.engine) {
                Some(e) => self.machine.set_engine(e),
                None => self.machine.set_default_engine(),
            }
        }
        #[cfg(feature = "llvm")]
        if s.native_basic && self.basic.is_none() {
            self.basic = Some(basic::NativeBasic::new());
        }
        if s.cpu_speed != self.settings.cpu_speed || self.first_settings {
            if let Some(m) = s.cpu_speed.multiplier() {
                self.machine.set_cpu_speed(m);
            }
            self.turbo_dt = None;
            self.turbo_frames = 0;
        }
        self.first_settings = false;
        self.settings = s;
        self.apply_usage();
        self.sync_breakpoints();
    }

    /// Loaders that count interrupts between blocks (or HALT for them)
    /// fail when the CPU runs far faster than the 50 Hz interrupts while the
    /// tape plays its real signal: the compatibility sweep found titles
    /// that load at 8x and fail from 64x. So while a tape loads, CPU turbo
    /// is held at 8x (frame fast-forward still speeds up whole frames), and
    /// the chosen speed comes back when loading ends.
    fn cap_turbo_while_loading(&mut self) {
        if self.tape_loading && self.machine.cpu_speed() > TAPE_TURBO_CAP {
            self.machine.set_cpu_speed(TAPE_TURBO_CAP);
            self.turbo_capped = true;
        } else if !self.tape_loading && self.turbo_capped {
            self.turbo_capped = false;
            // "Max" has no fixed multiplier: adapt_turbo raises it again.
            if let Some(m) = self.settings.cpu_speed.multiplier() {
                self.machine.set_cpu_speed(m);
            }
            self.turbo_dt = None;
            self.turbo_frames = 0;
        }
    }

    /// Adaptive turbo ("Max"): keep the emulation within ~70 % of the time
    /// each frame has (`frames` emulated per real-time frame).
    fn adapt_turbo(&mut self, dt: Duration, frames: u32) {
        if self.settings.cpu_speed != CpuSpeed::Max || self.machine.rzx_status().is_some() {
            return;
        }
        let budget = 0.7 * self.pacer.frame_period() / frames.max(1) as f64;
        let dt = dt.as_secs_f64().max(1e-6);
        let avg = self.turbo_dt.map_or(dt, |a| a * 0.8 + dt * 0.2);
        self.turbo_dt = Some(avg);
        self.turbo_frames += 1;
        let m = self.machine.cpu_speed() as f64;
        let new = if dt > budget * 1.2 {
            // Over budget: back off at once.
            m * (budget / dt).max(0.5)
        } else if self.turbo_frames >= 5 {
            m * (budget / avg).clamp(0.5, 2.0)
        } else {
            return;
        };
        let top = if self.tape_loading { TAPE_TURBO_CAP as f64 } else { 4096.0 };
        let new = new.round().clamp(1.0, top);
        if new != m {
            self.machine.set_cpu_speed(new as u32);
            // Frame time scales with the multiplier (for busy programs).
            self.turbo_dt = Some(avg * new / m);
            self.turbo_frames = 0;
        }
    }

    /// `Machine::load_file`, in the `TapeModeOnce` mode if one was asked for.
    fn load_file_once(&mut self, name: &str, data: &[u8]) -> Result<zx::LoadInfo, String> {
        let Some(mode) = self.tape_mode_once.take() else { return self.machine.load_file(name, data) };
        let options = self.machine.options().clone();
        self.machine.set_options(zx::Options { tape_128_mode: mode, ..options.clone() });
        let r = self.machine.load_file(name, data);
        self.machine.set_options(options);
        r
    }

    fn msg(&self, level: Level, text: impl Into<String>) {
        let text = text.into();
        match level {
            Level::Info => log::info!("{text}"),
            Level::Warning => log::warn!("{text}"),
            Level::Error => log::error!("{text}"),
        }
        self.shared.event(Event::Message(level, text));
    }

    fn handle(&mut self, cmd: Command) {
        if matches!(
            cmd,
            Command::LoadFile { .. }
                | Command::RestartTape(_)
                | Command::Reset { .. }
                | Command::SetModel(_)
                | Command::QuickLoad { .. }
                | Command::Rewind(true)
                | Command::Net(_)
        ) {
            self.basic_cancel();
        }
        if matches!(
            cmd,
            Command::LoadFile { .. }
                | Command::RestartTape(_)
                | Command::Reset { .. }
                | Command::SetModel(_)
                | Command::QuickLoad { .. }
        ) {
            self.input_watch.restart(&mut self.machine);
        }
        // Time travel: what the command may change (noted afterwards).
        let travel_pending = self.travel_before_cmd(&cmd);
        match cmd {
            Command::Travel(c) => self.travel_cmd(c),
            Command::Keys(k) => self.keys_kbd = k,
            Command::KeyJoystick(j, bits) => self.key_joy = (j, bits),
            Command::MouseJoystick { joystick, bits, keys } => self.mouse_joy = (joystick, bits, keys),
            Command::RewindFrame => self.rewind_frame(),
            Command::Mouse { dx, dy, buttons } => {
                self.mouse.0 += dx;
                self.mouse.1 += dy;
                self.mouse.2 = buttons;
                self.mouse_dirty = true;
            }
            Command::LoadFile { .. } | Command::RestartTape(_) if self.net.as_ref().is_some_and(|n| !n.is_host()) => {
                self.tape_mode_once = None;
                self.msg(Level::Warning, "During netplay only the host loads games");
            }
            Command::DebugTest { name, state, info } => {
                if self.net.is_some() || self.rzx_active() {
                    self.msg(Level::Warning, "End netplay or the RZX session before starting a unit test");
                } else if let Err(e) = self.machine.load_state(&state) {
                    self.msg(Level::Error, format!("Cannot debug {name}: {e}"));
                } else {
                    self.basic_cancel();
                    self.input_watch.restart(&mut self.machine);
                    self.machine.tape_eject();
                    self.machine.set_cpu_speed(1);
                    self.model_changed(self.machine.model());
                    self.tape_dirty = true;
                    self.history = History::new();
                    self.rewind.clear();
                    self.src.stop = None;
                    self.source(SourceCmd::SetBuild(None));
                    self.source(SourceCmd::SetDebugInfo(info));
                    self.travel_loaded(&name, &[], zx::LoadKind::Snapshot);
                    self.debug(DebugCmd::Break);
                    let pc = self.machine.cpu().pc;
                    self.src.stop = Some(zxdb::Stop { kind: zxdb::StopKind::Step, pc, at: self.src.engine.location(pc), mid_line: false });
                    self.publish_status(true);
                    self.publish_frame();
                    self.msg(Level::Info, format!("{name}: paused at test entry. Step out to inspect its return."));
                }
            }
            Command::TapeModeOnce(mode) => self.tape_mode_once = Some(mode),
            Command::RestartTape(mode) => match self.machine.restart_tape(mode) {
                Ok(start) => {
                    self.net_after_load(zx::LoadKind::Tape);
                    // The reset undid the pokes; the cheats stay listed.
                    for c in &mut self.cheats {
                        c.1 = false;
                    }
                    self.rewind.clear();
                    self.keys_applied = 0;
                    self.joy_applied = [0; 6];
                    self.debug_stopped = false;
                    self.tape_dirty = true;
                    self.publish_status(true);
                    self.shared.event(Event::TapeRestarted(start));
                }
                Err(e) => self.msg(Level::Warning, format!("Cannot reload the tape: {e}")),
            },
            Command::LoadFile { name, data } => match self.load_file_once(&name, &data) {
                Ok(info) => {
                    self.net_after_load(info.kind);
                    self.travel_loaded(&name, &data, info.kind);
                    // Cheats belong to the previous program.
                    if info.kind != zx::LoadKind::Screen {
                        self.cheats.clear();
                        self.status.cheat_file = None;
                    }
                    if let Some(m) = info.model_changed {
                        self.model_changed(m);
                    }
                    self.rewind.clear();
                    self.tape_dirty = true;
                    self.shared.event(Event::Loaded { name, info });
                }
                Err(e) => self.msg(Level::Error, format!("{name}: {e}")),
            },
            Command::SaveSnapshot { path, format } => match self.machine.save_snapshot(format) {
                Ok(data) => match std::fs::write(&path, data) {
                    Ok(()) => self.msg(Level::Info, format!("Snapshot saved to {}", path.display())),
                    Err(e) => self.msg(Level::Error, format!("{}: {e}", path.display())),
                },
                Err(e) => self.msg(Level::Error, format!("Cannot save snapshot: {e}")),
            },
            Command::SaveRecordedTape { path } => {
                self.collect_saved_tape();
                if self.recorded_tape.is_empty() {
                    self.msg(Level::Warning, "Nothing has been saved to tape yet");
                } else {
                    match std::fs::write(&path, &self.recorded_tape) {
                        Ok(()) => self.msg(Level::Info, format!("Tape saved to {}", path.display())),
                        Err(e) => self.msg(Level::Error, format!("{}: {e}", path.display())),
                    }
                }
            }
            Command::ClearRecordedTape => self.recorded_tape.clear(),
            Command::LoadCheats { name, data } => match zx::parse_pok(&data) {
                Ok(t) if t.is_empty() => self.msg(Level::Warning, format!("{name}: no cheats in this file")),
                Ok(t) => {
                    self.revert_cheats();
                    let n = t.len();
                    self.cheats = t.into_iter().map(|t| (t, false)).collect();
                    self.status.cheat_file = Some(name.clone());
                    self.msg(Level::Info, format!("{n} cheats from {name} (Machine > Cheats)"));
                }
                Err(e) => self.msg(Level::Error, format!("{name}: {e}")),
            },
            Command::SetCheat { index, on, value } => {
                if let Some((t, applied)) = self.cheats.get_mut(index) {
                    if on {
                        self.machine.apply_trainer(t, value);
                    } else if *applied {
                        self.machine.revert_trainer(t);
                    }
                    *applied = on;
                }
                self.publish_status(true);
            }
            Command::DiskInsert { drive, name, data } => match self.machine.disk_insert(drive, &name, &data) {
                Ok(()) => self.msg(Level::Info, format!("{name} in drive {}", drive_name(drive))),
                Err(e) => self.msg(Level::Error, format!("{name}: {e}")),
            },
            Command::DiskInsertBlank(drive) => match self.machine.disk_insert_blank(drive) {
                Ok(()) => self.msg(Level::Info, format!("Blank disk in drive {}", drive_name(drive))),
                Err(e) => self.msg(Level::Error, format!("Drive {}: {e}", drive_name(drive))),
            },
            Command::DiskSave { drive, path } => match self.machine.disk_image(drive) {
                Some(img) => match std::fs::write(&path, img) {
                    Ok(()) => {
                        self.machine.disk_saved(drive);
                        self.msg(Level::Info, format!("Disk saved to {}", path.display()));
                    }
                    Err(e) => self.msg(Level::Error, format!("{}: {e}", path.display())),
                },
                None => self.msg(Level::Warning, format!("No disk in drive {}", drive_name(drive))),
            },
            Command::DiskEject(drive) => {
                // A modified image was either saved (DiskSave first) or discarded by the user.
                let _ = self.machine.disk_eject(drive);
            }
            Command::DiskWriteProtect(drive, on) => {
                self.machine.disk_set_write_protected(drive, on);
                self.publish_status(true);
            }
            Command::ExportTapeWav { path, options } => match self.machine.tape_image().map(|t| t.to_wav(&options)) {
                None => self.msg(Level::Warning, "No tape is inserted"),
                Some(Err(e)) => self.msg(Level::Error, format!("Cannot write the tape as audio: {e}")),
                Some(Ok(data)) => match std::fs::write(&path, data) {
                    Ok(()) => self.msg(Level::Info, format!("Tape written as audio to {}", path.display())),
                    Err(e) => self.msg(Level::Error, format!("{}: {e}", path.display())),
                },
            },
            Command::SaveScreen { path } => {
                let scr = self.machine.save_screen();
                match std::fs::write(&path, scr) {
                    Ok(()) => self.msg(Level::Info, format!("Screen saved to {}", path.display())),
                    Err(e) => self.msg(Level::Error, format!("{}: {e}", path.display())),
                }
            }
            Command::RzxRecord => match self.machine.rzx_start_recording() {
                Ok(()) => self.msg(Level::Info, "Recording input (RZX); File > Stop recording saves it"),
                Err(e) => self.msg(Level::Error, format!("Cannot record: {e}")),
            },
            Command::RzxSave { path } => match self.machine.rzx_stop_recording() {
                Some(data) => match std::fs::write(&path, data) {
                    Ok(()) => self.msg(Level::Info, format!("Recording saved to {}", path.display())),
                    Err(e) => self.msg(Level::Error, format!("{}: {e}", path.display())),
                },
                None => self.msg(Level::Warning, "Not recording"),
            },
            Command::RzxStop => {
                let was = self.machine.rzx_status();
                self.machine.rzx_stop();
                match was {
                    Some(s) if s.recording => self.msg(Level::Info, "Recording abandoned"),
                    Some(_) => self.msg(Level::Info, "Playback stopped; you have control"),
                    None => {}
                }
            }
            Command::QuickSave { slot, path } => self.quick_save(slot, path),
            Command::QuickLoad { slot, path } => self.quick_load(slot, path),
            Command::SetModel(m) => {
                self.machine.set_model(m);
                self.model_changed(m);
                self.rewind.clear();
                self.debug_stopped = false;
            }
            Command::Reset { .. } if self.net.as_ref().is_some_and(|n| !n.is_host()) => {
                self.msg(Level::Warning, "During netplay only the host can reset");
            }
            Command::Reset { hard } => {
                self.machine.reset(hard);
                self.net_resync();
                self.keys_applied = 0;
                self.joy_applied = [0; 6];
                self.debug_stopped = false;
                self.tape_dirty = true;
            }
            Command::Nmi => self.machine.nmi(),
            Command::SetPaused(p) => self.paused = p,
            Command::TogglePause => self.paused = !self.paused,
            Command::SetSpeed(s) => self.speed = s,
            Command::FastForward(on) => self.ff_hold = on,
            Command::ToggleFastForward => self.ff_toggle = !self.ff_toggle,
            Command::Rewind(on) => {
                if on && !self.rewind_hold {
                    if self.net.is_some() {
                        self.msg(Level::Warning, "Rewind is off during netplay");
                    } else if self.rzx_active() {
                        self.msg(Level::Warning, "Rewind is off while an RZX recording plays or records");
                    } else if !self.settings.rewind {
                        self.msg(Level::Warning, "Rewind is turned off (Machine menu)");
                    } else if !self.rewind_supported {
                        self.msg(Level::Warning, "Rewind is not available: the machine cannot save its state yet");
                    }
                    self.rewind_next = self.now();
                }
                self.rewind_hold = on;
            }
            Command::SetOptions(o) => self.machine.set_options(o),
            Command::SetSettings(s) => self.apply_settings(s),
            Command::SetAudio(a) => {
                if let Some(a) = &a {
                    self.epoch = a.stats.epoch;
                    self.machine.set_sample_rate(a.rate as f64);
                    self.pacer = Pacer::new(self.machine.model().frame_hz(), a.rate as f64, self.settings.latency_s);
                }
                self.audio = a;
                self.realtime = false;
                self.update_resume_threshold();
            }
            Command::Tape(t) => {
                if let Some(event) = t.apply(&mut self.machine) {
                    self.shared.event(event);
                }
                self.tape_dirty = true;
            }
            Command::Debug(d) if self.net.is_some() && !matches!(d, DebugCmd::Run | DebugCmd::ResetProfile) => {
                self.msg(Level::Warning, "The debugger can only watch during netplay");
            }
            Command::Debug(d) => self.debug(d),
            Command::Source(c) => self.source(c),
            Command::Watch { tape, debug } => {
                self.watch_tape = tape;
                self.watch_debug = debug;
                self.apply_debug_view();
                self.tape_dirty = true;
                self.publish_status(true);
            }
            Command::WatchPerf(on) => {
                if on != self.watch_perf {
                    self.watch_perf = on;
                    self.perf.reset();
                    self.apply_perf();
                    self.publish_status(true);
                }
            }
            Command::Perf(c) => {
                match c {
                    // (No Kit telemetry: the loop found, if any.)
                    PerfCmd::Telemetry(t) => {
                        self.perf_kit = t.clone();
                        self.perf.set_telemetry(crate::perf_lab::with_loop(t, self.lab.detected()))
                    }
                    PerfCmd::Target(t) => self.perf.target = t,
                    PerfCmd::Reset => self.perf.reset(),
                    PerfCmd::Lab(c, names) => self.perf_lab(c, names),
                }
                self.apply_perf();
                self.publish_status(true);
            }
            Command::StopAtFrame(f) => self.stop_at = Some(f),
            Command::PutScreen(p) => self.put_screen(p),
            #[cfg(feature = "ai")]
            Command::AiBegin(reply) => self.ai_begin(reply),
            #[cfg(feature = "ai")]
            Command::AiShow(ws) => self.ai_show(ws),
            #[cfg(feature = "ai")]
            Command::AiEnd(ws) => self.ai_end(ws),
            Command::WatchPrinter(on) => {
                self.watch_printer = on;
                self.printer_at = Instant::now() - Duration::from_secs(1);
            }
            Command::DisplaySync(k) => {
                self.display_sync = k;
                self.vblanks = 0;
            }
            Command::Vblank => {
                let k = self.display_sync.unwrap_or(1);
                self.vblanks = (self.vblanks + 1).min(2 * k);
                self.last_vblank = self.now();
            }
            Command::Quit => {
                for m in self.recorders.stop_all() {
                    self.msg(Level::Info, m);
                }
                self.recorders.join();
                self.quit = true;
            }
            Command::StartRecording { kind, path, gif_every, crop } => {
                self.start_recording(kind, path, gif_every, crop)
            }
            Command::StopRecording(kind) => {
                if let Some(m) = self.recorders.stop(kind) {
                    self.msg(Level::Info, m);
                }
                self.publish_status(true);
            }
            Command::Periph(c) => {
                if let PeriphCmd::BasicRomOnly(on) = c {
                    self.basic_rom_only = on;
                }
                self.periph(c);
            }
            Command::Net(c) => {
                self.net_cmd(c);
                self.apply_perf();
            }
            Command::RemoveCustomRom => {
                self.machine.remove_custom_rom();
                self.keys_applied = 0;
                self.msg(Level::Info, "Custom ROM removed (power cycle)");
            }
        }
        self.travel_after_cmd(travel_pending);
    }

    fn model_changed(&mut self, m: zx::Model) {
        self.pacer.set_frame_hz(m.frame_hz());
        let frames = (self.settings.rewind_seconds as f64 * m.frame_hz()) as usize;
        self.rewind.configure(frames, self.settings.rewind_memory_mb as usize * 1024 * 1024);
        self.keys_applied = 0;
        self.joy_applied = [0; 6];
        self.status.model = m;
    }

    fn quick_save(&mut self, slot: u8, path: Option<PathBuf>) {
        let state = self.machine.save_state();
        if state.is_empty() {
            self.msg(Level::Warning, "Quick save is not available: the machine cannot save its state yet");
            return;
        }
        if let Some(path) = &path {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = std::fs::write(path, &state) {
                self.msg(Level::Warning, format!("Slot {slot} kept in memory only ({}: {e})", path.display()));
            }
        }
        if let Some(s) = self.quick_slots.get_mut(slot as usize - 1) {
            *s = Some(state);
        }
        self.msg(Level::Info, format!("Saved to slot {slot}"));
    }

    fn revert_cheats(&mut self) {
        for (t, applied) in &mut self.cheats {
            if *applied {
                self.machine.revert_trainer(t);
                *applied = false;
            }
        }
    }

    /// The machine's breakpoints: the user's, plus the RUN hook of native
    /// BASIC. Set only when the list changes.
    fn sync_breakpoints(&mut self) {
        if self.net.is_some() {
            return;
        }
        #[allow(unused_mut)]
        let mut pcs: Vec<u16> = self.user_breakpoints.iter().filter(|b| b.enabled).map(|b| b.addr).collect();
        #[cfg(feature = "llvm")]
        if self.native_basic_allowed() && !pcs.contains(&basic::RUN_CMD) {
            pcs.push(basic::RUN_CMD);
        }
        // With the source breakpoints (one condition per address: either
        // stops).
        let user: Vec<(u16, Option<String>)> = pcs
            .iter()
            .map(|&a| {
                let c = self
                    .user_breakpoints
                    .iter()
                    .find(|b| b.enabled && b.addr == a)
                    .map(|b| b.condition.trim().to_string());
                (a, c.filter(|c| !c.is_empty()))
            })
            .collect();
        let merged = zxdb::merge_breakpoints(&user, &self.src.engine.machine_breakpoints());
        let pcs: Vec<u16> = merged.iter().map(|(a, _)| *a).collect();
        if pcs != self.applied_breakpoints || merged != self.src.applied {
            self.machine.set_breakpoints(&pcs);
            self.machine.clear_breakpoint_conditions();
            for (a, c) in &merged {
                if let Some(c) = c
                    && let Err(e) = self.machine.set_breakpoint_condition(*a, Some(c))
                {
                    self.msg(Level::Error, format!("Breakpoint ${a:04X}: {e}"));
                }
            }
            self.applied_breakpoints = pcs;
            self.src.applied = merged;
        }
    }

    /// The machine is about to be replaced (load, reset, model...): a
    /// native BASIC program in progress is dropped.
    fn basic_cancel(&mut self) {
        #[cfg(feature = "llvm")]
        if let Some(nb) = self.basic.as_mut()
            && nb.cancel()
        {
            self.machine.set_cpu_held(false);
        }
    }

    /// Write a picture into screen memory. Timex hi-colour and ULAplus
    /// also need port writes (SCLD mode, palette), which the machine only
    /// takes from the CPU: a few instructions run from the start of screen
    /// memory (restored afterwards) with interrupts off, then the CPU state
    /// is put back.
    fn put_screen(&mut self, p: ScreenPut) {
        if self.rzx_active() || self.net.is_some() {
            self.msg(Level::Warning, "Not during RZX playback or netplay");
            return;
        }
        let timex = self.machine.model() == zx::Model::TimexTc2048;
        let ulaplus = self.machine.options().ulaplus;
        // LD BC,0xBF3B : LD A,reg : OUT (C),A : LD B,0xFF : LD A,val : OUT (C),A
        let ula_write = |code: &mut Vec<u8>, reg: u8, val: u8| {
            code.extend_from_slice(&[0x01, 0x3B, 0xBF, 0x3E, reg, 0xED, 0x79, 0x06, 0xFF, 0x3E, val, 0xED, 0x79]);
        };
        let mut code = Vec::new();
        let mut n = 0;
        match &p {
            ScreenPut::HiColour(_) if !timex => {
                self.msg(Level::Warning, "Timex hi-colour needs the Timex TC2048 (Machine menu)");
                return;
            }
            ScreenPut::UlaPlus(_) if !ulaplus => {
                self.msg(Level::Warning, "Enable ULAplus first (Machine > Hardware)");
                return;
            }
            ScreenPut::HiColour(_) => {
                code.extend_from_slice(&[0x3E, 0x02, 0xD3, 0xFF]); // LD A,2 : OUT (0xFF),A
                n += 2;
            }
            ScreenPut::UlaPlus(d) => {
                for (i, &v) in d[6912..6976].iter().enumerate() {
                    ula_write(&mut code, i as u8, v);
                    n += 6;
                }
                ula_write(&mut code, 0x40, 1); // palette mode on
                n += 6;
            }
            ScreenPut::Standard(_) => {
                if timex {
                    code.extend_from_slice(&[0x3E, 0x00, 0xD3, 0xFF]);
                    n += 2;
                }
                if ulaplus {
                    ula_write(&mut code, 0x40, 0);
                    n += 6;
                }
            }
        }
        if !code.is_empty() {
            let base = 0x4000u16;
            let saved: Vec<u8> = (0..code.len() as u16).map(|i| self.machine.peek(base + i)).collect();
            let cpu = self.machine.cpu_mut().clone();
            for (i, &b) in code.iter().enumerate() {
                self.machine.poke(base + i as u16, b);
            }
            {
                let c = self.machine.cpu_mut();
                c.pc = base;
                c.iff1 = false;
                c.iff2 = false;
                c.halted = false;
            }
            self.machine.run_instructions(n);
            for (i, &b) in saved.iter().enumerate() {
                self.machine.poke(base + i as u16, b);
            }
            *self.machine.cpu_mut() = cpu;
        }
        match &p {
            ScreenPut::Standard(d) | ScreenPut::UlaPlus(d) => self.machine.screen_mut().copy_from_slice(&d[..6912]),
            ScreenPut::HiColour(d) => {
                self.machine.screen_mut()[..6144].copy_from_slice(&d[..6144]);
                for (i, &b) in d[6144..12288].iter().enumerate() {
                    self.machine.poke(0x6000 + i as u16, b);
                }
            }
        }
        let when = if self.paused || self.debug_stopped { " (shown when the emulation runs)" } else { "" };
        self.msg(Level::Info, format!("Picture sent to the Spectrum's screen{when}"));
    }

    fn rzx_active(&self) -> bool {
        self.machine.rzx_status().is_some()
    }

    fn quick_load(&mut self, slot: u8, path: Option<PathBuf>) {
        if self.net.as_ref().is_some_and(|n| !n.is_host()) {
            self.msg(Level::Warning, "During netplay only the host can load");
            return;
        }
        if self.rzx_active() {
            self.msg(Level::Warning, "Quick load is off while an RZX recording plays or records (Machine > Stop RZX)");
            return;
        }
        let mem = self.quick_slots.get(slot as usize - 1).and_then(|s| s.clone());
        let data = mem.or_else(|| path.as_ref().and_then(|p| std::fs::read(p).ok()));
        let Some(data) = data else {
            self.msg(Level::Warning, format!("Slot {slot} is empty"));
            return;
        };
        match self.machine.load_state(&data) {
            Ok(()) => {
                let m = self.machine.model();
                if m != self.status.model {
                    self.model_changed(m);
                }
                self.debug_stopped = false;
                self.keys_applied = 0;
                self.msg(Level::Info, format!("Loaded slot {slot}"));
                self.net_resync();
                self.publish_frame();
            }
            Err(e) => self.msg(Level::Error, format!("Cannot load slot {slot}: {e}")),
        }
    }

    /// The interface for pads without their own choice and the mouse
    /// joystick: the one the game reads, if automatic and known.
    fn pad_default(&self) -> Joystick {
        match self.auto_joy {
            Some(j) if self.settings.joystick_auto => j,
            _ => self.settings.gamepad_default,
        }
    }

    fn poll_inputs(&mut self) {
        let default = self.pad_default();
        // Gamepads at up to 1 kHz (the loop spins much faster at unlimited speed).
        if let Some(g) = &mut self.gamepads
            && self.last_pad_poll.elapsed() >= Duration::from_millis(1)
        {
            self.last_pad_poll = Instant::now();
            g.default = default;
            self.pad_state = g.poll();
            for (c, pressed) in std::mem::take(&mut self.pad_state.commands) {
                self.shared.event(Event::Command(c, pressed));
            }
        }
        let keys = self.keys_kbd | self.pad_state.keys | self.mouse_joy.2;
        let mouse_iface = self.mouse_joy.0.unwrap_or(default);
        if self.net.is_some() {
            // Netplay: one joystick per player, whatever the local interfaces.
            let joy = self.pad_state.joy.iter().fold(0, |a, b| a | b)
                | self.mouse_joy.1
                | if self.key_joy.0 != Joystick::None { self.key_joy.1 } else { 0 };
            self.net_input(keys, joy);
            return;
        }
        let changed = keys ^ self.keys_applied;
        if changed != 0 {
            for k in ALL_KEYS {
                let b = crate::input::keyboard::bit(k);
                if changed & b != 0 {
                    self.machine.key(k, keys & b != 0);
                }
            }
            self.keys_applied = keys;
        }
        for (i, j) in Joystick::ALL.iter().enumerate() {
            let Some(kind) = j.kind() else { continue };
            let mut bits = self.pad_state.joy[i];
            if self.key_joy.0 == *j {
                bits |= self.key_joy.1;
            }
            if mouse_iface == *j {
                bits |= self.mouse_joy.1;
            }
            if bits != self.joy_applied[i] {
                self.machine.joystick(kind, bits);
                self.joy_applied[i] = bits;
            }
        }
    }

    fn apply_mouse(&mut self) {
        if self.mouse_dirty {
            let (dx, dy, b) = self.mouse;
            self.machine.mouse(dx, dy, b);
            self.mouse = (0, 0, b);
            self.mouse_dirty = false;
        }
    }

    fn capture_rewind(&mut self) {
        // The session history keeps everything (rewind walks it instead).
        if self.travel_replaces_rewind() {
            return;
        }
        if !self.settings.rewind || !self.rewind_supported || self.rzx_active() || self.net.is_some() {
            return;
        }
        let state = self.machine.save_state();
        if state.is_empty() {
            self.rewind_supported = false;
            log::info!("rewind disabled: save_state() returned no data");
        } else {
            self.rewind.push(state);
        }
    }

    /// Emulate `n` frames (one real-time frame's worth at speed `n`, or one
    /// frame of fast-forward when `unlimited`) and publish the picture.
    /// Frames nobody will see are emulated without drawing.
    fn run_frames(&mut self, n: u32, audio: FrameAudio, unlimited: bool) {
        let mut drawn = false;
        for i in 0..n {
            self.apply_mouse();
            self.capture_rewind();
            self.capture_history();
            self.travel_before_frame();
            let stop_next = self.stop_at.is_some_and(|f| self.machine.frame_count() + 1 >= f);
            let ahead = self.runahead_frames(n, unlimited);
            let draw = if unlimited {
                // Faster than real time: a picture every 2 ms is plenty.
                self.last_publish.elapsed() >= Duration::from_millis(2) || stop_next
            } else {
                (i + 1 == n || stop_next) && ahead == 0
            };
            // Recordings need every frame drawn.
            let draw_real = draw || self.recorders.wants_frames();
            self.machine.set_frame_skip(!draw_real);
            drawn |= draw;
            #[cfg(feature = "llvm")]
            self.basic_frame();
            let t0 = Instant::now();
            let (st, net_redraw) = if self.net.is_some() {
                let (_ran, redraw) = self.net_frame();
                (zx::FrameStatus::default(), Some(redraw))
            } else {
                (self.run_frame_source(), None)
            };
            let dt = t0.elapsed();
            self.travel_after_frame(st.breakpoint);
            if (self.watch_perf || self.perf.source.is_some()) && net_redraw.is_none() {
                self.perf.after_frame(&mut self.machine);
            }
            if !unlimited {
                self.adapt_turbo(dt, n);
            }
            self.frame_dt = self.frame_dt * 0.9 + dt.as_secs_f64() * 0.1;
            self.stat_time += dt;
            self.stat_max = self.stat_max.max(dt);
            self.stat_frames += 1;
            self.tape_loading = st.tape_loading;
            self.input_watch.frame(&mut self.machine, st.tape_loading);
            self.cap_turbo_while_loading();

            if net_redraw.is_none() {
                self.audio_buf.clear();
                self.machine.take_audio(&mut self.audio_buf);
            } else if net_redraw == Some(false) {
                drawn = false;
            }
            if !self.recorders.active().is_empty() {
                self.recorders.audio(&self.audio_buf);
            }
            if draw_real && self.recorders.wants_frames() && !st.breakpoint {
                let (w, _) = self.machine.framebuffer_size();
                let crop = scale_crop(self.rec_crop, w as u32);
                self.recorders.frame(self.machine.framebuffer(), w as u32, crop);
            }
            let last = i + 1 == n || st.breakpoint;
            match audio {
                FrameAudio::Play => self.push_audio_continuous(),
                FrameAudio::Fragment if last => self.push_audio_fragment(),
                FrameAudio::Silence if last => {
                    let len = self.audio_buf.len() / 2;
                    self.push_silence(len);
                }
                _ => {}
            }

            if self.machine.frame_count().is_multiple_of(25) {
                self.collect_saved_tape();
            }
            #[cfg(feature = "llvm")]
            if st.breakpoint && self.basic_breakpoint() {
                continue;
            }
            if st.breakpoint {
                self.debug_stop();
                drawn = true;
                break;
            }
            if ahead > 0 {
                self.run_ahead(ahead);
                crate::perf::PerfTracker::discard(&mut self.machine);
                drawn = false;
            }
            if let Some(f) = self.stop_at
                && self.machine.frame_count() >= f
            {
                self.publish_frame();
                drawn = false;
                self.shared.event(Event::Stopped(f));
                break;
            }
        }
        self.machine.set_frame_skip(false);
        if drawn {
            self.publish_frame();
        }
        self.publish_status(false);
    }

    /// Run-ahead frames to use now: 0 when off, faster than real time,
    /// debugging, playing/recording RZX, or when it would not fit the frame.
    fn runahead_frames(&mut self, n: u32, unlimited: bool) -> u32 {
        let ra = self.settings.run_ahead.min(3);
        if ra == 0
            || n != 1
            || unlimited
            || !self.rewind_supported
            || self.stop_at.is_some()
            || self.watch_debug.is_some()
            || !self.user_breakpoints.is_empty()
            || !self.watchpoints.is_empty()
            || self.machine.rzx_status().is_some()
            || self.net.is_some()
        {
            return 0;
        }
        if let Some(t) = self.runahead_retry {
            if Instant::now() < t {
                return 0;
            }
            self.runahead_retry = None;
            self.runahead_cost = 0.0;
        }
        ra
    }

    /// Show the future: save the state, run `ahead` frames with the current
    /// input (drawing only the last), publish it, and restore the state.
    /// Input then shows on screen `ahead` frames sooner.
    fn run_ahead(&mut self, ahead: u32) {
        let t0 = Instant::now();
        let state = self.machine.save_state();
        if state.is_empty() {
            self.rewind_supported = false;
            return;
        }
        // What the state leaves out (the tape inside a block, the loader
        // detector, the inputs): put back too.
        let extras = self.machine.save_extras();
        for j in 0..ahead {
            self.machine.set_frame_skip(j + 1 < ahead);
            let _ = self.machine.run_frame();
            self.scratch_audio.clear();
            self.machine.take_audio(&mut self.scratch_audio);
        }
        self.machine.set_frame_skip(false);
        self.publish_frame();
        if let Err(e) = self.machine.load_state(&state) {
            self.msg(Level::Error, format!("Run-ahead failed: {e}"));
            self.settings.run_ahead = 0;
        } else {
            let _ = self.machine.load_extras(&extras);
        }
        let cost = t0.elapsed().as_secs_f64();
        self.runahead_cost = self.runahead_cost * 0.9 + cost * 0.1;
        // Real frame plus run-ahead must leave room in the frame period.
        if self.frame_dt + self.runahead_cost > 0.6 * self.pacer.frame_period() {
            self.runahead_retry = Some(Instant::now() + Duration::from_secs(3));
            log::info!(
                "run-ahead suspended: {:.2} ms per frame is too much",
                (self.frame_dt + self.runahead_cost) * 1000.0
            );
        }
    }

    fn start_recording(&mut self, kind: RecKind, path: PathBuf, gif_every: u32, crop: [u32; 4]) {
        self.rec_crop = crop;
        let shared = self.shared.clone();
        let notify: record::Notify = Arc::new(move |ok, text| {
            let level = if ok { Level::Info } else { Level::Error };
            shared.event(Event::Message(level, text));
        });
        let rate = self.audio.as_ref().map_or(48_000, |a| a.rate);
        let result = match kind {
            RecKind::Gif => {
                self.recorders.start_gif(path.clone(), gif_every, notify);
                Ok(())
            }
            RecKind::Video => self.recorders.start_video(path.clone(), self.machine.model().frame_hz(), rate, notify),
            RecKind::Wav => self.recorders.start_wav(&path, rate),
        };
        match result {
            Ok(()) => self.msg(Level::Info, format!("Recording {} to {}", kind.label(), path.display())),
            Err(e) => self.msg(Level::Error, e),
        }
        self.publish_status(true);
    }

    /// Back one frame: the state before the frame shown last but one, run
    /// to show it (and kept, so the next step goes back one more).
    fn rewind_frame(&mut self) {
        if self.net.is_some() || self.rzx_active() || !self.settings.rewind || !self.rewind_supported {
            self.msg(Level::Warning, "Rewind is not available now");
            return;
        }
        if self.travel_rewind_frame() {
            return;
        }
        let Some(newest) = self.rewind.pop() else { return };
        let Some(state) = self.rewind.pop() else {
            self.rewind.push(newest);
            return;
        };
        self.rewind.push(state.clone());
        self.show_state(state);
    }

    fn rewind_step(&mut self) {
        // Back through the whole session history when it runs.
        if self.travel_rewind_step() {
            return;
        }
        let mut state = None;
        for _ in 0..self.settings.rewind_speed.max(1) {
            match self.rewind.pop() {
                Some(s) => state = Some(s),
                None => break,
            }
        }
        let Some(state) = state else {
            self.publish_status(false);
            return;
        };
        self.show_state(state);
    }

    /// Load a rewind state and run its frame to show it.
    fn show_state(&mut self, state: Vec<u8>) {
        if let Err(e) = self.machine.load_state(&state) {
            self.msg(Level::Error, format!("Rewind failed: {e}"));
            self.rewind_supported = false;
            self.rewind.clear();
            return;
        }
        // Run the frame to show it; its sound is replaced by silence.
        self.debug_stopped = false;
        let _ = self.machine.run_frame();
        crate::perf::PerfTracker::discard(&mut self.machine);
        self.audio_buf.clear();
        self.machine.take_audio(&mut self.audio_buf);
        if let Some(a) = &self.audio {
            let q = a.queued_frames() as f64;
            if q < self.pacer.target_frames() {
                let len = self.audio_buf.len() / 2;
                self.push_silence(len);
            }
        }
        self.publish_frame();
        self.publish_status(false);
    }

    fn push(&mut self, samples_from_push_buf: bool) {
        let Some(a) = &mut self.audio else { return };
        let data = if samples_from_push_buf { &self.push_buf } else { &self.audio_buf };
        a.producer.push_slice(data);
    }

    /// Normal speed: the frame's sound continues the previous one.
    fn push_audio_continuous(&mut self) {
        let peak = self.audio_buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        self.peak = self.peak.max(peak);
        self.flush_tail();
        self.push(false);
    }

    /// Faster than real time with audible sound: play this frame's sound,
    /// crossfaded with the end of the previous fragment.
    fn push_audio_fragment(&mut self) {
        let n = self.audio_buf.len() / 2;
        if n < 2 * XFADE {
            self.flush_tail();
            self.push(false);
            return;
        }
        self.push_buf.clear();
        let head = &self.audio_buf[..XFADE * 2];
        if self.tail.len() == XFADE * 2 {
            for f in 0..XFADE {
                let g = (f as f32 + 0.5) / XFADE as f32;
                for c in 0..2 {
                    let i = 2 * f + c;
                    self.push_buf.push(self.tail[i] * (1.0 - g) + head[i] * g);
                }
            }
        } else {
            self.push_buf.extend_from_slice(head);
        }
        let body_end = self.audio_buf.len() - XFADE * 2;
        self.push_buf.extend_from_slice(&self.audio_buf[XFADE * 2..body_end]);
        self.tail.clear();
        self.tail.extend_from_slice(&self.audio_buf[body_end..]);
        self.push(true);
    }

    fn flush_tail(&mut self) {
        if !self.tail.is_empty() {
            self.push_buf.clear();
            self.push_buf.append(&mut self.tail);
            self.push(true);
        }
    }

    fn push_silence(&mut self, frames: usize) {
        self.flush_tail();
        self.push_buf.clear();
        self.push_buf.resize(frames * 2, 0.0);
        self.push(true);
    }

    fn collect_saved_tape(&mut self) {
        if let Some(t) = self.machine.take_saved_tape()
            && !t.is_empty()
        {
            let first = self.recorded_tape.is_empty();
            self.recorded_tape.extend_from_slice(&t);
            if first {
                self.msg(Level::Info, "The program saved to tape: File > Save recorded tape… writes it out");
            }
        }
    }

    fn publish_frame(&mut self) {
        self.last_publish = Instant::now();
        {
            let mut f = lock(&self.shared.frame);
            let (w, h) = self.machine.framebuffer_size();
            f.pixels.clear();
            f.pixels.extend_from_slice(&self.machine.framebuffer()[..w * h]);
            f.width = w as u32;
            f.height = h as u32;
            f.seq += 1;
        }
        self.shared.frame_cv.notify_all();
        self.shared.wake();
    }

    fn publish_status(&mut self, force: bool) {
        let now = Instant::now();
        if !force && now.duration_since(self.last_status) < Duration::from_millis(15) {
            return;
        }
        self.last_status = now;
        let debug = self.debug_snapshot(force);
        let divmmc = self.divmmc_status();
        let refresh_cat = force || self.beta_cat_at.elapsed() > Duration::from_millis(500);
        if refresh_cat {
            self.beta_cat_at = Instant::now();
        }
        let beta = self.beta_status(refresh_cat);
        let if1 = self.if1_status();
        let printer = self.printer_status(self.watch_printer);
        self.collect_rs232();
        let net = self.net_status();
        let usage = self.usage_info();
        let runahead = self.settings.run_ahead > 0 && self.runahead_frames(1, false) > 0;
        #[cfg(feature = "llvm")]
        let basic = self.basic_status();
        let source = self.source_status();
        let travel = self.travel_status(force);
        let crash = self.crash.status();
        self.perf_lab_poll();
        let perf = self.watch_perf.then(|| {
            let mut p = self.perf.status();
            p.lab = Some(self.lab.snapshot());
            Arc::new(p)
        });
        let s = &mut self.status;
        s.source = source;
        s.model = self.machine.model();
        s.paused = self.paused;
        s.debug_stopped = self.debug_stopped || self.stop_at.is_some_and(|f| self.machine.frame_count() >= f);
        #[cfg(feature = "llvm")]
        {
            s.basic = basic;
        }
        s.speed = self.speed;
        s.fast_forward = self.ff_hold || self.ff_toggle;
        s.rewinding = self.rewind_hold && self.rewind_supported && self.settings.rewind;
        s.tape_loading = self.tape_loading;
        s.tape_would_start = self.machine.tape_would_start();
        s.frame = self.machine.frame_count();
        s.input = self.input_watch.seen(&self.machine);
        self.auto_joy = auto_joystick(&s.input);
        s.auto_joystick = self.auto_joy;
        s.rewind_available = self.rewind_supported && self.settings.rewind;
        s.rewind_seconds = (self.rewind.len() as f64 / self.machine.model().frame_hz()) as f32;
        s.rewind_mb = self.rewind.bytes() as f32 / (1024.0 * 1024.0);
        s.recorded_tape_bytes = self.recorded_tape.len();
        let rzx = self.machine.rzx_status();
        if let (Some(old), None) = (s.rzx, rzx)
            && old.playing
        {
            let note = if old.desyncs > 0 { format!(" ({} desyncs)", old.desyncs) } else { String::new() };
            self.shared.event(Event::Message(Level::Info, format!("RZX playback finished{note}; you have control")));
        }
        s.rzx = rzx;
        s.disks = self.machine.disk_status();
        s.cpu_multiplier = self.machine.cpu_speed();
        s.cpu_mhz = (self.machine.model().cpu_hz() * s.cpu_multiplier as f64 / 1e6) as f32;
        if s.engine != self.machine.engine_name() {
            s.engine = self.machine.engine_name().to_string();
        }
        s.display_synced = self.synced;
        if s.cheats.len() != self.cheats.len()
            || s.cheats.iter().zip(&self.cheats).any(|(a, (t, on))| a.applied != *on || a.name != t.name)
        {
            s.cheats = self
                .cheats
                .iter()
                .map(|(t, on)| CheatInfo { name: t.name.clone(), asks_value: t.asks_value(), applied: *on })
                .collect();
        }

        let elapsed = now.duration_since(self.stat_start);
        if elapsed >= Duration::from_millis(500) {
            let fps = self.stat_frames as f64 / elapsed.as_secs_f64();
            s.speed_pct = (fps / self.machine.model().frame_hz() * 100.0) as f32;
            s.frame_ms = if self.stat_frames > 0 {
                (self.stat_time.as_secs_f64() * 1000.0 / self.stat_frames as f64) as f32
            } else {
                0.0
            };
            s.frame_ms_max = (self.stat_max.as_secs_f64() * 1000.0) as f32;
            self.stat_start = now;
            self.stat_frames = 0;
            self.stat_time = Duration::ZERO;
            self.stat_max = Duration::ZERO;
            s.gamepads = self.gamepads.as_ref().map(|g| g.list()).unwrap_or_default();
        }

        s.audio = self.audio.as_ref().map(|a| {
            let st = &a.stats;
            let rate = a.rate as f64;
            let q = self.pacer.queue_avg().unwrap_or(a.queued_frames() as f64);
            let dev = st.device_latency_us.load(Ordering::Relaxed) as f64 / 1000.0;
            AudioStatus {
                device_rate: a.rate,
                queue_ms: (q / rate * 1000.0) as f32,
                target_ms: (self.pacer.target_frames() / rate * 1000.0) as f32,
                latency_ms: (q / rate * 1000.0 + dev) as f32,
                correction_ppm: ((self.pacer.ratio() - 1.0) * 1e6) as f32,
                underruns: st.underruns.load(Ordering::Relaxed),
                callback_frames: st.last_frames.load(Ordering::Relaxed),
            }
        });

        let summary = self.machine.tape_summary();
        s.tape_inserted = summary.is_some();
        s.tape_start = self.machine.tape_start();
        s.tape_playing = summary.is_some_and(|t| t.playing);
        if self.watch_tape {
            // The full block list only for the open tape browser.
            if self.tape_dirty || s.frame.is_multiple_of(10) || force {
                s.tape = self.machine.tape_status();
                self.tape_dirty = false;
            }
        } else {
            s.tape = None;
        }
        s.debug = debug;
        s.has_custom_rom = self.machine.has_custom_rom();
        s.divmmc = divmmc;
        s.if1 = if1;
        s.printer = printer;
        s.light_gun = self.light_gun;
        s.beta = beta;
        s.net = net;
        s.usage = usage;
        s.perf = perf;
        let rate = self.machine.model().frame_hz() as f32;
        let secs = self.recorders.frames() as f32 / rate;
        s.recording = self.recorders.active().into_iter().map(|k| (k, secs)).collect();
        s.runahead_ms = (self.runahead_cost * 1000.0) as f32;
        s.runahead_active = runahead;
        travel::travel_fill(s, travel);
        s.crash = crash;

        let copy = s.clone();
        *lock(&self.shared.status) = copy;
        if force {
            self.shared.wake();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameAudio {
    /// Push the sound (normal speed).
    Play,
    /// Push only the last frame's sound, crossfaded (pitch-preserving skip).
    Fragment,
    /// Push silence of the same length (muted, keeps the clock fed).
    Silence,
    /// Push nothing.
    Discard,
}

/// A crop in 352-wide picture units for a framebuffer `fb_w` wide.
pub fn scale_crop(crop: [u32; 4], fb_w: u32) -> [u32; 4] {
    let k = (fb_w / zx::SCREEN_WIDTH as u32).max(1);
    [crop[0] * k, crop[1], crop[2] * k, crop[3]]
}

/// The turbo engine for a choice (`None` = the built-in interpreter).
fn make_engine(choice: Engine) -> Option<Box<dyn zx::z80::fast::Engine + Send>> {
    match choice {
        Engine::Interpreter => None,
        // One instance for the machine's life: the machine invalidates it
        // itself on model changes, resets and snapshot loads, and its
        // compiled ROM regions are reused.
        #[cfg(feature = "llvm")]
        Engine::Llvm => Some(Box::new(z80_jit::LlvmEngine::new())),
        #[cfg(not(feature = "llvm"))]
        Engine::Llvm => {
            log::warn!("built without the `llvm` feature: using the interpreter");
            None
        }
    }
}

pub fn drive_name(drive: usize) -> &'static str {
    if drive == 0 { "A:" } else { "B:" }
}

#[cfg(test)]
pub(crate) mod tests {
    //! The emulation thread driving the real machine (no window, no sound:
    //! timer pacing). Uses the test tapes from the repository when present.

    use super::*;

    pub(crate) const HORACE: &str = "/root/thingy/spectrum/games/horace-goes-to-the-tower/horace.tzx";

    pub(crate) fn spawn(cfg: &Config) -> EmuHandle {
        EmuHandle::spawn(
            zx::Model::Spectrum48k,
            cfg.machine_options(),
            EmuSettings::from_config(cfg),
            None,
            Box::new(|| {}),
        )
    }

    pub(crate) fn wait_for(h: &EmuHandle, what: &str, secs: f64, mut f: impl FnMut(&Status) -> bool) -> Status {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        loop {
            {
                let st = h.status();
                if f(&st) {
                    return st.clone();
                }
            }
            assert!(Instant::now() < end, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn messages(h: &EmuHandle) -> Vec<String> {
        h.take_events()
            .into_iter()
            .filter_map(|e| match e {
                Event::Message(_, t) => Some(t),
                Event::Loaded { name, .. } => Some(format!("loaded {name}")),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn rewind_steps_back_through_real_states() {
        let cfg = Config::default();
        let h = spawn(&cfg);
        h.send(Command::SetSpeed(Speed::Unlimited));
        let st = wait_for(&h, "600 frames", 30.0, |s| s.frame >= 600);
        assert!(st.rewind_available, "save_state should feed the rewind history");
        h.send(Command::SetPaused(true));
        let before = wait_for(&h, "pause", 5.0, |s| s.paused).frame;
        let hist = h.status().rewind_seconds;
        assert!(hist > 5.0, "history {hist} s");
        // Hold rewind for half a second (paused machines can rewind too).
        h.send(Command::Rewind(true));
        std::thread::sleep(Duration::from_millis(500));
        h.send(Command::Rewind(false));
        let after = wait_for(&h, "rewinding to stop", 5.0, |s| !s.rewinding).frame;
        // Two frames per step at 50 steps per second: about 50 frames back.
        assert!(after + 20 < before, "frame {before} -> {after}");
        assert!(after + 100 > before, "frame {before} -> {after}");
    }

    #[test]
    fn speed_presets_and_fast_forward() {
        let h = spawn(&Config::default());
        let measure = |h: &EmuHandle| {
            // Let the 0.5 s measuring window refill twice.
            std::thread::sleep(Duration::from_millis(1200));
            h.status().speed_pct
        };
        let normal = measure(&h);
        assert!((95.0..105.0).contains(&normal), "100%: {normal}");
        h.send(Command::SetSpeed(Speed::Double));
        let double = measure(&h);
        assert!((190.0..210.0).contains(&double), "200%: {double}");
        h.send(Command::SetSpeed(Speed::Quad));
        let quad = measure(&h);
        assert!((380.0..420.0).contains(&quad), "400%: {quad}");
        h.send(Command::SetSpeed(Speed::Normal));
        h.send(Command::FastForward(true));
        let ff = measure(&h);
        assert!(ff > 1000.0, "fast-forward: {ff}");
        h.send(Command::FastForward(false));
        let back = measure(&h);
        assert!((95.0..105.0).contains(&back), "back to 100%: {back}");
    }

    const HORACE_RZX: &str = "/root/thingy/third_party/rzx/horaceski.rzx";

    #[test]
    fn rzx_playback_and_recording() {
        let dir = std::env::temp_dir().join(format!("ferrite-rzx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Record a few seconds of input and save it.
        let h = spawn(&Config::default());
        h.send(Command::SetSpeed(Speed::Unlimited));
        wait_for(&h, "boot", 30.0, |s| s.frame >= 150);
        h.send(Command::RzxRecord);
        let st = wait_for(&h, "recording", 10.0, |s| s.rzx.is_some_and(|r| r.recording && r.frame >= 100));
        assert!(st.rzx.unwrap().recording);
        // Rewind and quick load are refused while recording.
        h.send(Command::Rewind(true));
        h.send(Command::Rewind(false));
        h.send(Command::QuickLoad { slot: 1, path: None });
        let rec = dir.join("rec.rzx");
        h.send(Command::RzxSave { path: rec.clone() });
        wait_for(&h, "recording stopped", 10.0, |s| s.rzx.is_none());
        std::thread::sleep(Duration::from_millis(50));
        let msgs = messages(&h);
        assert!(msgs.iter().any(|m| m.contains("Rewind is off")), "{msgs:?}");
        assert!(msgs.iter().any(|m| m.contains("Quick load is off")), "{msgs:?}");
        let data = std::fs::read(&rec).expect("rzx written");
        drop(h);

        // Play our recording back.
        let h = spawn(&Config::default());
        h.send(Command::LoadFile { name: "rec.rzx".into(), data });
        let st = wait_for(&h, "playback", 10.0, |s| s.rzx.is_some_and(|r| r.playing));
        assert!(st.rzx.unwrap().frames >= 100);
        h.send(Command::SetSpeed(Speed::Unlimited));
        wait_for(&h, "playback end", 30.0, |s| s.rzx.is_none());
        std::thread::sleep(Duration::from_millis(50));
        let msgs = messages(&h);
        assert!(msgs.iter().any(|m| m.contains("RZX playback finished")), "{msgs:?}");
        drop(h);

        // A real recording: plays, and can be stopped to take over.
        if let Ok(data) = std::fs::read(HORACE_RZX) {
            let h = spawn(&Config::default());
            h.send(Command::LoadFile { name: "horaceski.rzx".into(), data });
            h.send(Command::SetSpeed(Speed::Unlimited));
            let st = wait_for(&h, "rzx frames", 30.0, |s| s.rzx.is_some_and(|r| r.frame >= 2000));
            assert_eq!(st.rzx.unwrap().frames, 25470);
            h.send(Command::RzxStop);
            wait_for(&h, "rzx stopped", 10.0, |s| s.rzx.is_none());
            let f = h.status().frame;
            wait_for(&h, "running after stop", 10.0, |s| s.frame > f + 50);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cheats_apply_and_revert_and_scr() {
        let dir = std::env::temp_dir().join(format!("ferrite-pok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let h = spawn(&Config::default());
        h.send(Command::SetSpeed(Speed::Unlimited));
        wait_for(&h, "boot", 30.0, |s| s.frame >= 200);
        h.send(Command::SetPaused(true));
        wait_for(&h, "pause", 5.0, |s| s.paused);
        let pok = b"NFixed value\nZ  8 40000  42   0\nNAsk\nZ  8 40001 256   0\nY\n".to_vec();
        h.send(Command::LoadCheats { name: "test.pok".into(), data: pok });
        h.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        let st = wait_for(&h, "cheats listed", 5.0, |s| s.cheats.len() == 2);
        assert!(!st.cheats[0].asks_value && st.cheats[1].asks_value);
        h.send(Command::SetCheat { index: 0, on: true, value: 0 });
        h.send(Command::SetCheat { index: 1, on: true, value: 7 });
        let st = wait_for(&h, "applied", 5.0, |s| {
            s.cheats.iter().all(|c| c.applied) && s.debug.as_ref().is_some_and(|d| d.mem[40000] == 42)
        });
        assert_eq!(&st.debug.unwrap().mem[40000..40002], &[42, 7]);
        h.send(Command::SetCheat { index: 0, on: false, value: 0 });
        h.send(Command::SetCheat { index: 1, on: false, value: 0 });
        let st =
            wait_for(&h, "reverted", 5.0, |s| s.debug.as_ref().is_some_and(|d| d.mem[40000] == 0 && d.mem[40001] == 0));
        assert!(st.cheats.iter().all(|c| !c.applied));

        let scr = dir.join("x.scr");
        h.send(Command::SaveScreen { path: scr.clone() });
        wait_for(&h, "scr written", 5.0, |_| scr.exists());
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(std::fs::read(&scr).unwrap().len(), 6912);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn turbo_fixed_and_adaptive() {
        let mut cfg = Config::default();
        let h = spawn(&cfg);
        wait_for(&h, "boot", 10.0, |s| s.frame >= 20);
        cfg.machine.cpu_speed = CpuSpeed::X8;
        h.send(Command::SetSettings(EmuSettings::from_config(&cfg)));
        let st = wait_for(&h, "8x", 5.0, |s| s.cpu_multiplier == 8);
        assert!((st.cpu_mhz - 28.0).abs() < 0.1, "{} MHz", st.cpu_mhz);
        // Max adapts upwards (the 48K idles at the BASIC prompt, so frames
        // are cheap) while frames still run at 50 Hz and within the budget.
        cfg.machine.cpu_speed = CpuSpeed::Max;
        h.send(Command::SetSettings(EmuSettings::from_config(&cfg)));
        let st = wait_for(&h, "adaptive turbo", 20.0, |s| s.cpu_multiplier >= 64);
        std::thread::sleep(Duration::from_millis(1500));
        let st2 = h.status().clone();
        assert!((95.0..105.0).contains(&st2.speed_pct), "frame rate {}%", st2.speed_pct);
        assert!(st2.frame_ms < 0.7 * 20.0 * 1.3, "frame time {} ms at {}x", st2.frame_ms, st2.cpu_multiplier);
        eprintln!("adaptive turbo: {}x ({} MHz), {:.2} ms/frame", st2.cpu_multiplier, st2.cpu_mhz, st2.frame_ms);
        let _ = st;
        cfg.machine.cpu_speed = CpuSpeed::Real;
        h.send(Command::SetSettings(EmuSettings::from_config(&cfg)));
        wait_for(&h, "back to 1x", 5.0, |s| s.cpu_multiplier == 1);
    }

    fn wait_stop(h: &EmuHandle, secs: f64) -> Option<zx::StopReason> {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < end {
            for e in h.take_events() {
                if let Event::DebugStop(r) = e {
                    return r;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no debugger stop");
    }

    fn debug_state(h: &EmuHandle) -> DebugSnapshot {
        std::thread::sleep(Duration::from_millis(60));
        h.status().debug.clone().expect("debug snapshot")
    }

    #[test]
    fn debugger_breakpoints_watchpoints_stepping() {
        let h = spawn(&Config::default());
        h.send(Command::Watch {
            tape: false,
            debug: Some(DebugView { trace: 1000, profile: true, ..DebugView::default() }),
        });
        h.send(Command::SetSpeed(Speed::Unlimited));
        wait_for(&h, "boot", 30.0, |s| s.frame >= 150);
        h.send(Command::SetSpeed(Speed::Normal));
        // A condition that never holds: no stop.
        let bp = |cond: &str| Breakpoint { addr: 0x0038, condition: cond.into(), enabled: true };
        h.send(Command::Debug(DebugCmd::SetBreakpoints(vec![bp("A == 999")])));
        let f0 = h.status().frame;
        wait_for(&h, "frames with a false condition", 5.0, |s| s.frame > f0 + 20 && !s.debug_stopped);
        // A true one: stops at the IM 1 handler.
        h.send(Command::Debug(DebugCmd::SetBreakpoints(vec![bp("frame > 0 && sp > $4000")])));
        assert_eq!(wait_stop(&h, 5.0), Some(zx::StopReason::Breakpoint { pc: 0x0038 }));
        let at_bp = debug_state(&h);
        assert_eq!(at_bp.cpu.pc, 0x0038);
        // Step out of the handler: back where the interrupt came.
        let ret = at_bp.mem[at_bp.cpu.sp as usize] as u16 | (at_bp.mem[at_bp.cpu.sp as usize + 1] as u16) << 8;
        h.send(Command::Debug(DebugCmd::SetBreakpoints(vec![])));
        h.send(Command::Debug(DebugCmd::StepOut));
        assert!(matches!(wait_stop(&h, 5.0), Some(zx::StopReason::Step { .. })));
        let out = debug_state(&h);
        assert_eq!(out.cpu.pc, ret, "step out returned to ${:04X}, expected ${ret:04X}", out.cpu.pc);
        // Step forward five instructions and back again: exactly the same CPU.
        let before = debug_state(&h).cpu;
        for _ in 0..5 {
            h.send(Command::Debug(DebugCmd::Step));
        }
        let moved = debug_state(&h);
        assert_ne!(moved.cpu, before);
        for _ in 0..5 {
            h.send(Command::Debug(DebugCmd::StepBack));
        }
        let back = debug_state(&h);
        assert_eq!(back.cpu, before, "step back did not restore the registers");
        assert_eq!(back.instructions + 5, moved.instructions);
        // Watchpoint: the ROM counts frames in FRAMES ($5C78).
        h.send(Command::Debug(DebugCmd::SetWatchpoints(vec![zx::Watchpoint::memory(
            zx::WatchKind::Write,
            0x5C78,
            0x5C78,
        )])));
        h.send(Command::Debug(DebugCmd::Run));
        match wait_stop(&h, 5.0) {
            Some(zx::StopReason::Watch { kind: zx::WatchKind::Write, address: 0x5C78, .. }) => {}
            other => panic!("expected a FRAMES write, got {other:?}"),
        }
        let d = debug_state(&h);
        assert!(!d.trace.is_empty(), "trace is empty");
        assert!(d.profile.as_ref().is_some_and(|p| p.iter().any(|&t| t > 0)), "profile is empty");
        assert!(d.history > 0);
    }

    #[test]
    fn assembler_program_runs_from_basic() {
        let a = z80_asm::assemble(crate::ui::assembler::EXAMPLE).unwrap();
        let h = spawn(&Config::default());
        h.send(Command::SetSpeed(Speed::Unlimited));
        h.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        wait_for(&h, "BASIC prompt", 30.0, |s| s.frame >= 200);
        // Capture the greeting before BASIC resumes and can redraw the screen.
        let border_loop = a.symbol("start.border").unwrap();
        h.send(Command::Debug(DebugCmd::SetBreakpoints(vec![Breakpoint {
            addr: border_loop, condition: String::new(), enabled: true,
        }])));
        h.send(Command::SetPaused(true));
        let caller = wait_for(&h, "paused BASIC", 30.0, |s| s.paused && s.debug.is_some()).debug.unwrap().cpu;
        h.send(Command::Debug(DebugCmd::Write(a.chunks.clone())));
        h.send(Command::Debug(DebugCmd::Call(a.entry.unwrap())));
        h.send(Command::Debug(DebugCmd::Run));
        let d = wait_for(&h, "example finished its print loop", 30.0, |s| {
            s.debug_stopped && s.debug.as_ref().is_some_and(|d| d.cpu.pc == border_loop)
        }).debug.unwrap();
        assert_eq!(&d.mem[0x8000..0x8000 + a.chunks[0].1.len()], &a.chunks[0].1[..]);
        let text = screen_text(&d.mem);
        assert!(text.contains("HELLO FROM FERRITE!"), "example greeting missing from the Spectrum bitmap:\n{text}");
        h.send(Command::Debug(DebugCmd::StepOut));
        let returned = wait_for(&h, "example returned to BASIC", 30.0, |s| {
            s.debug_stopped && s.frame >= d.frame + 249
        }).debug.unwrap();
        assert!(caller.pc < 0x4000, "expected a ROM caller");
        assert_eq!((returned.cpu.pc, returned.cpu.sp), (caller.pc, caller.sp));
    }

    #[test]
    fn run_ahead_keeps_the_real_timeline() {
        let mut cfg = Config::default();
        cfg.speed.run_ahead = 2;
        let h = spawn(&cfg);
        wait_for(&h, "run-ahead active", 10.0, |s| s.frame > 50 && s.runahead_active);
        let a = h.status().frame;
        std::thread::sleep(Duration::from_millis(1000));
        let st = h.status().clone();
        // 50 real frames a second; the frames run ahead are thrown away.
        assert!((40..=60).contains(&(st.frame - a)), "frames {}", st.frame - a);
        assert!(st.runahead_ms > 0.0 && st.runahead_ms < 10.0, "cost {} ms", st.runahead_ms);
        eprintln!("run-ahead 2: +{:.3} ms per frame", st.runahead_ms);
    }

    #[test]
    fn recordings() {
        let dir = std::env::temp_dir().join(format!("ferrite-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let h = spawn(&Config::default());
        wait_for(&h, "boot", 10.0, |s| s.frame >= 30);
        let crop = crate::config::Border::Normal.crop();
        let gif = dir.join("a.gif");
        let wav = dir.join("a.wav");
        let mp4 = dir.join("a.mp4");
        h.send(Command::StartRecording { kind: RecKind::Gif, path: gif.clone(), gif_every: 2, crop });
        h.send(Command::StartRecording { kind: RecKind::Wav, path: wav.clone(), gif_every: 1, crop });
        let video = ffmpeg_available();
        if video {
            h.send(Command::StartRecording { kind: RecKind::Video, path: mp4.clone(), gif_every: 1, crop });
        }
        let f = h.status().frame;
        wait_for(&h, "recording", 10.0, |s| s.frame > f + 100);
        for k in [RecKind::Gif, RecKind::Wav, RecKind::Video] {
            h.send(Command::StopRecording(k));
        }
        drop(h); // Quit joins the encoders.
        let g = std::fs::read(&gif).unwrap();
        assert_eq!(&g[..6], b"GIF89a");
        assert_eq!(u16::from_le_bytes([g[6], g[7]]), 320);
        let w = std::fs::read(&wav).unwrap();
        // About two seconds of 48 kHz stereo 16-bit.
        assert!(w.len() > 44 + 100 * 960 * 4 * 9 / 10, "wav {} bytes", w.len());
        if video {
            let v = std::fs::read(&mp4).expect("video written");
            assert_eq!(&v[4..8], b"ftyp");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    const ESXDOS: &str = "/root/thingy/third_party/esxdos/0.8.9";
    const TRDOS: &str = "/root/thingy/third_party/trdos/trdos503.rom";
    const IF1: &str = "/root/thingy/third_party/if1/if1-2.rom";

    fn ink(px: &[u32]) -> usize {
        // Paper pixels that are not the paper's most common colour.
        let mut counts = std::collections::HashMap::new();
        let paper: Vec<u32> = (48..240).flat_map(|y| px[y * 352 + 48..y * 352 + 304].to_vec()).collect();
        for p in &paper {
            *counts.entry(*p).or_insert(0usize) += 1;
        }
        let bg = counts.iter().max_by_key(|(_, n)| **n).map(|(c, _)| *c).unwrap_or(0);
        paper.iter().filter(|p| **p != bg).count()
    }

    fn save_frame(h: &EmuHandle, name: &str) {
        let f = lock(&h.shared.frame);
        let (w, hh, rgba) = crate::screenshot::framebuffer_rgba(&f.pixels, f.width, [0, 0, f.width, f.height]);
        let dir = std::env::temp_dir().join("ferrite-test-frames");
        let _ = std::fs::create_dir_all(&dir);
        let _ = crate::screenshot::write_png(&dir.join(name), w, hh, &rgba);
    }

    /// The 32x24 text on the screen of a 48K memory snapshot (ROM font).
    fn screen_text(mem: &[u8]) -> String {
        let font = &mem[0x3D00..0x4000];
        let mut out = String::new();
        for row in 0..24usize {
            for col in 0..32usize {
                let cell: Vec<u8> = (0..8)
                    .map(|i| {
                        let y = row * 8 + i;
                        mem[0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col]
                    })
                    .collect();
                let c = (0..96).find(|&c| {
                    let g = &font[c * 8..c * 8 + 8];
                    g == &cell[..] || g.iter().zip(&cell).all(|(a, b)| *a == !*b)
                });
                out.push(c.map_or('?', |c| (b' ' + c as u8) as char));
            }
            out.push('\n');
        }
        out
    }

    /// Run a program in turbo with an engine until `done` is on the
    /// screen; seconds from when the program starts (`started` on screen).
    #[cfg(feature = "llvm")]
    fn turbo_run(file: &str, engine: crate::config::Engine, started: &str, done: &str, secs: f64) -> (f64, String) {
        use crate::config::CpuSpeed;
        let data = std::fs::read(format!("{}/../zx/tests/data/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut cfg = Config::default();
        cfg.machine.engine = engine;
        // Load at 64x (higher speeds get key repeats in the auto-typed LOAD "").
        cfg.machine.cpu_speed = CpuSpeed::X64;
        let h = spawn(&cfg);
        h.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        wait_for(&h, "boot", 20.0, |s| s.frame > 50);
        let name = file.rsplit('/').next().unwrap_or(file).to_string();
        h.send(Command::LoadFile { name, data });
        let text = |s: &Status| s.debug.as_ref().map(|d| screen_text(&d.mem)).unwrap_or_default();
        // "" = after 3 s (the auto-typed LOAD "" is done; fast loading).
        let f0 = h.status().frame;
        wait_for(
            &h,
            started,
            60.0,
            |s| if started.is_empty() { s.frame > f0 + 150 } else { text(s).contains(started) },
        );
        cfg.machine.cpu_speed = CpuSpeed::Max;
        h.send(Command::SetSettings(EmuSettings::from_config(&cfg)));
        let t0 = Instant::now();
        let mut last_poke = Instant::now();
        let end = t0 + Duration::from_secs_f64(secs);
        let st = loop {
            let st = h.status().clone();
            if text(&st).contains(done) {
                break st;
            }
            assert!(Instant::now() < end, "{file}: no {done:?} after {secs} s:\n{}", text(&st));
            // SCR-CT: never stop at "scroll?".
            if last_poke.elapsed() > Duration::from_millis(100) {
                h.send(Command::Debug(DebugCmd::Poke(23692, 0xFF)));
                last_poke = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let dt = t0.elapsed().as_secs_f64();
        assert_eq!(st.engine, if engine == crate::config::Engine::Llvm { "LLVM" } else { "interpreter" });
        (dt, text(&st))
    }

    /// A .tap with a BASIC program (no auto-start).
    #[cfg(feature = "llvm")]
    fn program_tap(name: &str, prog: &[u8]) -> Vec<u8> {
        let block = |flag: u8, body: &[u8]| {
            let mut b = vec![flag];
            b.extend_from_slice(body);
            b.push(b.iter().fold(0, |a, &x| a ^ x));
            let mut out = (b.len() as u16).to_le_bytes().to_vec();
            out.extend(b);
            out
        };
        let mut h = vec![0u8];
        let mut n = [b' '; 10];
        n[..name.len()].copy_from_slice(name.as_bytes());
        h.extend_from_slice(&n);
        h.extend_from_slice(&(prog.len() as u16).to_le_bytes());
        h.extend_from_slice(&0x8000u16.to_le_bytes());
        h.extend_from_slice(&(prog.len() as u16).to_le_bytes());
        let mut tap = block(0x00, &h);
        tap.extend(block(0xFF, prog));
        tap
    }

    /// Load a program, type RUN, wait for `report`: the screen (6912
    /// bytes), seconds from Enter to the report, the status line seen.
    #[cfg(feature = "llvm")]
    fn basic_run(listing: &str, native: bool, exact: bool, report: &str) -> (Vec<u8>, f64, Vec<String>, Vec<String>) {
        use crate::config::CpuSpeed;
        let prog = zx_basic::tokenize_listing(listing).expect("listing");
        let mut cfg = Config::default();
        cfg.machine.native_basic = native;
        cfg.machine.exact_arithmetic = exact;
        cfg.machine.cpu_speed = CpuSpeed::X64;
        let h = spawn(&cfg);
        h.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        wait_for(&h, "boot", 20.0, |s| s.frame > 60);
        h.send(Command::LoadFile { name: "prog.tap".into(), data: program_tap("prog", &prog) });
        let text = |s: &Status| s.debug.as_ref().map(|d| screen_text(&d.mem)).unwrap_or_default();
        wait_for(&h, "loaded", 30.0, |s| text(s).contains("0 OK, 0:1"));
        let key = |k: zx::Key| crate::input::keyboard::bit(k);
        // K mode: R is RUN.
        for (keys, frames) in [(key(zx::Key::R), 4), (0, 4), (key(zx::Key::Enter), 4)] {
            h.send(Command::Keys(keys));
            let f = h.status().frame;
            wait_for(&h, "typing", 5.0, |s| s.frame >= f + frames);
        }
        let t0 = Instant::now();
        h.send(Command::Keys(0));
        if !native {
            cfg.machine.cpu_speed = CpuSpeed::Max;
            h.send(Command::SetSettings(EmuSettings::from_config(&cfg)));
        }
        let mut badges = Vec::new();
        if report.starts_with("L BREAK") {
            // Hold BREAK (Caps Shift + Space) while it runs.
            let f = h.status().frame;
            wait_for(&h, "running", 5.0, |s| s.frame >= f + 25);
            badges.extend(h.status().basic.clone());
            h.send(Command::Keys(key(zx::Key::Caps) | key(zx::Key::Space)));
            let f = h.status().frame;
            wait_for(&h, "break", 5.0, |s| s.frame >= f + 10);
            h.send(Command::Keys(0));
        }
        let st = wait_for(&h, report, 600.0, |s| {
            if let Some(b) = &s.basic
                && badges.last() != Some(b)
            {
                badges.push(b.clone());
            }
            text(s).lines().last().is_some_and(|l| l.contains(report))
        });
        let dt = t0.elapsed().as_secs_f64();
        let screen = st.debug.as_ref().unwrap().mem[0x4000..0x5B00].to_vec();
        // The ROM comparison's message.
        let mut msgs = Vec::new();
        if native {
            let end = Instant::now() + Duration::from_secs(8);
            while Instant::now() < end && !msgs.iter().any(|m: &String| m.contains("times faster")) {
                msgs.extend(messages(&h));
                if let Some(b) = &h.status().basic
                    && badges.last() != Some(b)
                {
                    badges.push(b.clone());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        (screen, dt, badges, msgs)
    }

    /// Native BASIC: a typed-in Mandelbrot with PLOT runs at once and
    /// leaves exactly the ROM's screen (exact arithmetic and f64), with
    /// its measured speedup in the status line; a program the compiler
    /// does not take (LPRINT) is run by the ROM.
    #[cfg(feature = "llvm")]
    #[test]
    fn native_basic_mandelbrot() {
        let mandel = "10 BORDER 1: PAPER 7: INK 1: CLS\n\
                      20 FOR Y=0 TO 39\n\
                      30 FOR X=0 TO 59\n\
                      40 LET CR=X/24-1.8: LET CI=Y/20-1: LET ZR=0: LET ZI=0: LET N=0\n\
                      50 LET T=ZR*ZR-ZI*ZI+CR: LET ZI=2*ZR*ZI+CI: LET ZR=T: LET N=N+1\n\
                      60 IF N<12 AND ZR*ZR+ZI*ZI<4 THEN GO TO 50\n\
                      70 IF N=12 THEN PLOT X*2+60,Y*2+50\n\
                      80 NEXT X: NEXT Y: PRINT AT 0,0;\"DONE\"\n";
        let (rom, t_rom, _, _) = basic_run(mandel, false, false, "0 OK, 80:3");
        let (exact, t_exact, badges, msgs) = basic_run(mandel, true, true, "0 OK, 80:3");
        let (fast, t_fast, _, _) = basic_run(mandel, true, false, "0 OK, 80:3");
        eprintln!("Mandelbrot: ROM at Max {t_rom:.2} s, native exact {t_exact:.2} s, native f64 {t_fast:.2} s");
        eprintln!("status line: {badges:?}\n{msgs:?}");
        let plotted = rom[..6144].iter().map(|b| b.count_ones()).sum::<u32>();
        assert!(plotted > 300, "the ROM drew {plotted} pixels");
        assert!(exact == rom, "exact native screen differs from the ROM's");
        assert!(fast == rom, "f64 native screen differs from the ROM's");
        assert!(t_exact < 1.0 && t_fast < 1.0, "native runs took {t_exact:.2} / {t_fast:.2} s");
        assert!(badges.iter().any(|b| b.starts_with("BASIC native")), "{badges:?}");
        assert!(msgs.iter().any(|m| m.contains("times faster")), "{msgs:?}");

        // Not compiled natively: the ROM runs it (LPRINT without a printer
        // just prints nothing).
        let (_, _, badges, _) = basic_run("10 LPRINT \"X\"\n20 PRINT \"FINE\"\n", true, false, "0 OK, 20:1");
        assert!(badges.iter().any(|b| b.contains("BASIC on the ROM")), "{badges:?}");

        // BREAK stops an endless native loop, through the runtime.
        let (_, _, badges, _) =
            basic_run("10 LET A=0\n20 LET A=A+1: GO TO 20\n", true, false, "L BREAK into program, 20:");
        assert_eq!(badges.first().map(String::as_str), Some("BASIC native"), "{badges:?}");
    }

    /// Warp: the LLVM engine at CPU speed Max finishes the BASIC benchmark
    /// sooner than the interpreter, and runs z80test (full) to "all tests
    /// passed".
    #[cfg(feature = "llvm")]
    #[test]
    fn llvm_engine_warp() {
        use crate::config::Engine;
        let (ti, _) = turbo_run("bench.tap", Engine::Interpreter, "Program: bench", "DONE", 120.0);
        let (tl, _) = turbo_run("bench.tap", Engine::Llvm, "Program: bench", "DONE", 120.0);
        eprintln!("bench.tap at Max: interpreter {ti:.2} s, LLVM {tl:.2} s ({:.1}x)", ti / tl);
        assert!(tl < ti, "LLVM {tl:.2} s is not faster than the interpreter {ti:.2} s");
        let (tz, text) = turbo_run("z80test/z80full.tap", Engine::Llvm, "", "tests ", 300.0);
        eprintln!("z80full under LLVM at Max: {tz:.1} s\n{text}");
        assert!(text.contains("all tests passed"), "{text}");
    }

    /// The paper area of the current frame (48-pixel border), `rows` lines;
    /// a double-width (Timex) frame is read every other pixel.
    fn paper_argb(h: &EmuHandle, rows: usize) -> Vec<u32> {
        let f = lock(&h.shared.frame);
        let w = f.width as usize;
        let k = if w > 352 { 2 } else { 1 };
        (48..48 + rows)
            .flat_map(|y| (0..256).map(move |x| (y, x)))
            .map(|(y, x)| f.pixels[y * w + (48 + x) * k])
            .collect()
    }

    fn argb(img: &zx_gfx::Image, rows: usize) -> Vec<u32> {
        img.data[..rows * 256 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| 0xFF00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32)
            .collect()
    }

    /// Graphics studio pictures in screen memory: a standard screen on the
    /// 48K, Timex hi-colour on the TC2048 (SCLD mode set through the CPU),
    /// ULAplus with its palette; the program keeps running afterwards.
    #[test]
    fn put_screen_all_modes() {
        // A colourful test picture.
        let mut img = zx_gfx::Image::new(256, 192);
        for y in 0..192 {
            for x in 0..256 {
                let i = (y * 256 + x) * 4;
                img.data[i..i + 4].copy_from_slice(&[
                    (x as u8).wrapping_mul(3),
                    (y * 255 / 191) as u8,
                    ((x ^ y) & 0xFF) as u8,
                    255,
                ]);
            }
        }
        let opts = zx_gfx::ConvertOptions { dither: zx_gfx::Dither::Bayer4, ..Default::default() };
        let rows = 168; // above the ROM's flashing cursor
        let mut cfg = Config::default();
        let h = spawn(&cfg);
        wait_for(&h, "boot", 20.0, |s| s.frame > 120);

        let std = zx_gfx::convert(&img, &opts).result;
        h.send(Command::PutScreen(ScreenPut::Standard(std.to_scr())));
        let f0 = h.status().frame;
        wait_for(&h, "frames", 10.0, |s| s.frame > f0 + 3);
        assert_eq!(paper_argb(&h, rows), argb(&std.render(false), rows), "standard screen");
        assert!(messages(&h).iter().any(|m| m.contains("Picture sent")));

        // ULAplus refused until enabled, then shown with its palette.
        let ula = zx_gfx::convert_ulaplus(&img, &opts).result;
        h.send(Command::PutScreen(ScreenPut::UlaPlus(ula.to_bytes())));
        cfg.machine.ulaplus = true;
        h.send(Command::SetOptions(cfg.machine_options()));
        h.send(Command::PutScreen(ScreenPut::UlaPlus(ula.to_bytes())));
        let f0 = h.status().frame;
        wait_for(&h, "frames", 10.0, |s| s.frame > f0 + 3);
        let msgs = messages(&h);
        assert!(msgs.iter().any(|m| m.contains("Enable ULAplus")), "{msgs:?}");
        assert_eq!(paper_argb(&h, rows), argb(&ula.render(), rows), "ULAplus screen");
        // Back to a standard screen switches the palette off.
        h.send(Command::PutScreen(ScreenPut::Standard(std.to_scr())));
        let f0 = h.status().frame;
        wait_for(&h, "frames", 10.0, |s| s.frame > f0 + 3);
        assert_eq!(paper_argb(&h, rows), argb(&std.render(false), rows), "standard after ULAplus");

        // Timex hi-colour.
        let hi = zx_gfx::convert_hicolour(&img, &opts).result;
        h.send(Command::PutScreen(ScreenPut::HiColour(hi.to_bytes())));
        h.send(Command::SetModel(zx::Model::TimexTc2048));
        let f0 = h.status().frame;
        wait_for(&h, "TC2048 boot", 20.0, |s| s.model == zx::Model::TimexTc2048 && s.frame > 150 && s.frame != f0);
        h.send(Command::PutScreen(ScreenPut::HiColour(hi.to_bytes())));
        let f0 = h.status().frame;
        wait_for(&h, "frames", 10.0, |s| s.frame > f0 + 3);
        let msgs = messages(&h);
        assert!(msgs.iter().any(|m| m.contains("needs the Timex")), "{msgs:?}");
        assert_eq!(paper_argb(&h, rows), argb(&hi.render(false), rows), "hi-colour screen");
        // The ROM keeps running.
        let f1 = h.status().frame;
        wait_for(&h, "frames", 10.0, |s| s.frame > f1 + 10);
    }

    #[test]
    fn frame_usage_and_access_map() {
        let mut cfg = Config::default();
        cfg.video.budget_overlay = true;
        let h = spawn(&cfg);
        h.send(Command::Watch { tape: false, debug: Some(DebugView { access: true, ..DebugView::default() }) });
        let st = wait_for(&h, "usage", 10.0, |s| s.frame > 120 && s.usage.is_some());
        let u = st.usage.unwrap();
        assert_eq!(u.total, 69_888);
        assert_eq!(u.lines.len(), 312);
        assert!(u.busy + u.halted <= u.total && u.busy > 0);
        assert!(u.contention <= u.busy);
        let d = debug_state(&h);
        assert_eq!(d.access.len(), 65536);
        assert!(d.access[..0x4000].iter().any(|a| a & 4 != 0), "no ROM execution recorded");
        assert!(d.access[0x5C00..0x5D00].iter().any(|a| a & 2 != 0), "no system variable writes recorded");
        eprintln!(
            "48K BASIC idle: busy {:.1} % halted {:.1} % contention {:.1} %",
            u.busy as f32 * 100.0 / u.total as f32,
            u.halted as f32 * 100.0 / u.total as f32,
            u.contention as f32 * 100.0 / u.total as f32
        );
    }

    #[test]
    fn divmmc_boots_esxdos_from_a_folder_card() {
        let Ok(firmware) = std::fs::read(format!("{ESXDOS}/ESXMMC.BIN")) else { return };
        // The folder as File > Make card from folder reads it: the empty
        // TMP comes as "TMP/".
        let mut files = Vec::new();
        let root = std::path::Path::new(ESXDOS);
        crate::app::collect_files(root, root, &mut files);
        assert!(files.iter().any(|(n, d)| n == "TMP/" && d.is_empty()), "no empty TMP/ entry");
        files.push(("GAMES/HORACE.TZX".into(), std::fs::read(HORACE).unwrap_or_default()));
        let image = zx::divmmc::fat::card_image(&files, 64).unwrap();
        let h = spawn(&Config::default());
        h.send(Command::SetSpeed(Speed::Unlimited));
        h.send(Command::Periph(PeriphCmd::AttachDivmmc { firmware, ram_kb: 128 }));
        h.send(Command::Periph(PeriphCmd::InsertCard { slot: 0, name: "test.img".into(), image }));
        h.send(Command::Reset { hard: true });
        let st = wait_for(&h, "esxDOS boot", 30.0, |s| {
            s.frame > 400 && s.divmmc.as_ref().is_some_and(|d| d.cards[0].is_some())
        });
        save_frame(&h, "esxdos.png");
        let d = st.divmmc.unwrap();
        assert_eq!(d.cards[0].as_ref().unwrap().size, 64 * 1024 * 1024);
        // esxDOS leaves BASIC with its own messages; the NMI browser shows the card.
        h.send(Command::Periph(PeriphCmd::DivmmcNmi));
        let f = h.status().frame;
        wait_for(&h, "browser", 30.0, |s| s.frame > f + 150);
        save_frame(&h, "esxdos-nmi.png");
        let px = lock(&h.shared.frame).pixels.clone();
        assert!(ink(&px) > 1000, "the NMI browser shows nothing ({} ink pixels)", ink(&px));
    }

    #[test]
    fn beta128_boots_a_trd() {
        let Ok(rom) = std::fs::read(TRDOS) else { return };
        let trd = std::fs::read_dir("/root/thingy/third_party/zxtests/x")
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "trd"));
        let Some(trd) = trd else { return };
        let data = std::fs::read(&trd).unwrap();
        let h = spawn(&Config::default());
        h.send(Command::SetModel(zx::Model::Pentagon128));
        h.send(Command::SetSpeed(Speed::Unlimited));
        h.send(Command::Periph(PeriphCmd::AttachBeta { rom, autoboot: false }));
        wait_for(&h, "boot", 20.0, |s| s.frame > 150 && s.beta.is_some());
        h.send(Command::Periph(PeriphCmd::BetaInsert { drive: 1, name: "b.trd".into(), data: data.clone() }));
        let st = wait_for(&h, "catalogue", 10.0, |s| {
            s.beta.as_ref().is_some_and(|b| b.drives[1].as_ref().is_some_and(|d| !d.files.is_empty()))
        });
        let files = st.beta.unwrap().drives[1].as_ref().unwrap().files.clone();
        eprintln!("TR-DOS catalogue: {files:?}");
        assert!(files.iter().any(|f| f.contains("boot") && f.contains("<B>")), "{files:?}");
        // Opening a .trd boots it.
        h.send(Command::LoadFile { name: trd.file_name().unwrap().to_string_lossy().into(), data });
        // Booting power-cycles the machine (the frame counter restarts).
        let end = Instant::now() + Duration::from_secs(10);
        let mut msgs = Vec::new();
        while !msgs.iter().any(|m: &String| m.starts_with("loaded")) && Instant::now() < end {
            msgs.extend(messages(&h));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(msgs.iter().any(|m| m.starts_with("loaded")), "{msgs:?}");
        std::thread::sleep(Duration::from_millis(6000));
        save_frame(&h, "trdos.png");
        let px = lock(&h.shared.frame).pixels.clone();
        assert!(ink(&px) > 200, "nothing on screen after booting the disk");
    }

    #[test]
    fn interface1_printer_and_light_gun() {
        let h = spawn(&Config::default());
        h.send(Command::SetSpeed(Speed::Unlimited));
        if let Ok(rom) = std::fs::read(IF1) {
            h.send(Command::Periph(PeriphCmd::AttachIf1(rom)));
            h.send(Command::Periph(PeriphCmd::MdrInsert { drive: 1, name: "blank".into(), data: None }));
            let st = wait_for(&h, "IF1", 10.0, |s| s.if1.as_ref().is_some_and(|i| i.drives[0].is_some()));
            assert!(st.if1.unwrap().drives[1].is_none());
        }
        h.send(Command::Periph(PeriphCmd::AttachPrinter { alphacom: false }));
        h.send(Command::WatchPrinter(true));
        wait_for(&h, "BASIC", 20.0, |s| s.frame > 300 && s.printer.is_some());
        // Type at real speed (the ROM's key repeat counts frames).
        h.send(Command::SetSpeed(Speed::Normal));
        // K mode: Z is COPY. Print the screen.
        let key = |k: zx::Key| crate::input::keyboard::bit(k);
        for (keys, frames) in [(key(zx::Key::Z), 6), (0, 6), (key(zx::Key::Enter), 6), (0, 6)] {
            h.send(Command::Keys(keys));
            let f = h.status().frame;
            wait_for(&h, "typing", 5.0, |s| s.frame >= f + frames);
        }
        let st = wait_for(&h, "printout", 20.0, |s| {
            s.printer.as_ref().is_some_and(|p| p.png.as_ref().is_some_and(|png| png.1 >= 176))
        });
        let png = st.printer.unwrap().png.unwrap();
        assert_eq!(&png.0[1..4], b"PNG");
        eprintln!("ZX Printer: {} rows after COPY", png.1);
        // Light gun: plugging in and aiming must be harmless.
        let gun = zx::peripherals::LightGunKind::ALL[0];
        h.send(Command::Periph(PeriphCmd::LightGun(Some(gun))));
        h.send(Command::Periph(PeriphCmd::AimGun { x: 176, y: 148, trigger: true }));
        let st = wait_for(&h, "gun", 5.0, |s| s.light_gun == Some(gun));
        assert!(st.frame > 0);
    }

    #[test]
    fn netplay_two_machines_over_localhost() {
        let host = spawn(&Config::default());
        let guest = spawn(&Config::default());
        let cfg = |host: bool, addr: std::net::SocketAddr| NetConfig {
            addr,
            host,
            input_delay: 2,
            max_rollback: 8,
            ports: [Joystick::Kempston, Joystick::Sinclair1],
        };
        // Find a free port.
        let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        wait_for(&host, "host boot", 10.0, |s| s.frame > 50);
        host.send(Command::Net(NetCmd::Start(cfg(true, addr))));
        guest.send(Command::Net(NetCmd::Start(cfg(false, addr))));
        wait_for(&guest, "guest running", 15.0, |s| s.net.as_ref().is_some_and(|n| n.phase == "connected"));
        wait_for(&host, "host running", 15.0, |s| s.net.as_ref().is_some_and(|n| n.phase == "connected"));
        // Both players type: the guest's keys must reach the host's machine and vice versa.
        let key = |k: zx::Key| crate::input::keyboard::bit(k);
        for (i, k) in [zx::Key::P, zx::Key::R, zx::Key::I, zx::Key::N, zx::Key::T].iter().enumerate() {
            let side = if i % 2 == 0 { &host } else { &guest };
            side.send(Command::Keys(key(*k)));
            std::thread::sleep(Duration::from_millis(120));
            side.send(Command::Keys(0));
            std::thread::sleep(Duration::from_millis(120));
        }
        std::thread::sleep(Duration::from_millis(4000));
        let hs = host.status().net.clone().unwrap();
        let gs = guest.status().net.clone().unwrap();
        eprintln!(
            "netplay: host frame {} ping {:?} rollbacks {} checks {} desyncs {}; guest frame {} rollbacks {} checks {} desyncs {}",
            hs.stats.frame,
            hs.stats.ping_ms,
            hs.stats.rollbacks,
            hs.stats.checks,
            hs.stats.desyncs,
            gs.stats.frame,
            gs.stats.rollbacks,
            gs.stats.checks,
            gs.stats.desyncs
        );
        assert!(hs.stats.frame > 200 && gs.stats.frame > 200);
        assert!(hs.stats.checks >= 3 && gs.stats.checks >= 3, "state checks {} / {}", hs.stats.checks, gs.stats.checks);
        assert_eq!(hs.stats.desyncs + gs.stats.desyncs, 0);
        // Both screens show the same typed program line.
        host.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        guest.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        let a = debug_state(&host);
        let b = debug_state(&guest);
        assert_eq!(&a.mem[0x4000..0x5B00], &b.mem[0x4000..0x5B00], "screens differ");
        // The guest cannot load games.
        guest.send(Command::LoadFile { name: "x.tap".into(), data: vec![] });
        std::thread::sleep(Duration::from_millis(100));
        assert!(messages(&guest).iter().any(|m| m.contains("only the host")));
        host.send(Command::Net(NetCmd::Stop));
        guest.send(Command::Net(NetCmd::Stop));
    }

    #[test]
    fn quick_save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("ferrite-test-{}", std::process::id()));
        let path = dir.join("slot1.state");
        let h = spawn(&Config::default());
        h.send(Command::SetSpeed(Speed::Unlimited));
        wait_for(&h, "200 frames", 30.0, |s| s.frame >= 200);
        h.send(Command::SetPaused(true));
        let saved = wait_for(&h, "pause", 5.0, |s| s.paused).frame;
        h.send(Command::QuickSave { slot: 1, path: Some(path.clone()) });
        h.send(Command::SetPaused(false));
        wait_for(&h, "more frames", 30.0, |s| s.frame >= saved + 300);
        h.send(Command::SetPaused(true));
        wait_for(&h, "pause", 5.0, |s| s.paused);
        // Load from the file (a fresh thread has no in-memory copy).
        drop(h);
        let h = spawn(&Config::default());
        h.send(Command::QuickLoad { slot: 1, path: Some(path.clone()) });
        h.send(Command::SetPaused(true));
        let st = wait_for(&h, "loaded state", 5.0, |s| s.paused && s.frame == saved);
        assert_eq!(st.frame, saved);
        let msgs = messages(&h);
        assert!(msgs.iter().any(|m| m.contains("Saved to slot 1") || m.contains("Loaded slot 1")), "{msgs:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn snapshot_formats_round_trip_with_a_real_game() {
        let Ok(tape) = std::fs::read(HORACE) else {
            eprintln!("{HORACE} not found; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("ferrite-snap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let h = spawn(&Config::default());
        h.send(Command::LoadFile { name: "horace.tzx".into(), data: tape });
        h.send(Command::SetSpeed(Speed::Unlimited));
        // Loading (fast-load trap + accelerated loader) finishes well within this.
        wait_for(&h, "game loaded", 60.0, |s| s.frame >= 1500);
        h.send(Command::SetPaused(true));
        wait_for(&h, "pause", 5.0, |s| s.paused);
        for format in [zx::SnapshotFormat::Szx, zx::SnapshotFormat::Z80, zx::SnapshotFormat::Sna] {
            let path = dir.join(format!("horace.{}", format.extension()));
            h.send(Command::SaveSnapshot { path: path.clone(), format });
            wait_for(&h, "snapshot written", 5.0, |_| path.exists());
            std::thread::sleep(Duration::from_millis(50));
            let data = std::fs::read(&path).unwrap();
            assert!(data.len() > 6912, "{format:?}: {} bytes", data.len());

            // Load it into a fresh, paused machine and save it again: the
            // bytes must come back identical.
            let h2 = spawn(&Config::default());
            h2.send(Command::SetPaused(true));
            h2.send(Command::LoadFile { name: path.file_name().unwrap().to_string_lossy().into(), data: data.clone() });
            let again = dir.join(format!("again.{}", format.extension()));
            h2.send(Command::SaveSnapshot { path: again.clone(), format });
            wait_for(&h2, "second snapshot", 5.0, |_| again.exists());
            std::thread::sleep(Duration::from_millis(50));
            let msgs = messages(&h2);
            assert!(msgs.iter().any(|m| m.starts_with("loaded")), "{format:?}: {msgs:?}");
            let data2 = std::fs::read(&again).unwrap();
            assert!(data == data2, "{format:?}: save/load/save differs ({} vs {} bytes)", data.len(), data2.len());
            // And it runs: the loaded game keeps producing frames.
            h2.send(Command::SetPaused(false));
            wait_for(&h2, "running after load", 10.0, |s| s.frame > 10);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_games_joystick_is_matched() {
        let seen = |rows: u8, kempston: bool| InputSeen { rows, kempston, ..InputSeen::default() };
        assert_eq!(auto_joystick(&seen(0xFF, true)), Some(Joystick::Kempston));
        assert_eq!(auto_joystick(&InputSeen { fuller: true, ..InputSeen::default() }), Some(Joystick::Fuller));
        assert_eq!(auto_joystick(&seen(0x10, false)), Some(Joystick::Sinclair1));
        assert_eq!(auto_joystick(&seen(0x18, false)), Some(Joystick::Sinclair1));
        assert_eq!(auto_joystick(&seen(0x08, false)), Some(Joystick::Sinclair2));
        assert_eq!(auto_joystick(&seen(0x0C, false)), None, "1-5 among other keys: a menu");
        assert_eq!(auto_joystick(&seen(0xFF, false)), None, "any key");
        assert_eq!(auto_joystick(&seen(0, false)), None);
    }
}
