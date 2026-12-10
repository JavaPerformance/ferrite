//! Persistent settings (TOML in the platform config directory).
//!
//! Every section and field has a default, so old or hand-edited files with
//! missing keys still load. A file that does not parse is moved aside to
//! `ferrite.toml.bad` and the defaults are used.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Display filter (fragment shader).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    /// Nearest neighbour.
    Sharp,
    /// Sharp-bilinear: crisp pixels at any scale.
    #[default]
    Smooth,
    /// Scanlines, phosphor mask and glow.
    Crt,
    /// A PAL composite television: colour bleed, optional RF, plus the CRT.
    Pal,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::Sharp, Filter::Smooth, Filter::Crt, Filter::Pal];
    pub fn label(self) -> &'static str {
        match self {
            Filter::Sharp => "Sharp (nearest)",
            Filter::Smooth => "Smooth (sharp bilinear)",
            Filter::Crt => "CRT",
            Filter::Pal => "PAL TV (composite)",
        }
    }
}

/// Pixel aspect ratio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Aspect {
    /// The Spectrum's pixels as a PAL television shows them (slightly wide).
    #[default]
    Pal,
    /// Square pixels (1:1).
    Square,
}

/// How much of the border to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Border {
    /// Everything a PAL TV can show (48 pixels left/right/top, 56 bottom).
    #[default]
    Full,
    /// 32 pixels on every side.
    Normal,
    /// 16 pixels on every side.
    Small,
    /// The 256x192 paper only.
    None,
}

impl Border {
    pub const ALL: [Border; 4] = [Border::Full, Border::Normal, Border::Small, Border::None];

    pub fn label(self) -> &'static str {
        match self {
            Border::Full => "Full (48 px)",
            Border::Normal => "Normal (32 px)",
            Border::Small => "Small (16 px)",
            Border::None => "None",
        }
    }

    /// Visible source rectangle in framebuffer pixels: x, y, width, height.
    pub fn crop(self) -> [u32; 4] {
        let (w, h) = (zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32);
        let (px, py) = (zx::PAPER_X as u32, zx::PAPER_Y as u32);
        match self {
            Border::Full => [0, 0, w, h],
            Border::Normal => [px - 32, py - 32, 256 + 64, 192 + 64],
            Border::Small => [px - 16, py - 16, 256 + 32, 192 + 32],
            Border::None => [px, py, 256, 192],
        }
    }
}

/// Swapchain present mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum PresentMode {
    /// Vsync (always available).
    #[default]
    Fifo,
    /// Vsync without blocking; lowest latency without tearing.
    Mailbox,
    /// No vsync (may tear).
    Immediate,
}

impl PresentMode {
    pub const ALL: [PresentMode; 3] = [PresentMode::Fifo, PresentMode::Mailbox, PresentMode::Immediate];
    pub fn label(self) -> &'static str {
        match self {
            PresentMode::Fifo => "Vsync (FIFO)",
            PresentMode::Mailbox => "Vsync, low latency (Mailbox)",
            PresentMode::Immediate => "Off (Immediate, may tear)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CrtMask {
    None,
    #[default]
    ApertureGrille,
    SlotMask,
    ShadowMask,
}

impl CrtMask {
    pub const ALL: [CrtMask; 4] = [CrtMask::None, CrtMask::ApertureGrille, CrtMask::SlotMask, CrtMask::ShadowMask];
    pub fn label(self) -> &'static str {
        match self {
            CrtMask::None => "None",
            CrtMask::ApertureGrille => "Aperture grille",
            CrtMask::SlotMask => "Slot mask",
            CrtMask::ShadowMask => "Shadow mask",
        }
    }
    pub fn index(self) -> u32 {
        match self {
            CrtMask::None => 0,
            CrtMask::ApertureGrille => 1,
            CrtMask::SlotMask => 2,
            CrtMask::ShadowMask => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyboardMode {
    /// PC keys map to the Spectrum's physical layout.
    Positional,
    /// Typed characters produce the Spectrum key combination for them.
    #[default]
    Symbolic,
}

/// A joystick interface, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Joystick {
    #[default]
    None,
    Kempston,
    Sinclair1,
    Sinclair2,
    Cursor,
    Fuller,
}

impl Joystick {
    pub const ALL: [Joystick; 6] = [
        Joystick::None,
        Joystick::Kempston,
        Joystick::Sinclair1,
        Joystick::Sinclair2,
        Joystick::Cursor,
        Joystick::Fuller,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Joystick::None => "None",
            Joystick::Kempston => "Kempston",
            Joystick::Sinclair1 => "Sinclair 1 (Interface 2 left, keys 6-0)",
            Joystick::Sinclair2 => "Sinclair 2 (Interface 2 right, keys 1-5)",
            Joystick::Cursor => "Cursor / Protek (5-8, 0)",
            Joystick::Fuller => "Fuller",
        }
    }
    pub fn kind(self) -> Option<zx::JoystickKind> {
        match self {
            Joystick::None => None,
            Joystick::Kempston => Some(zx::JoystickKind::Kempston),
            Joystick::Sinclair1 => Some(zx::JoystickKind::Sinclair1),
            Joystick::Sinclair2 => Some(zx::JoystickKind::Sinclair2),
            Joystick::Cursor => Some(zx::JoystickKind::Cursor),
            Joystick::Fuller => Some(zx::JoystickKind::Fuller),
        }
    }
}

/// Emulation speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    #[default]
    #[serde(rename = "100")]
    Normal,
    #[serde(rename = "200")]
    Double,
    #[serde(rename = "400")]
    Quad,
    Unlimited,
}

impl Speed {
    pub const ALL: [Speed; 4] = [Speed::Normal, Speed::Double, Speed::Quad, Speed::Unlimited];
    /// Frames per real-time frame, `None` = as fast as possible.
    pub fn factor(self) -> Option<u32> {
        match self {
            Speed::Normal => Some(1),
            Speed::Double => Some(2),
            Speed::Quad => Some(4),
            Speed::Unlimited => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Speed::Normal => "100%",
            Speed::Double => "200%",
            Speed::Quad => "400%",
            Speed::Unlimited => "Unlimited",
        }
    }
}

/// CPU speed (turbo): T-states per frame as a multiple of the real machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CpuSpeed {
    #[default]
    #[serde(rename = "1x")]
    Real,
    #[serde(rename = "2x")]
    X2,
    #[serde(rename = "4x")]
    X4,
    #[serde(rename = "8x")]
    X8,
    #[serde(rename = "16x")]
    X16,
    #[serde(rename = "64x")]
    X64,
    #[serde(rename = "256x")]
    X256,
    /// As fast as the host allows within ~70 % of each frame.
    #[serde(rename = "max")]
    Max,
}

impl CpuSpeed {
    pub const ALL: [CpuSpeed; 8] = [
        CpuSpeed::Real,
        CpuSpeed::X2,
        CpuSpeed::X4,
        CpuSpeed::X8,
        CpuSpeed::X16,
        CpuSpeed::X64,
        CpuSpeed::X256,
        CpuSpeed::Max,
    ];
    /// Fixed multiplier, `None` for the adaptive maximum.
    pub fn multiplier(self) -> Option<u32> {
        Some(match self {
            CpuSpeed::Real => 1,
            CpuSpeed::X2 => 2,
            CpuSpeed::X4 => 4,
            CpuSpeed::X8 => 8,
            CpuSpeed::X16 => 16,
            CpuSpeed::X64 => 64,
            CpuSpeed::X256 => 256,
            CpuSpeed::Max => return None,
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            CpuSpeed::Real => "Real (1x, cycle-exact)",
            CpuSpeed::X2 => "2x",
            CpuSpeed::X4 => "4x",
            CpuSpeed::X8 => "8x",
            CpuSpeed::X16 => "16x",
            CpuSpeed::X64 => "64x",
            CpuSpeed::X256 => "256x",
            CpuSpeed::Max => "Max (adaptive)",
        }
    }
}

/// CPU engine used in turbo mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    #[default]
    Interpreter,
    /// The LLVM recompiler (builds with the `llvm` feature only).
    Llvm,
}

/// Pace the emulation by the display's vertical blank on ~50 Hz displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplaySync {
    /// When the display refreshes at 49-51 Hz (or a multiple: 100, 150, 200 Hz).
    #[default]
    Auto,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FastAudio {
    /// Silence while running faster than real time.
    #[default]
    Mute,
    /// Play every n-th frame's sound (normal pitch, choppy).
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AyChipCfg {
    #[default]
    Ay,
    Ym,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StereoCfg {
    Mono,
    #[default]
    Abc,
    Acb,
}

// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Config {
    pub machine: MachineCfg,
    pub video: VideoCfg,
    pub audio: AudioCfg,
    pub tape: TapeCfg,
    pub input: InputCfg,
    pub speed: SpeedCfg,
    pub ui: UiCfg,
    pub divmmc: DivmmcCfg,
    pub beta: BetaCfg,
    pub if1: If1Cfg,
    pub printer: PrinterCfg,
    /// Light gun by name (`LightGunKind::name`), if any.
    pub light_gun: Option<String>,
    pub netplay: NetplayCfg,
    pub library: LibraryCfg,
    pub studio: StudioCfg,
    pub ai: AiCfg,
    /// The Release button's optional outputs (U2).
    pub release: crate::release::Outputs,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineCfg {
    /// Model id: 16k, 48k, 128k, plus2, plus2a, plus3, pentagon.
    pub model: String,
    pub issue2: bool,
    pub ulaplus: bool,
    /// "Late" ULA timings (some 48K/128K boards).
    pub late_timings: bool,
    /// Second AY (TurboSound), AY on 16K/48K, sample DACs.
    pub turbosound: bool,
    pub ay_on_48k: bool,
    pub specdrum: bool,
    pub covox: bool,
    /// CPU speed (turbo).
    pub cpu_speed: CpuSpeed,
    /// Compile BASIC programs to native code on RUN (`llvm` builds).
    pub native_basic: bool,
    /// Native BASIC with the ROM's 5-byte arithmetic (bit-exact, slower).
    pub exact_arithmetic: bool,
    /// What the turbo hotkey switches to from 1x.
    pub turbo_speed: CpuSpeed,
    pub engine: Engine,
}

impl Default for MachineCfg {
    fn default() -> Self {
        MachineCfg {
            model: zx::Model::default().id().to_string(),
            issue2: false,
            ulaplus: false,
            late_timings: false,
            turbosound: false,
            ay_on_48k: false,
            specdrum: false,
            covox: false,
            cpu_speed: CpuSpeed::Real,
            native_basic: false,
            exact_arithmetic: false,
            turbo_speed: CpuSpeed::Max,
            engine: Engine::Interpreter,
        }
    }
}

impl MachineCfg {
    pub fn model(&self) -> zx::Model {
        zx::Model::from_id(&self.model).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoCfg {
    pub filter: Filter,
    /// A black-and-white TV: the picture shown as its brightness only
    /// (Rec. 601 luma of each pixel), with every filter. Through the PAL
    /// filter the grey picture carries no colour signal, as on a real
    /// black-and-white set. Off by default.
    pub mono: bool,
    pub integer_scaling: bool,
    pub aspect: Aspect,
    pub border: Border,
    pub fullscreen: bool,
    pub present_mode: PresentMode,
    /// Lock the emulation to ~50 Hz displays (judder-free scrolling).
    pub sync_to_display: DisplaySync,
    /// GPU name (substring) or index; empty = automatic (prefer discrete).
    pub gpu: String,
    /// Initial window scale (times the full-border frame).
    pub window_scale: u32,
    pub crt: CrtCfg,
    pub pal: PalCfg,
    /// Flicker blending (CRT.md 11.4). A file from before it has none:
    /// off, its old look; new users get blending where pixels alternate.
    #[serde(default)]
    pub motion: crate::video::settings::MotionCfg,
    /// The connection to the tube (CRT.md 11.3).
    pub signal: crate::video::settings::SignalCfg,
    /// The bezel around the picture in play mode (CRT.md 11.10); none by
    /// default.
    #[serde(default)]
    pub bezel: crate::video::bezel::BezelCfg,
    /// The display preset last chosen (`video::presets::PRESETS`); empty
    /// in a file from before presets. Any later change makes the look
    /// "Custom (based on it)".
    #[serde(default)]
    pub preset: String,
    /// Statistics overlay (frame times, audio latency).
    pub show_stats: bool,
    /// Frame budget bar beside the picture (busy T-states per scanline).
    pub budget_overlay: bool,
}

impl Default for VideoCfg {
    fn default() -> Self {
        VideoCfg {
            filter: Filter::default(),
            mono: false,
            integer_scaling: false,
            aspect: Aspect::default(),
            border: Border::default(),
            fullscreen: false,
            present_mode: PresentMode::default(),
            sync_to_display: DisplaySync::Auto,
            gpu: String::new(),
            window_scale: 3,
            crt: CrtCfg::default(),
            pal: PalCfg::default(),
            motion: crate::video::settings::MotionCfg::new_user(),
            signal: Default::default(),
            bezel: Default::default(),
            preset: crate::video::settings::NEW_USER_PRESET.to_string(),
            show_stats: false,
            budget_overlay: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrtCfg {
    /// 0 = no scanlines, 1 = full beam profile.
    pub scanlines: f32,
    pub mask: CrtMask,
    pub mask_strength: f32,
    pub glow: f32,
    /// Screen curvature: 0 flat, 1 the older "on". Files from before read
    /// `true` as 1.
    #[serde(deserialize_with = "crate::video::settings::curvature_amount")]
    pub curvature: f32,
    /// Darker corners: 0 none, 0.6 the older "on" (`true` reads as 0.6).
    #[serde(deserialize_with = "crate::video::settings::vignette_amount")]
    pub vignette: f32,
    // The newer tube settings (CRT.md 11.12). Their defaults keep the
    // older picture; presets change them.
    /// Beam width (in lines, as a Gaussian's sigma) for dark and for bright
    /// colours.
    pub beam_min: f32,
    pub beam_max: f32,
    /// The beam integrated over each screen pixel: even scanlines at any
    /// window size.
    pub even_scanlines: bool,
    /// Phosphor triads per picture height; 0: the older fixed mask.
    pub mask_tvl: f32,
    pub mask_layout: crate::video::settings::MaskLayout,
    pub mask_policy: crate::video::settings::MaskPolicy,
    /// Light scattered in the glass around bright areas, and its reach in
    /// Spectrum pixels.
    pub halation: f32,
    pub halation_radius: f32,
    /// The picture grows slightly with its average brightness.
    pub raster_bloom: f32,
    pub glow_mode: crate::video::settings::GlowMode,
    pub curvature_shape: crate::video::settings::CurvatureShape,
    /// Rounded corners (with curvature), as a share of the picture's height.
    pub corner_radius: f32,
    /// Picture hidden behind the bezel, % per side.
    pub overscan: f32,
    /// Red and blue beams off target, in Spectrum pixels: everywhere, and
    /// more towards the edges.
    pub convergence: f32,
    pub misconvergence: f32,
    /// Faint horizontal support wires of an aperture grille (0-2).
    pub damper_wires: u32,
    /// Room light on the glass: the share of white a black screen shows
    /// (display space).
    pub ambient: f32,
    /// Phosphor afterglow: strength, and time to fade to 10 % (ms).
    pub persistence: f32,
    pub persistence_ms: f32,
}

impl Default for CrtCfg {
    fn default() -> Self {
        CrtCfg {
            scanlines: 0.75,
            mask: CrtMask::default(),
            mask_strength: 0.3,
            glow: 0.10,
            curvature: 0.0,
            vignette: 0.0,
            beam_min: 0.16,
            beam_max: 0.30,
            even_scanlines: false,
            mask_tvl: 0.0,
            mask_layout: Default::default(),
            mask_policy: Default::default(),
            halation: 0.0,
            halation_radius: 4.0,
            raster_bloom: 0.0,
            glow_mode: Default::default(),
            curvature_shape: Default::default(),
            corner_radius: 0.03,
            overscan: 0.0,
            convergence: 0.0,
            misconvergence: 0.0,
            damper_wires: 0,
            ambient: 0.0,
            persistence: 0.0,
            persistence_ms: 8.0,
        }
    }
}

/// The PAL TV filter (it also uses the CRT settings for the tube).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PalCfg {
    /// Colour bleed: chroma bandwidth, 0 = sharp colour, 1 = a real PAL TV, 2 = worse.
    pub colour_bleed: f32,
    /// RF reception: 0 = composite (clean), up to 1 = noisy aerial with ghosting.
    pub rf: f32,
}

impl Default for PalCfg {
    fn default() -> Self {
        PalCfg { colour_bleed: 1.0, rf: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioCfg {
    pub enabled: bool,
    /// Master volume 0-1.
    pub volume: f32,
    pub beeper_volume: f32,
    pub ay_volume: f32,
    pub ay_chip: AyChipCfg,
    pub ay_stereo: StereoCfg,
    /// Target amount of queued sound (the audio latency), milliseconds.
    pub latency_ms: f32,
}

impl Default for AudioCfg {
    fn default() -> Self {
        AudioCfg {
            enabled: true,
            volume: 0.8,
            beeper_volume: 0.8,
            ay_volume: 0.8,
            ay_chip: AyChipCfg::default(),
            ay_stereo: StereoCfg::default(),
            latency_ms: 40.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TapeCfg {
    pub fast_load: bool,
    pub auto_play: bool,
    pub accelerate: bool,
    pub sound: bool,
    /// Run at full speed while a program reads the tape.
    pub auto_fast_forward: bool,
    /// How a tape starts on the 128K models.
    pub on_128k: Tape128,
    /// Machine choice for a tape loaded on a 16K/48K (`zx::assess`).
    pub switch_machine: SwitchMachine,
    /// Switch by itself from this confidence (percent; auto).
    pub switch_at: u8,
    /// Ask from this confidence (percent; auto and ask).
    pub ask_from: u8,
}

impl Default for TapeCfg {
    fn default() -> Self {
        TapeCfg {
            fast_load: true,
            auto_play: true,
            accelerate: true,
            sound: true,
            auto_fast_forward: true,
            on_128k: Tape128::Auto,
            switch_machine: SwitchMachine::Auto,
            switch_at: 90,
            ask_from: 60,
        }
    }
}

/// What happens when a tape loaded on a 16K/48K is better on another
/// machine (`[tape] switch_machine`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SwitchMachine {
    /// Switch by itself when sure (`switch_at`), ask in the middle band.
    #[default]
    Auto,
    /// Ask before every switch (from `ask_from`).
    Ask,
    /// Never switch (the AY on the 48K is still offered).
    Never,
}

impl SwitchMachine {
    pub const ALL: [SwitchMachine; 3] = [SwitchMachine::Auto, SwitchMachine::Ask, SwitchMachine::Never];

    pub fn label(self) -> &'static str {
        match self {
            SwitchMachine::Auto => "Switch by itself when sure (recommended)",
            SwitchMachine::Ask => "Ask first",
            SwitchMachine::Never => "Never switch",
        }
    }
}

/// How a tape starts on the 128K models (`zx::Tape128Mode`): many 48K
/// games crash in 128 BASIC, which 48 BASIC entered with USR 0 avoids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Tape128 {
    /// Choose the ROM and paging mode from the tape.
    #[default]
    Auto,
    /// Always the 128K menu's tape loader.
    Basic128,
    /// Always 48 BASIC entered with USR 0 (paging not locked).
    Usr0,
    /// 48 BASIC with the hardware paging lock set.
    Basic48,
}

impl Tape128 {
    pub const ALL: [Tape128; 4] = [Tape128::Auto, Tape128::Basic128, Tape128::Usr0, Tape128::Basic48];

    pub fn label(self) -> &'static str {
        match self {
            Tape128::Auto => "Auto (recommended)",
            Tape128::Basic128 => "128 BASIC",
            Tape128::Usr0 => "USR 0 (paging unlocked)",
            Tape128::Basic48 => "48 BASIC (paging locked)",
        }
    }

    pub fn mode(self) -> zx::Tape128Mode {
        match self {
            Tape128::Auto => zx::Tape128Mode::Auto,
            Tape128::Basic128 => zx::Tape128Mode::Basic128,
            Tape128::Usr0 => zx::Tape128Mode::Usr0,
            Tape128::Basic48 => zx::Tape128Mode::Basic48,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputCfg {
    pub keyboard_mode: KeyboardMode,
    /// Arrow keys + fire key drive this joystick instead of the cursor keys.
    pub keyboard_joystick: Joystick,
    /// Fire key for the keyboard joystick (a winit `KeyCode` name, e.g. "AltRight", "Tab").
    pub fire_key: String,
    /// Interface for gamepads without an explicit entry in `gamepads`.
    pub gamepad_default: Joystick,
    /// Per-gamepad interface, keyed by the pad's name.
    pub gamepads: BTreeMap<String, Joystick>,
    pub gamepad_deadzone: f32,
    pub kempston_mouse: bool,
    /// Host pixels per Spectrum mouse step.
    pub mouse_sensitivity: f32,
    /// The mouse steers the game's joystick (not with the Kempston mouse).
    pub mouse_joystick: bool,
    pub mouse_joy_style: crate::input::mouse_joy::Style,
    /// The interface the mouse joystick drives (None: the gamepads').
    pub mouse_joy_interface: Option<Joystick>,
    pub mouse_joy_sensitivity: f32,
    /// 0-1, of a full push (relative) or of the travel (position).
    pub mouse_joy_deadzone: f32,
    /// Mouse buttons in joystick mode: button name (`bindings::MouseButton`)
    /// → what it does (`bindings::Target` text).
    pub mouse_buttons: BTreeMap<String, String>,
    /// Gamepad buttons (gilrs names) → what they do; unlisted buttons keep
    /// the default (face buttons fire, Start ENTER, Select SPACE).
    pub pad_buttons: BTreeMap<String, String>,
    /// Pads (without their own choice) and the mouse joystick drive the
    /// joystick the game is seen reading.
    pub joystick_auto: bool,
}

impl Default for InputCfg {
    fn default() -> Self {
        InputCfg {
            keyboard_mode: KeyboardMode::default(),
            keyboard_joystick: Joystick::None,
            fire_key: "AltRight".into(),
            gamepad_default: Joystick::Kempston,
            gamepads: BTreeMap::new(),
            gamepad_deadzone: 0.35,
            kempston_mouse: false,
            mouse_sensitivity: 1.0,
            mouse_joystick: false,
            mouse_joy_style: Default::default(),
            mouse_joy_interface: None,
            mouse_joy_sensitivity: 1.0,
            mouse_joy_deadzone: 0.2,
            mouse_buttons: crate::input::bindings::default_mouse_buttons(),
            pad_buttons: BTreeMap::new(),
            joystick_auto: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedCfg {
    /// Speed while the fast-forward key is held or toggled.
    pub fast_forward: Speed,
    pub fast_audio: FastAudio,
    pub rewind: bool,
    /// Seconds of history kept for rewinding.
    pub rewind_seconds: u32,
    /// Memory limit for the rewind history, MiB.
    pub rewind_memory_mb: u32,
    /// Frames stepped back per frame while rewinding (1 = real time).
    pub rewind_speed: u32,
    /// Run-ahead frames (0-3): show the future to hide the game's own input lag.
    pub run_ahead: u32,
}

impl Default for SpeedCfg {
    fn default() -> Self {
        SpeedCfg {
            fast_forward: Speed::Unlimited,
            fast_audio: FastAudio::Mute,
            rewind: true,
            rewind_seconds: 20,
            rewind_memory_mb: 256,
            rewind_speed: 2,
            run_ahead: 0,
        }
    }
}

/// The UI text size's range, in % (U1-12).
pub const TEXT_SIZE: (u32, u32) = (90, 150);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiCfg {
    pub recent_files: Vec<PathBuf>,
    pub last_dir: Option<PathBuf>,
    pub quick_slot: u8,
    /// Pause while the window is in the background.
    pub pause_on_focus_loss: bool,
    /// The assembler's file, and GIF frame rate (50 or 25).
    pub asm_file: Option<PathBuf>,
    pub gif_fps: u32,
    /// Symbol files loaded into the debugger.
    pub symbol_files: Vec<PathBuf>,
    /// Game projects opened lately (their ferrite-game.toml), newest first.
    pub recent_projects: Vec<PathBuf>,
    /// The studio's dock layout and the play / studio mode.
    pub layout: LayoutCfg,
    /// The frame budget in the status bar for Kit games (U1-11).
    pub budget_chip: bool,
    /// The UI's text size, in % (90-150; U1-12).
    pub text_size: u32,
    /// The start page when Ferrite starts with nothing to load (U3; it is
    /// always shown the first time).
    pub start_page: bool,
    /// The lessons finished (their ids, U3).
    pub lessons_done: Vec<String>,
    /// The Editor's open tabs (U7.0): restored at start.
    pub editor: EditorCfg,
}

/// The Editor's session (U7.0): its tabs, which one is in front and the
/// files opened lately. Unsaved text lives in autosave files in Ferrite's
/// data folder, never in the user's files.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorCfg {
    /// A session was saved (an empty list then means every tab was closed).
    pub saved: bool,
    pub tabs: Vec<EditorTabCfg>,
    pub active: usize,
    /// Files opened lately, newest first (Ctrl+P lists them after the
    /// project's files).
    pub recent: Vec<PathBuf>,
    /// The split views (U7.2), if split.
    pub split: Option<EditorSplitCfg>,
    /// The minimap is off (U7.2; on by default).
    pub no_minimap: bool,
}

/// The Editor's split (U7.2): the other side's tab, the layout, and that
/// side's own cursor and folds when it shows the tab in front too.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSplitCfg {
    /// The other side's tab (an index into `tabs`).
    pub other: usize,
    pub side_by_side: bool,
    /// The tab in front is on the second side (right or bottom).
    pub front_second: bool,
    /// The other side's cursor (a byte offset) and folded lines.
    pub cursor: usize,
    pub folds: Vec<usize>,
    /// U7.4: every view (up to 4) when there are more than two, or the
    /// dividers were moved: their tabs, own cursors and folds; the one in
    /// front, the layout (`row`, `column`, `grid`) and the dividers (as
    /// fractions of the width and height). Empty: the two views above.
    pub views: Vec<EditorViewCfg>,
    pub front: usize,
    pub layout: String,
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
}

/// One view of the split Editor (U7.4): its tab (an index into `tabs`),
/// its own cursor (a byte offset) and folded lines.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorViewCfg {
    pub tab: usize,
    pub cursor: usize,
    pub folds: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorTabCfg {
    /// The file; None for an untitled text.
    pub path: Option<PathBuf>,
    /// An untitled text's name ("Untitled 2").
    pub label: Option<String>,
    /// The cursor (a byte offset).
    pub cursor: usize,
    /// The unsaved text's autosave file (in the data folder's `editor/`).
    pub autosave: Option<String>,
    /// The folded regions' first lines (U7.2, 0-based).
    pub folds: Vec<usize>,
    /// An untitled text's chosen language ("asm", "c", "basic", "text";
    /// U7.3c). None: detected from the text.
    pub lang: Option<String>,
    /// Word wrap in this tab (U7.4).
    pub wrap: bool,
}

impl Default for UiCfg {
    fn default() -> Self {
        UiCfg {
            recent_files: Vec::new(),
            last_dir: None,
            quick_slot: 1,
            pause_on_focus_loss: false,
            asm_file: None,
            gif_fps: 50,
            symbol_files: Vec::new(),
            recent_projects: Vec::new(),
            layout: LayoutCfg::default(),
            budget_chip: true,
            text_size: 100,
            start_page: true,
            lessons_done: Vec::new(),
            editor: EditorCfg::default(),
        }
    }
}

/// Play mode shows only the picture (and the menu bar at the top edge);
/// studio mode adds the menu bar, the docks and the status bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiMode {
    #[default]
    Play,
    Studio,
}

/// The studio's dockable tabs (every tool that used to be a window).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabId {
    Project,
    /// The project's build report and errors.
    Output,
    Library,
    /// A library title's instructions text.
    Instructions,
    Designer,
    Assembler,
    Controls,
    Debugger,
    Memory,
    Trace,
    Profiler,
    Graphics,
    SoundChip,
    Budget,
    /// Source-level debugging of compiled C and BASIC (compilers M5).
    Source,
    Studio,
    /// The graphics studio's export of a sprite, tiles or a font.
    Export,
    SpriteImport,
    Music,
    Tracker,
    PianoRoll,
    Piano,
    Machines,
    Scopes,
    Samples,
    Ornaments,
    BeeperEffects,
    MusicExport,
    Cues,
    Composer,
    SignalMonitors,
    ImageConverter,
    Sprites,
    AssetEditor,
    Tiles,
    Font,
    Tape,
    Cheats,
    Netplay,
    Divmmc,
    Beta,
    If1,
    Printer,
    Stats,
    Keys,
    /// The session's messages (every toast, with details).
    Messages,
    /// The Help tab (Documentation, What's new, About; "about" in the
    /// settings for the older name).
    About,
    /// The machine and its add-ons, for this game or as defaults (U1-16).
    Hardware,
    /// Time travel: the session history, who changed a byte, replays (S4).
    History,
    /// The lessons (U3).
    Learn,
    /// "One line, three ways": ROM BASIC, zxbc and zxc side by side (U3).
    ThreeWays,
    /// Every setting in one searchable place (U3, F15).
    Settings,
    /// The robot playtester (S5).
    Playtest,
    /// The memory budget: a map of all 64K and the banks (S6).
    MemBudget,
    /// A tab this version does not know (from a newer settings file).
    #[serde(other)]
    Unknown,
}

/// The three dock areas around the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockSide {
    Left,
    Right,
    Bottom,
}

impl DockSide {
    pub const ALL: [DockSide; 3] = [DockSide::Left, DockSide::Right, DockSide::Bottom];
}

/// One dock area: its tabs in order, the one shown, its size in points
/// (width for the sides, height for the bottom) and whether it is open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockCfg {
    pub tabs: Vec<TabId>,
    pub active: Option<TabId>,
    pub size: f32,
    pub expanded: bool,
}

impl Default for DockCfg {
    fn default() -> Self {
        DockCfg { tabs: Vec::new(), active: None, size: 320.0, expanded: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutCfg {
    pub mode: UiMode,
    pub left: DockCfg,
    pub right: DockCfg,
    pub bottom: DockCfg,
    /// The Spectrum picture is folded to a strip: the bottom dock takes
    /// the full height (its own size is kept for when it unfolds).
    pub picture_folded: bool,
    /// Workspace selection lasts for this session. The dock arrangement and
    /// each workspace's display preferences are saved independently.
    #[serde(skip)]
    pub graphics_workspace: bool,
    pub graphics_preview_left: bool,
    pub graphics_editor_share: f32,
    #[serde(skip)]
    pub music_workspace: bool,
    pub music_preview_left: bool,
    pub music_editor_share: f32,
    pub music_composer: bool,
    pub music_keyboard: bool,
    pub music_signals: bool,
    /// U1.3: the Editor in the centre and the screen at the top of the
    /// left dock (`ui/swap.rs`); what to put back when it swaps back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swap: Option<crate::ui::swap::Swapped>,
}

impl Default for LayoutCfg {
    /// Left: the project; right (folded until used): the AI designer and
    /// the assembler; bottom (folded until used): build output, debugger
    /// and the library (wide there: its list beside the details). The side
    /// docks take 22 % of the window (at least 260 pt) until resized.
    fn default() -> Self {
        LayoutCfg {
            mode: UiMode::Play,
            left: DockCfg { tabs: vec![TabId::Project], active: Some(TabId::Project), size: AUTO_SIZE, expanded: true },
            right: DockCfg {
                tabs: vec![TabId::Designer, TabId::Assembler],
                active: Some(TabId::Designer),
                size: AUTO_SIZE,
                expanded: false,
            },
            bottom: DockCfg {
                tabs: vec![TabId::Output, TabId::Debugger, TabId::Library],
                active: Some(TabId::Output),
                size: 280.0,
                expanded: false,
            },
            picture_folded: false,
            graphics_workspace: false,
            graphics_preview_left: false,
            graphics_editor_share: 0.68,
            music_workspace: false,
            music_preview_left: false,
            music_editor_share: 0.68,
            music_composer: true,
            music_keyboard: true,
            music_signals: true,
            swap: None,
        }
    }
}

impl LayoutCfg {
    pub fn dock(&self, side: DockSide) -> &DockCfg {
        match side {
            DockSide::Left => &self.left,
            DockSide::Right => &self.right,
            DockSide::Bottom => &self.bottom,
        }
    }

    pub fn dock_mut(&mut self, side: DockSide) -> &mut DockCfg {
        match side {
            DockSide::Left => &mut self.left,
            DockSide::Right => &mut self.right,
            DockSide::Bottom => &mut self.bottom,
        }
    }

    /// The dock holding `tab`.
    pub fn side_of(&self, tab: TabId) -> Option<DockSide> {
        DockSide::ALL.into_iter().find(|s| self.dock(*s).tabs.contains(&tab))
    }

    pub fn workspace_tab(&self) -> Option<TabId> {
        if self.music_workspace { Some(TabId::Music) } else if self.graphics_workspace { Some(TabId::Studio) } else { None }
    }

    /// Every tab in the layout.
    pub fn tabs(&self) -> impl Iterator<Item = TabId> + '_ {
        DockSide::ALL.into_iter().flat_map(|s| self.dock(s).tabs.iter().copied())
    }

    /// Unknown and duplicate tabs out, the active tab one of the dock's,
    /// sizes in range.
    pub fn sanitize(&mut self) {
        if self.music_workspace { self.graphics_workspace = false; }
        for share in [&mut self.music_editor_share, &mut self.graphics_editor_share] {
            *share = if share.is_finite() { share.clamp(0.35, 0.9) } else { 0.68 };
        }
        let mut seen = std::collections::HashSet::new();
        for side in DockSide::ALL {
            let d = self.dock_mut(side);
            d.tabs.retain(|t| *t != TabId::Unknown && seen.insert(*t));
            if d.active.is_none_or(|a| !d.tabs.contains(&a)) {
                d.active = d.tabs.first().copied();
            }
            // 0: automatic (a side dock takes 22 % of the window, at least
            // 260 pt, until it is resized).
            d.size = if d.size == AUTO_SIZE {
                AUTO_SIZE
            } else if d.size.is_finite() {
                d.size.clamp(120.0, 2000.0)
            } else {
                320.0
            };
        }
    }
}

/// A dock size that follows the window.
pub const AUTO_SIZE: f32 = 0.0;

/// DivMMC: attached at start when `enabled` and the firmware file exists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DivmmcCfg {
    pub enabled: bool,
    /// The esxDOS ROM (ESXMMC.BIN), supplied by the user.
    pub firmware: Option<PathBuf>,
    pub ram_kb: usize,
    /// Next / ZX-Uno style automapping (48K BASIC ROM only).
    pub basic_rom_only: bool,
    /// Card image in slot 0, reinserted at start.
    pub card: Option<PathBuf>,
}

impl Default for DivmmcCfg {
    fn default() -> Self {
        DivmmcCfg { enabled: false, firmware: None, ram_kb: 128, basic_rom_only: false, card: None }
    }
}

/// Beta 128 (TR-DOS): attached at start when `enabled` and the ROM exists.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BetaCfg {
    pub enabled: bool,
    /// A 16 KB TR-DOS ROM, supplied by the user.
    pub rom: Option<PathBuf>,
    pub autoboot: bool,
}

/// Interface 1: attached at start when `enabled` and the ROM exists.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct If1Cfg {
    pub enabled: bool,
    /// The 8 KB Interface 1 ROM, supplied by the user.
    pub rom: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PrinterCfg {
    pub enabled: bool,
    pub alphacom: bool,
}

/// A game in the library's recent or favourites list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LibItem {
    /// ZXDB id, e.g. "0026600".
    pub id: String,
    pub title: String,
    pub year: Option<u16>,
    pub publisher: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryCfg {
    /// Use the cache only; never go online.
    pub offline: bool,
    /// Fetch loading screens for the result list.
    pub thumbnails: bool,
    /// Point gamepads and the arrow keys at the game's joystick on Play.
    pub set_joystick: bool,
    /// Switch to the recommended model on Play.
    pub set_model: bool,
    /// The pane's source: "folders", "catalogue", "favourites", "recent"
    /// ("" until chosen: the folders when there are some).
    pub source: String,
    /// Card picture scale (1: the Spectrum's 256 x 192 pixels).
    pub card_scale: f32,
    /// Results as a list instead of a grid.
    pub list_view: bool,
    /// The last search text.
    pub search: String,
    pub recent: Vec<LibItem>,
    pub favourites: Vec<LibItem>,
    /// The user's own folders of games, shown under "My folders".
    pub folders: Vec<PathBuf>,
    /// Picture on result cards: the loading screen, or the cover scan.
    pub thumbnail_picture: ThumbPicture,
    /// Cap of the cached screens, covers and card pictures, in MB (the
    /// least recently used go first).
    pub image_cache_mb: u32,
    /// The filter chips and sort orders, as last set.
    pub chips: LibraryChips,
}

/// The Library's filter chips and sort menus, kept across restarts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryChips {
    /// My folders: machine and kind of file.
    pub m48: bool,
    pub m128: bool,
    pub tapes: bool,
    pub snapshots: bool,
    pub disks: bool,
    /// My folders' sort: "title", "oldest", "newest", "publisher".
    pub local_sort: String,
    /// The catalogue: "" (any), "48k", "128k", "plus3", "pentagon".
    pub machine: String,
    /// A ZXDB genre ("" for any).
    pub genre: String,
    /// First and last year, when the Years chip is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub years: Option<[u16; 2]>,
    pub free_only: bool,
    pub in_my_folders: bool,
    /// The catalogue's sort: "relevance", "title", "oldest", "newest", "score".
    pub sort: String,
}

/// What a result card shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThumbPicture {
    /// The loading screen (else the in-game screen).
    #[default]
    Screen,
    /// The front cover (else the loading screen).
    Cover,
}

impl Default for LibraryCfg {
    fn default() -> Self {
        LibraryCfg {
            offline: false,
            thumbnails: true,
            set_joystick: true,
            set_model: true,
            source: String::new(),
            card_scale: 0.75,
            list_view: false,
            search: String::new(),
            recent: Vec::new(),
            favourites: Vec::new(),
            folders: Vec::new(),
            thumbnail_picture: ThumbPicture::Screen,
            image_cache_mb: 256,
            chips: LibraryChips::default(),
        }
    }
}

#[cfg_attr(not(feature = "library"), allow(dead_code))]
impl LibraryCfg {
    pub const MAX_RECENT: usize = 30;

    pub fn add_recent(&mut self, item: LibItem) {
        self.recent.retain(|i| i.id != item.id);
        self.recent.insert(0, item);
        self.recent.truncate(Self::MAX_RECENT);
    }

    pub fn is_favourite(&self, id: &str) -> bool {
        self.favourites.iter().any(|i| i.id == id)
    }

    /// Add a folder (not twice); true if it was new.
    pub fn add_folder(&mut self, dir: PathBuf) -> bool {
        if self.folders.contains(&dir) {
            return false;
        }
        self.folders.push(dir);
        true
    }

    pub fn remove_folder(&mut self, dir: &Path) {
        self.folders.retain(|d| d != dir);
    }

    pub fn toggle_favourite(&mut self, item: LibItem) {
        if self.is_favourite(&item.id) {
            self.favourites.retain(|i| i.id != item.id);
        } else {
            self.favourites.push(item);
            self.favourites.sort_by_key(|i| i.title.to_lowercase());
        }
    }
}

/// Which "brain" drives the AI game designer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiBackend {
    /// The Claude API with an API key (or the Anthropic CLI's login).
    #[default]
    Api,
    /// The user's Claude Code CLI and its Claude login (their plan).
    ClaudeCode,
    /// The user's Codex CLI and its ChatGPT login (their plan).
    Codex,
    GeminiCli,
    Ollama,
    LmStudio,
    LlamaCpp,
    OpenAi,
    Mistral,
    Groq,
    Xai,
}

impl AiBackend {
    pub fn local_port(self) -> Option<u16> {
        match self {
            Self::Ollama => Some(11434),
            Self::LmStudio => Some(1234),
            Self::LlamaCpp => Some(8080),
            _ => None,
        }
    }

    pub(crate) fn hosted(self) -> Option<crate::ui::music::providers::Hosted> {
        use crate::ui::music::providers::Hosted;
        match self {
            Self::OpenAi => Some(Hosted::OpenAi),
            Self::Mistral => Some(Hosted::Mistral),
            Self::Groq => Some(Hosted::Groq),
            Self::Xai => Some(Hosted::Xai),
            _ => None,
        }
    }

    pub fn chat(self) -> bool {
        self.local_port().is_some() || self.hosted().is_some()
    }

    fn initial_model(self) -> &'static str {
        if self == Self::Ollama { "qwen3:8b" } else { self.hosted().map_or("", |p| p.default_model()) }
    }
}

/// The designer's speed modes: the selector next to Send. Each is a model
/// and an effort per backend (Settings), sent with each message; switching
/// keeps the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiMode {
    /// Routine changes: a faster, cheaper model.
    Quick,
    #[default]
    Normal,
    /// Hard debugging: more thinking.
    Deep,
}

impl AiMode {
    pub const ALL: [AiMode; 3] = [AiMode::Quick, AiMode::Normal, AiMode::Deep];

    pub fn label(self) -> &'static str {
        match self {
            AiMode::Quick => "Quick",
            AiMode::Normal => "Normal",
            AiMode::Deep => "Deep",
        }
    }
}

/// One mode's model and effort for one backend. Empty: Claude Code's or
/// Codex's own default (no flag); the API always has both.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeChoice {
    pub model: String,
    pub effort: String,
}

impl ModeChoice {
    fn new(model: &str, effort: &str) -> ModeChoice {
        ModeChoice { model: model.into(), effort: effort.into() }
    }
}

/// The three modes of one backend (`[ai.api_modes.quick]` ...).
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeSet {
    pub quick: ModeChoice,
    pub normal: ModeChoice,
    pub deep: ModeChoice,
}

impl ModeSet {
    /// Quick: Sonnet, medium; Normal: Opus, medium; Deep: Opus, high.
    pub fn api_default() -> ModeSet {
        ModeSet {
            quick: ModeChoice::new("claude-sonnet-5-5", "medium"),
            normal: ModeChoice::new("claude-opus-5-5", "medium"),
            deep: ModeChoice::new("claude-opus-5-5", "high"),
        }
    }

    /// The same with Claude Code's aliases.
    pub fn claude_code_default() -> ModeSet {
        ModeSet {
            quick: ModeChoice::new("sonnet", "medium"),
            normal: ModeChoice::new("opus", "medium"),
            deep: ModeChoice::new("opus", "high"),
        }
    }

    /// Codex's default model, its reasoning effort low / medium / high.
    pub fn codex_default() -> ModeSet {
        ModeSet {
            quick: ModeChoice::new("", "low"),
            normal: ModeChoice::new("", "medium"),
            deep: ModeChoice::new("", "high"),
        }
    }

    pub fn get(&self, m: AiMode) -> &ModeChoice {
        match m {
            AiMode::Quick => &self.quick,
            AiMode::Normal => &self.normal,
            AiMode::Deep => &self.deep,
        }
    }

    pub fn get_mut(&mut self, m: AiMode) -> &mut ModeChoice {
        match m {
            AiMode::Quick => &mut self.quick,
            AiMode::Normal => &mut self.normal,
            AiMode::Deep => &mut self.deep,
        }
    }
}

/// AI game designer settings (never the API key: that lives in the OS
/// keyring or only in memory).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiCfg {
    /// Music co-composer provider and model preferences.
    pub music: crate::ui::music::MusicAiPreferences,
    /// `backend = "api" | "claude-code" | "codex"`.
    pub backend: AiBackend,
    /// The speed mode next to Send: `mode = "quick" | "normal" | "deep"`.
    pub mode: AiMode,
    /// Each mode's model and effort, per backend.
    pub api_modes: ModeSet,
    pub claude_code_modes: ModeSet,
    pub codex_modes: ModeSet,
    pub gemini_modes: ModeSet,
    pub chat_modes: std::collections::BTreeMap<AiBackend, ModeSet>,
    pub local_ports: std::collections::BTreeMap<AiBackend, u16>,
    pub model_images: std::collections::BTreeMap<AiBackend, bool>,
    pub chat_notice_ack: std::collections::BTreeMap<AiBackend, bool>,
    /// Stop a message's work at this estimated cost (US dollars).
    pub budget_usd: f64,
    /// The "what is sent and billed" notice was acknowledged.
    pub notice_ack: bool,
    /// The `claude` executable (empty: found on PATH).
    pub claude_code_path: String,
    pub claude_code_notice_ack: bool,
    /// The `codex` executable (empty: found on PATH).
    pub codex_path: String,
    pub gemini_path: String,
    pub codex_notice_ack: bool,
    /// Ask before the designer creates or changes project files (and the
    /// build's tape files). Off: those calls run without asking (the
    /// tools only ever reach inside the project directory).
    pub ask_files: bool,
    /// Ask before the designer runs the machine for a long time.
    pub ask_long_runs: bool,
    /// Steps one message may take (every backend): API requests, or a
    /// CLI's tool calls. At the limit the designer is asked to sum up.
    pub max_steps: u32,
    /// Claude Code and Codex: summarise (compact) the conversation when it
    /// nears this many tokens; 0: the CLI's own default.
    pub compact_at_tokens: u64,
    /// Files from before the speed modes: one model and effort (read once
    /// into the Normal mode by [`AiCfg::migrate`], never written).
    #[serde(rename = "model", skip_serializing)]
    pub legacy_model: Option<String>,
    #[serde(rename = "effort", skip_serializing)]
    pub legacy_effort: Option<String>,
    /// "" was Opus, "default" Claude Code's own default.
    #[serde(rename = "claude_code_model", skip_serializing)]
    pub legacy_claude_code_model: Option<String>,
    #[serde(rename = "codex_model", skip_serializing)]
    pub legacy_codex_model: Option<String>,
}

/// Limits of `[ai] max_steps`.
pub const AI_STEPS_RANGE: std::ops::RangeInclusive<u32> = 5..=500;

impl Default for AiCfg {
    fn default() -> Self {
        AiCfg {
            music: Default::default(),
            backend: AiBackend::Api,
            mode: AiMode::Normal,
            api_modes: ModeSet::api_default(),
            claude_code_modes: ModeSet::claude_code_default(),
            codex_modes: ModeSet::codex_default(),
            gemini_modes: ModeSet::default(),
            chat_modes: Default::default(),
            local_ports: Default::default(),
            model_images: Default::default(),
            chat_notice_ack: Default::default(),
            budget_usd: 5.0,
            notice_ack: false,
            claude_code_path: String::new(),
            claude_code_notice_ack: false,
            codex_path: String::new(),
            gemini_path: String::new(),
            codex_notice_ack: false,
            ask_files: true,
            ask_long_runs: true,
            max_steps: 60,
            compact_at_tokens: 160_000,
            legacy_model: None,
            legacy_effort: None,
            legacy_claude_code_model: None,
            legacy_codex_model: None,
        }
    }
}

impl AiCfg {
    /// The modes of a backend.
    pub fn modes(&self, b: AiBackend) -> &ModeSet {
        match b {
            AiBackend::Api => &self.api_modes,
            AiBackend::ClaudeCode => &self.claude_code_modes,
            AiBackend::Codex => &self.codex_modes,
            AiBackend::GeminiCli => &self.gemini_modes,
            _ => {
                static EMPTY: std::sync::LazyLock<ModeSet> = std::sync::LazyLock::new(ModeSet::default);
                self.chat_modes.get(&b).unwrap_or(&EMPTY)
            }
        }
    }

    pub fn modes_mut(&mut self, b: AiBackend) -> &mut ModeSet {
        match b {
            AiBackend::Api => &mut self.api_modes,
            AiBackend::ClaudeCode => &mut self.claude_code_modes,
            AiBackend::Codex => &mut self.codex_modes,
            AiBackend::GeminiCli => &mut self.gemini_modes,
            _ => self.chat_modes.entry(b).or_insert_with(|| {
                let m = ModeChoice::new(b.initial_model(), "");
                ModeSet { quick: m.clone(), normal: m.clone(), deep: m }
            }),
        }
    }

    /// The selected mode's model and effort for the current backend.
    pub fn active_model(&self) -> &str {
        if self.backend.chat() && !self.chat_modes.contains_key(&self.backend) {
            return self.backend.initial_model();
        }
        self.current().model.trim()
    }

    pub fn server_port(&self) -> Option<u16> {
        self.backend.local_port().map(|port| self.local_ports.get(&self.backend).copied().filter(|n| *n > 0).unwrap_or(port))
    }

    pub fn current(&self) -> &ModeChoice {
        self.modes(self.backend).get(self.mode)
    }

    /// A file from before the speed modes: the model and effort it chose
    /// become the Normal mode of each backend (Quick and Deep keep their
    /// defaults), so nothing chosen is lost; the old keys are not written
    /// again. Then empty values a hand-edited file may have are filled in.
    pub fn migrate(&mut self) {
        let effort = self.legacy_effort.take().map(|e| e.trim().to_string()).filter(|e| !e.is_empty());
        if let Some(m) = self.legacy_model.take().map(|m| m.trim().to_string()).filter(|m| !m.is_empty()) {
            self.api_modes.normal.model = m;
        }
        if let Some(m) = self.legacy_claude_code_model.take() {
            // "" (never chosen) was Opus; "default" stays Claude Code's own.
            let m = m.trim();
            self.claude_code_modes.normal.model = match m {
                "" => "opus".into(),
                m if m.eq_ignore_ascii_case("default") => String::new(),
                m => m.into(),
            };
        }
        if let Some(m) = self.legacy_codex_model.take() {
            self.codex_modes.normal.model = m.trim().to_string();
        }
        if let Some(e) = effort {
            for set in [&mut self.api_modes, &mut self.claude_code_modes, &mut self.codex_modes] {
                set.normal.effort = e.clone();
            }
        }
        // The API needs both values.
        let api = ModeSet::api_default();
        for m in AiMode::ALL {
            let c = self.api_modes.get_mut(m);
            if c.model.trim().is_empty() {
                c.model = api.get(m).model.clone();
            }
            if c.effort.trim().is_empty() {
                c.effort = api.get(m).effort.clone();
            }
        }
    }
}

/// Graphics studio settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioCfg {
    pub last_dir: Option<PathBuf>,
    /// The game project last opened (its ferrite-game.toml).
    pub project: Option<PathBuf>,
    /// Run the project's unit tests (tests/*.toml) after each successful
    /// Build in the Project tab.
    pub run_tests_after_build: bool,
    /// Save the Editor's changed project files before every build without
    /// asking (U7.0).
    pub save_before_build: bool,
    /// The Editor's T-states and bytes columns (U7.3b; also its toolbar).
    pub editor_tstates: bool,
    /// S6: the Editor's bytes column alone (with the T-states column it is
    /// there anyway).
    pub editor_bytes: bool,
    /// The Editor's completion list opens by itself after `.`, `->` and two
    /// letters (U7.3b; Ctrl+Space always).
    pub editor_auto_complete: bool,
    /// U1.3: while the screen and the Editor are swapped, the game pauses
    /// while the Editor has the keys.
    pub pause_while_editing: bool,
}

impl Default for StudioCfg {
    fn default() -> Self {
        StudioCfg {
            last_dir: None,
            project: None,
            run_tests_after_build: false,
            save_before_build: false,
            editor_tstates: false,
            editor_bytes: false,
            editor_auto_complete: true,
            pause_while_editing: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetplayCfg {
    pub port: u16,
    /// The last host joined (address:port).
    pub address: String,
    pub input_delay: u8,
    pub max_rollback: u8,
    /// Host: the joystick interface of player 1 and player 2.
    pub p1_joystick: Joystick,
    pub p2_joystick: Joystick,
}

impl Default for NetplayCfg {
    fn default() -> Self {
        NetplayCfg {
            port: 7777,
            address: String::new(),
            input_delay: 2,
            max_rollback: 8,
            p1_joystick: Joystick::Kempston,
            p2_joystick: Joystick::Sinclair1,
        }
    }
}

pub const MAX_RECENT: usize = 10;
pub const QUICK_SLOTS: u8 = 4;

impl Config {
    /// Machine options for `zx::Machine::set_options`.
    #[allow(clippy::needless_update)]
    pub fn machine_options(&self) -> zx::Options {
        zx::Options {
            issue2: self.machine.issue2,
            tape_fast_load: self.tape.fast_load,
            tape_auto_play: self.tape.auto_play,
            tape_accelerate: self.tape.accelerate,
            tape_sound: self.tape.sound,
            ay_chip: match self.audio.ay_chip {
                AyChipCfg::Ay => zx::AyChip::Ay8912,
                AyChipCfg::Ym => zx::AyChip::Ym2149,
            },
            ay_stereo: match self.audio.ay_stereo {
                StereoCfg::Mono => zx::StereoMode::Mono,
                StereoCfg::Abc => zx::StereoMode::Abc,
                StereoCfg::Acb => zx::StereoMode::Acb,
            },
            beeper_volume: self.audio.beeper_volume.clamp(0.0, 1.0),
            ay_volume: self.audio.ay_volume.clamp(0.0, 1.0),
            kempston_mouse: self.input.kempston_mouse,
            ulaplus: self.machine.ulaplus,
            late_timings: self.machine.late_timings,
            turbosound: self.machine.turbosound,
            ay_on_48k: self.machine.ay_on_48k,
            specdrum: self.machine.specdrum,
            covox: self.machine.covox,
            tape_128_mode: self.tape.on_128k.mode(),
            // Options added to the machine later keep their defaults.
            ..zx::Options::default()
        }
    }

    /// A game project (its manifest) to the front of the recent projects.
    pub fn add_recent_project(&mut self, manifest: &Path) {
        let path = manifest.canonicalize().unwrap_or_else(|_| manifest.to_path_buf());
        self.ui.recent_projects.retain(|p| p != &path);
        self.ui.recent_projects.insert(0, path);
        self.ui.recent_projects.truncate(MAX_RECENT);
    }

    pub fn add_recent(&mut self, path: &Path) {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.ui.recent_files.retain(|p| p != &path);
        self.ui.recent_files.insert(0, path.clone());
        self.ui.recent_files.truncate(MAX_RECENT);
        if let Some(dir) = path.parent() {
            self.ui.last_dir = Some(dir.to_path_buf());
        }
    }

    /// Clamp values a hand-edited file may have out of range.
    pub fn sanitize(&mut self) {
        self.ai.migrate();
        self.ai.max_steps = self.ai.max_steps.clamp(*AI_STEPS_RANGE.start(), *AI_STEPS_RANGE.end());
        self.ai.compact_at_tokens = self.ai.compact_at_tokens.min(2_000_000);
        let a = &mut self.audio;
        a.volume = a.volume.clamp(0.0, 1.0);
        a.beeper_volume = a.beeper_volume.clamp(0.0, 1.0);
        a.ay_volume = a.ay_volume.clamp(0.0, 1.0);
        a.latency_ms = a.latency_ms.clamp(20.0, 250.0);
        self.ui.text_size = self.ui.text_size.clamp(TEXT_SIZE.0, TEXT_SIZE.1);
        let v = &mut self.video;
        v.window_scale = v.window_scale.clamp(1, 8);
        v.crt.scanlines = v.crt.scanlines.clamp(0.0, 1.0);
        v.crt.mask_strength = v.crt.mask_strength.clamp(0.0, 1.0);
        v.crt.glow = v.crt.glow.clamp(0.0, 1.0);
        let s = &mut self.speed;
        s.rewind_seconds = s.rewind_seconds.clamp(1, 600);
        s.rewind_memory_mb = s.rewind_memory_mb.clamp(8, 8192);
        s.rewind_speed = s.rewind_speed.clamp(1, 8);
        s.run_ahead = s.run_ahead.min(3);
        self.netplay.input_delay = self.netplay.input_delay.min(8);
        self.netplay.max_rollback = self.netplay.max_rollback.min(30);
        if !matches!(self.divmmc.ram_kb, 128 | 512) {
            self.divmmc.ram_kb = 128;
        }
        self.ui.gif_fps = if self.ui.gif_fps <= 25 { 25 } else { 50 };
        self.video.pal.colour_bleed = self.video.pal.colour_bleed.clamp(0.0, 2.0);
        self.video.pal.rf = self.video.pal.rf.clamp(0.0, 1.0);
        let i = &mut self.input;
        i.gamepad_deadzone = i.gamepad_deadzone.clamp(0.05, 0.95);
        i.mouse_sensitivity = i.mouse_sensitivity.clamp(0.1, 10.0);
        i.mouse_joy_sensitivity = i.mouse_joy_sensitivity.clamp(0.1, 10.0);
        i.mouse_joy_deadzone = i.mouse_joy_deadzone.clamp(0.0, 0.9);
        if i.mouse_joystick && i.kempston_mouse {
            i.mouse_joystick = false;
        }
        if self.machine.turbo_speed == CpuSpeed::Real {
            self.machine.turbo_speed = CpuSpeed::Max;
        }
        if zx::Model::from_id(&self.machine.model).is_none() {
            self.machine.model = zx::Model::default().id().to_string();
        }
        self.ui.quick_slot = self.ui.quick_slot.clamp(1, QUICK_SLOTS);
        self.ui.recent_files.truncate(MAX_RECENT);
        self.ui.recent_projects.truncate(MAX_RECENT);
        self.ui.layout.sanitize();
    }
}

/// Platform directories (config, data, pictures).
pub fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("", "", "Ferrite")
}

pub fn default_config_path() -> Option<PathBuf> {
    project_dirs().map(|d| d.config_dir().join("ferrite.toml"))
}

/// Directory for quick-save slots.
pub fn state_dir() -> Option<PathBuf> {
    project_dirs().map(|d| d.data_dir().join("states"))
}

/// Load the configuration. Never fails: problems are logged and defaults used.
pub fn load(path: Option<&Path>) -> Config {
    let Some(path) = path else { return Config::default() };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            log::info!("no config file at {}; using defaults", path.display());
            return Config::default();
        }
        Err(e) => {
            log::warn!("cannot read {}: {e}; using defaults", path.display());
            return Config::default();
        }
    };
    match toml::from_str::<Config>(&text) {
        Ok(mut cfg) => {
            cfg.sanitize();
            log::info!("loaded config {}", path.display());
            cfg
        }
        Err(e) => {
            let bad = path.with_extension("toml.bad");
            log::warn!("config {} is invalid ({e}); moved to {}; using defaults", path.display(), bad.display());
            let _ = std::fs::rename(path, &bad);
            Config::default()
        }
    }
}

pub fn save(path: &Path, cfg: &Config) -> Result<(), String> {
    let text = toml::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // Write to a temporary file first so a crash cannot leave half a config.
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_returns_to_the_saved_docks_after_using_a_workspace() {
        for flag in ["music_workspace", "graphics_workspace"] {
            let legacy = format!(
                "[ui.layout]\nmode = 'studio'\n{flag} = true\nmusic_keyboard = false\n\
                 graphics_editor_share = 0.75\n[ui.layout.left]\ntabs = ['library']\nactive = 'library'\n"
            );
            let mut cfg: Config = toml::from_str(&legacy).unwrap();
            let layout = &mut cfg.ui.layout;
            assert_eq!(layout.workspace_tab(), None);
            assert_eq!(layout.mode, UiMode::Studio);
            assert_eq!(layout.left.active, Some(TabId::Library));
            assert!(!layout.music_keyboard);
            assert_eq!(layout.graphics_editor_share, 0.75);
            let expected = layout.clone();

            layout.music_workspace = flag == "music_workspace";
            layout.graphics_workspace = flag == "graphics_workspace";
            let saved = toml::to_string(&cfg).unwrap();
            assert!(!saved.contains(flag));
            let restarted: Config = toml::from_str(&saved).unwrap();
            assert_eq!(restarted.ui.layout, expected);
        }
    }

    #[test]
    fn roundtrip_and_partial() {
        let mut cfg = Config::default();
        cfg.video.filter = Filter::Crt;
        cfg.speed.fast_forward = Speed::Quad;
        cfg.input.gamepads.insert("Pad".into(), Joystick::Sinclair1);
        let text = toml::to_string_pretty(&cfg).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, cfg);

        let partial: Config = toml::from_str("[video]\nfilter = \"sharp\"\n").unwrap();
        assert_eq!(partial.video.filter, Filter::Sharp);
        assert_eq!(partial.audio, AudioCfg::default());

        // The AI designer's backend; an old file without it keeps the API.
        let ai: Config = toml::from_str("[ai]\nbackend = \"claude-code\"\n").unwrap();
        assert_eq!((ai.ai.backend, ai.ai.mode), (AiBackend::ClaudeCode, AiMode::Normal));
        let ai: Config = toml::from_str("[ai]\nbackend = \"codex\"\n").unwrap();
        assert_eq!(ai.ai.backend, AiBackend::Codex);
        assert!(ai.ai.ask_files && ai.ai.ask_long_runs, "asking is the default");
        let ai: Config = toml::from_str("[ai]\nask_files = false\n").unwrap();
        assert!(!ai.ai.ask_files && ai.ai.ask_long_runs);
        let old: Config = toml::from_str("[ai]\nmodel = \"claude-opus-5-5\"\nnotice_ack = true\n").unwrap();
        assert_eq!(old.ai.backend, AiBackend::Api);
        // A file from before the step limit and compaction settings.
        assert_eq!((old.ai.max_steps, old.ai.compact_at_tokens), (60, 160_000));
        let mut odd: Config = toml::from_str("[ai]\nmax_steps = 0\ncompact_at_tokens = 0\n").unwrap();
        odd.sanitize();
        assert_eq!((odd.ai.max_steps, odd.ai.compact_at_tokens), (5, 0), "0 = the CLI's own compaction");
    }

    /// The speed modes: defaults, the mode kept in the file, and a file
    /// from before them (one model and effort) seeding the Normal mode.
    #[test]
    fn ai_modes_and_migration() {
        let d = AiCfg::default();
        assert_eq!(d.mode, AiMode::Normal);
        let want = [("claude-sonnet-5-5", "medium"), ("claude-opus-5-5", "medium"), ("claude-opus-5-5", "high")];
        for (m, (model, effort)) in AiMode::ALL.into_iter().zip(want) {
            assert_eq!(d.api_modes.get(m), &ModeChoice::new(model, effort));
        }
        assert_eq!(d.claude_code_modes.quick, ModeChoice::new("sonnet", "medium"));
        assert_eq!(d.claude_code_modes.deep, ModeChoice::new("opus", "high"));
        assert_eq!(d.codex_modes.normal, ModeChoice::new("", "medium"));

        // Saved and read back (no old keys written).
        let mut cfg = Config::default();
        cfg.ai.mode = AiMode::Quick;
        cfg.ai.claude_code_modes.deep = ModeChoice::new("fable", "xhigh");
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert!(text.contains("mode = \"quick\"") && text.contains("[ai.claude_code_modes.deep]"), "{text}");
        assert!(!text.contains("claude_code_model") && !text.contains("\neffort = \"high\"\nbudget"), "{text}");
        let mut back: Config = toml::from_str(&text).unwrap();
        back.sanitize();
        assert_eq!(back, cfg);
        assert_eq!(back.ai.current(), &ModeChoice::new("claude-sonnet-5-5", "medium"));

        // The user's file before the modes: Claude Code, model never chosen
        // (Opus), effort high, an API model. Normal takes them; Quick and
        // Deep keep their defaults; the mode is Normal.
        let old = "[ai]\nbackend = \"claude-code\"\nmodel = \"claude-opus-5-5\"\neffort = \"high\"\nbudget_usd = 50.0\n\
                   claude_code_model = \"\"\ncodex_model = \"\"\nmax_steps = 60\n";
        let mut old: Config = toml::from_str(old).unwrap();
        old.sanitize();
        assert_eq!(old.ai.mode, AiMode::Normal);
        assert_eq!(old.ai.current(), &ModeChoice::new("opus", "high"), "what they chose stays");
        assert_eq!(old.ai.api_modes.normal, ModeChoice::new("claude-opus-5-5", "high"));
        assert_eq!(old.ai.codex_modes.normal, ModeChoice::new("", "high"));
        assert_eq!(old.ai.claude_code_modes.quick, ModeChoice::new("sonnet", "medium"));
        assert_eq!(old.ai.budget_usd, 50.0);
        assert_eq!(old.ai.legacy_model, None, "read once");
        let again: Config = toml::from_str(&toml::to_string_pretty(&old).unwrap()).unwrap();
        assert_eq!(again.ai.claude_code_modes, old.ai.claude_code_modes);
        // Other old choices: a Sonnet, Claude Code's own default, a Codex model.
        let mut o: Config = toml::from_str("[ai]\nclaude_code_model = \"sonnet\"\ncodex_model = \"gpt-x\"\n").unwrap();
        o.sanitize();
        assert_eq!(o.ai.claude_code_modes.normal, ModeChoice::new("sonnet", "medium"));
        assert_eq!(o.ai.codex_modes.normal.model, "gpt-x");
        let mut o: Config = toml::from_str("[ai]\nclaude_code_model = \"default\"\n").unwrap();
        o.sanitize();
        assert_eq!(o.ai.claude_code_modes.normal.model, "", "no --model");
        // A hand-edited table without values: the API's are filled in.
        let mut o: Config = toml::from_str("[ai.api_modes.deep]\nmodel = \"\"\n").unwrap();
        o.sanitize();
        assert_eq!(o.ai.api_modes.deep, ModeChoice::new("claude-opus-5-5", "high"));
    }

    /// Tapes on the 128K models: Auto by default (also for a file from
    /// before the setting), the choice kept, and passed to the machine.
    #[test]
    fn tape_on_128k_setting() {
        let d = Config::default();
        assert_eq!(d.tape.on_128k, Tape128::Auto);
        assert_eq!(d.machine_options().tape_128_mode, zx::Tape128Mode::Auto);
        let old: Config = toml::from_str("[tape]\nfast_load = false\n").unwrap();
        assert_eq!((old.tape.on_128k, old.tape.fast_load), (Tape128::Auto, false));
        for (text, want, mode) in [
            ("usr0", Tape128::Usr0, zx::Tape128Mode::Usr0),
            ("basic48", Tape128::Basic48, zx::Tape128Mode::Basic48),
            ("basic128", Tape128::Basic128, zx::Tape128Mode::Basic128),
            ("auto", Tape128::Auto, zx::Tape128Mode::Auto),
        ] {
            let cfg: Config = toml::from_str(&format!("[tape]\non_128k = \"{text}\"\n")).unwrap();
            assert_eq!(cfg.tape.on_128k, want);
            assert_eq!(cfg.machine_options().tape_128_mode, mode);
            let again: Config = toml::from_str(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
            assert_eq!(again, cfg);
        }
    }

    /// Machine choice for tapes: auto, switching at 90 %, asking from 60 %
    /// by default (also for a file from before the setting); kept.
    #[test]
    fn switch_machine_setting() {
        let d = Config::default();
        assert_eq!((d.tape.switch_machine, d.tape.switch_at, d.tape.ask_from), (SwitchMachine::Auto, 90, 60));
        let old: Config = toml::from_str("[tape]\non_128k = \"usr0\"\n").unwrap();
        assert_eq!(old.tape.switch_machine, SwitchMachine::Auto);
        for (text, want) in [("auto", SwitchMachine::Auto), ("ask", SwitchMachine::Ask), ("never", SwitchMachine::Never)] {
            let cfg: Config =
                toml::from_str(&format!("[tape]\nswitch_machine = \"{text}\"\nswitch_at = 95\nask_from = 70\n")).unwrap();
            assert_eq!((cfg.tape.switch_machine, cfg.tape.switch_at, cfg.tape.ask_from), (want, 95, 70));
            let again: Config = toml::from_str(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
            assert_eq!(again, cfg);
        }
    }

    /// The Library's folders: empty by default; a config from before them,
    /// and one with keys this version does not know, still load; kept.
    #[test]
    fn library_folders_setting() {
        assert!(Config::default().library.folders.is_empty());
        let old: Config = toml::from_str(
            "[library]\noffline = true\nthumbnails = false\n[[library.recent]]\nid = \"0026600\"\ntitle = \"Horace\"\n",
        )
        .unwrap();
        assert!(old.library.offline && !old.library.thumbnails);
        assert!(old.library.folders.is_empty());
        assert_eq!(old.library.recent[0].title, "Horace");
        let unknown: Config =
            toml::from_str("[library]\nfolders = [\"/games\"]\nsource = \"zxdb\"\nfuture_key = 3\n[future]\nx = 1\n")
                .unwrap();
        assert_eq!(unknown.library.folders, [PathBuf::from("/games")]);
        let mut cfg = unknown.clone();
        assert!(cfg.library.add_folder("/more".into()));
        assert!(!cfg.library.add_folder("/games".into()));
        let again: Config = toml::from_str(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(again.library.folders, [PathBuf::from("/games"), PathBuf::from("/more")]);
        cfg.library.remove_folder(Path::new("/games"));
        assert_eq!(cfg.library.folders, [PathBuf::from("/more")]);
    }

    #[test]
    fn border_crops_fit() {
        for b in Border::ALL {
            let [x, y, w, h] = b.crop();
            assert!(x + w <= zx::SCREEN_WIDTH as u32 && y + h <= zx::SCREEN_HEIGHT as u32);
        }
    }
}
