//! Command line.

use std::path::{Path, PathBuf};

use clap::Parser;

use crate::config::{Aspect, Border, Config, Filter, PresentMode, Tape128};

const MODEL_IDS: [&str; 8] = ["16k", "48k", "128k", "plus2", "plus2a", "plus3", "pentagon", "tc2048"];

#[derive(Parser, Debug, Default)]
#[command(
    name = "ferrite",
    version,
    about = "Ferrite Studio — ZX Spectrum emulator and game development studio for BASIC, C and Z80 assembly",
    after_long_help = "Examples:
  ferrite --model 48k game.tap
  ferrite games/showcase
  ferrite --headless --frames 150 --screenshot screen.png game.tap
  ferrite --study game.tap --study-out my-study"
)]
pub struct Cli {
    /// Open Spectrum media or a game project (its folder or ferrite-game.toml).
    ///
    /// Load tapes (TAP, TZX, PZX, CSW, WAV), snapshots (SNA, Z80, SZX, SLT), disks
    /// (DSK, TRD, SCL, FDI, UDI), recordings (RZX, FZR), screens (SCR), ROMs or POKE files.
    /// ZIP archives containing supported Spectrum media can also be opened.
    /// MDR cartridges require Interface 1. IMG, MMC, HDF and VHD card images require DivMMC.
    #[arg(value_name = "FILE")]
    pub files: Vec<PathBuf>,

    /// Machine model.
    #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(MODEL_IDS))]
    pub model: Option<String>,

    /// How tapes start on the 128K models (128K, +2, +2A, +3, Pentagon).
    #[arg(long = "tape-128k", value_enum, value_name = "MODE")]
    pub tape_128k: Option<Tape128>,

    /// Start in fullscreen.
    #[arg(long)]
    pub fullscreen: bool,

    /// Display filter.
    #[arg(long, value_enum)]
    pub filter: Option<Filter>,

    /// Picture look: a TV or monitor preset (the Video menu's Look). Applied
    /// before --filter, --border and the other display options.
    #[arg(long, value_name = "NAME", value_parser = clap::builder::PossibleValuesParser::new(crate::video::presets::IDS))]
    pub look: Option<String>,

    /// Set the initial window magnification (1 to 8).
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=8))]
    pub scale: Option<u32>,

    /// Integer scaling (whole multiples of the Spectrum pixel only).
    #[arg(long, overrides_with = "no_integer_scaling")]
    pub integer_scaling: bool,
    /// Allow the picture to scale by fractional amounts.
    #[arg(long)]
    pub no_integer_scaling: bool,

    /// How much border to show.
    #[arg(long, value_enum)]
    pub border: Option<Border>,

    /// Pixel aspect ratio.
    #[arg(long, value_enum)]
    pub aspect: Option<Aspect>,

    /// Swapchain present mode (fifo = vsync).
    #[arg(long, value_enum)]
    pub present_mode: Option<PresentMode>,

    /// Run without sound (timer pacing).
    #[arg(long)]
    pub no_audio: bool,

    /// Choose a Vulkan GPU by name substring or by index from --list-gpus.
    #[arg(long, value_name = "NAME_OR_INDEX")]
    pub gpu: Option<String>,

    /// Host a netplay game on this UDP port (default 7777).
    #[arg(long, value_name = "PORT", num_args = 0..=1, default_missing_value = "7777")]
    pub host: Option<u16>,

    /// Join a netplay game at HOST[:PORT].
    #[arg(long, value_name = "HOST[:PORT]")]
    pub join: Option<String>,

    /// List the Vulkan devices and exit.
    #[arg(long)]
    pub list_gpus: bool,

    /// Convert the first tape or game project to a mono WAV for a Spectrum EAR socket.
    /// A project is built before export. Exit codes are 0 for success and 2 for an error.
    #[arg(long, value_name = "WAV")]
    pub to_wav: Option<PathBuf>,

    /// With --to-wav: the sample rate in Hz (44100 or 48000).
    #[arg(long, value_name = "HZ", requires = "to_wav", default_value_t = 44100, value_parser = parse_wav_rate)]
    pub wav_rate: u32,

    /// With --to-wav: bits per sample (8 or 16).
    #[arg(long, value_name = "BITS", requires = "to_wav", default_value_t = 16, value_parser = parse_wav_bits)]
    pub wav_bits: u16,

    /// Build and check a game release in DIR/release/<date>.
    ///
    /// Creates tape images, audio and disks for the +3 and TR-DOS. The release settings
    /// or --release-outputs select the extras. Exit codes are 0 if all checks pass,
    /// 1 if a check fails and 2 for a build or output error.
    #[arg(long, value_name = "DIR")]
    pub release: Option<PathBuf>,

    /// Choose optional release outputs as a comma-separated list of web, play, divmmc and inlay.
    /// Use play for a playable web page or none to omit the extras.
    #[arg(long, value_name = "LIST", requires = "release")]
    pub release_outputs: Option<String>,

    /// List removable drives. With --release DIR and a mount path, preview the tape files to copy.
    ///
    /// The target must be a mounted FAT32 USB stick. The preview exits with code 3.
    /// Add --yes to copy the TAP and TZX files to its top level using 8.3 filenames.
    #[arg(long, value_name = "MOUNT", num_args = 0..=1, default_missing_value = "-")]
    pub usb: Option<PathBuf>,

    /// Confirm copying the release’s tape files to the specified USB stick.
    #[arg(long, requires = "usb")]
    pub yes: bool,

    /// Identify the likely Spectrum model and hardware for each input file, with confidence and evidence.
    /// Exit codes are 0 if every file was assessed and 2 on error.
    #[arg(long)]
    pub detect: bool,

    /// With --detect: JSON, an array with one object per file.
    #[arg(long, requires = "detect")]
    pub json: bool,

    /// Add this Ferrite executable and its icon to your Linux applications menu, then exit.
    #[cfg(target_os = "linux")]
    #[arg(long)]
    pub install_desktop: bool,

    /// Execute a Warp loop and a native Sinclair BASIC program without opening a window.
    #[cfg(feature = "llvm")]
    #[arg(long, help_heading = "Testing")]
    pub test_llvm: bool,

    /// Run a game project's Z80 unit tests (DIR/tests/*.toml) without a
    /// window, print the results and exit: 0 all passed, 1 a test failed,
    /// 2 the project did not build or could not be read.
    #[arg(long, value_name = "DIR", help_heading = "Testing")]
    pub test_project: Option<PathBuf>,

    /// With --test-project: only tests whose name or routine contains TEXT.
    #[arg(long, value_name = "TEXT", requires = "test_project", help_heading = "Testing")]
    pub test_filter: Option<String>,

    /// With --test-project: write the PNG snapshots that are missing or
    /// differ instead of failing.
    #[arg(long, requires = "test_project", help_heading = "Testing")]
    pub update_snapshots: bool,

    /// Report the T-states measured by the project tests and compare them with each routine’s declared cost.
    #[arg(long, requires = "test_project", help_heading = "Testing")]
    pub measure: bool,

    /// With --measure, update missing or inaccurate ;@ cost annotations in the assembly source.
    #[arg(long, requires = "measure", help_heading = "Testing")]
    pub write_costs: bool,

    /// Play a project, tape or snapshot with automated players and write a report and replays.
    ///
    /// Runs each selected machine for the requested number of trials. Exit codes are
    /// 0 for no error findings, 1 for error findings and 2 if the playtest could not run.
    #[arg(long, value_name = "PATH", help_heading = "Playtesting")]
    pub playtest: Option<PathBuf>,

    /// Profile a Ferrite session (.fzr) or an RZX recording and print the game loop, slowest updates and routine timings.
    #[arg(long, value_name = "FILE", help_heading = "Performance")]
    pub perf_replay: Option<PathBuf>,

    /// Analyse a tape or snapshot locally and write a labelled Z80 listing.
    ///
    /// Supply a recorded session with --session, or let an automated player start on
    /// the 48K. The study reports hot loops, candidate POKEs and whether the listing
    /// reassembles to the original bytes. Exit codes are 0 for a byte-for-byte match,
    /// 1 for a mismatch and 2 if the study could not run.
    #[arg(long, value_name = "FILE", help_heading = "Studying")]
    pub study: Option<PathBuf>,

    /// Use a recorded Ferrite session (.fzr) as the input trace for --study.
    #[arg(long, value_name = "FILE", requires = "study", help_heading = "Studying")]
    pub session: Option<PathBuf>,

    /// Write study results here. By default each game has a folder under studies in Ferrite’s data directory.
    #[arg(long, value_name = "DIR", requires = "study", help_heading = "Studying")]
    pub study_out: Option<PathBuf>,

    /// Seconds of automated play for --study when no session is supplied.
    #[arg(long, value_name = "S", default_value_t = 150.0, requires = "study", help_heading = "Studying")]
    pub study_seconds: f64,

    /// Choose the automated study player (random, joystick, explorer or kit).
    #[arg(long, value_name = "POLICY", default_value = "joystick", requires = "study", help_heading = "Studying")]
    pub study_policy: String,

    /// Set the random seed for reproducible automated study sessions.
    #[arg(long, value_name = "N", default_value_t = 1, requires = "study", help_heading = "Studying")]
    pub study_seed: u64,

    /// Write report.md and the available performance charts to this directory for --perf-replay.
    #[arg(long, value_name = "DIR", requires = "perf_replay", help_heading = "Performance")]
    pub perf_report: Option<PathBuf>,

    /// Playtest runs per machine (minimum 1).
    #[arg(long, value_name = "N", default_value_t = 20, requires = "playtest", help_heading = "Playtesting")]
    pub runs: usize,

    /// Emulated minutes per playtest run (minimum 0.05).
    #[arg(long, value_name = "M", default_value_t = 2.0, requires = "playtest", help_heading = "Playtesting")]
    pub minutes: f64,

    /// Write playtest results here. Defaults to build/playtest inside a project,
    /// or <filename-stem>-playtest in the current directory for a tape or snapshot.
    #[arg(long, value_name = "DIR", requires = "playtest", help_heading = "Playtesting")]
    pub out: Option<PathBuf>,

    /// Select playtest machines by comma-separated --model IDs. Defaults to the project’s models or 48k for a media file.
    #[arg(long, value_name = "LIST", requires = "playtest", help_heading = "Playtesting")]
    pub machines: Option<String>,

    /// With --playtest: input policies taken in turn, comma-separated
    /// (random, joystick, explorer, kit; default: all that suit the game).
    #[arg(long, value_name = "LIST", requires = "playtest", help_heading = "Playtesting")]
    pub policies: Option<String>,

    /// With --playtest: the session's seed (the same seed plays the same
    /// runs).
    #[arg(long, value_name = "N", default_value_t = 1, requires = "playtest", help_heading = "Playtesting")]
    pub seed: u64,

    /// Number of playtest worker threads (1 to 64).
    #[arg(long, value_name = "N", default_value_t = 4, requires = "playtest", help_heading = "Playtesting")]
    pub threads: usize,

    /// Start a Debug Adapter Protocol server on standard input and output for an editor.
    /// Debug a project, tape or snapshot at source level. The server exits on disconnect or end of input.
    #[arg(long)]
    pub dap: bool,

    /// Use this config file instead of the platform default.
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Enable the Khronos validation layer (default in debug builds when installed).
    #[arg(long)]
    pub validation: bool,

    // ---- automated testing ----
    /// Test mode: emulate N frames, then exit (see --screenshot).
    #[arg(long, value_name = "N", help_heading = "Testing")]
    pub frames: Option<u64>,

    /// With --frames, save the Spectrum framebuffer to PNG and the rendered view to <stem>-gpu.png.
    #[arg(long, value_name = "PNG", requires = "frames", help_heading = "Testing")]
    pub screenshot: Option<PathBuf>,

    /// Render off-screen. Supply --frames N or --script FILE.
    #[arg(long, help_heading = "Testing")]
    pub headless: bool,

    /// Set the off-screen image size in pixels. Defaults to the initial window size.
    #[arg(long, value_name = "WxH", value_parser = parse_size, help_heading = "Testing")]
    pub size: Option<(u32, u32)>,

    /// Smoke test: quit after N emulated frames with a visible window.
    #[arg(long, value_name = "N", help_heading = "Testing")]
    pub exit_after: Option<u64>,

    /// Show a fixed test pattern instead of the Spectrum's picture (colour
    /// bars, one-pixel checkerboard and lines) for exact read-back checks.
    #[arg(long, help_heading = "Testing")]
    pub test_pattern: bool,

    /// Select an off-screen display test pattern. Animated patterns advance once per emulated frame.
    #[arg(long, value_name = "NAME", help_heading = "Testing",
          value_parser = clap::builder::PossibleValuesParser::new(crate::video::patterns::NAMES.map(|(name, _)| name)))]
    pub pattern: Option<String>,

    /// Open the debugger, memory, assembler and sound windows (visual tests).
    #[arg(long, hide = true, help_heading = "Testing")]
    pub open_tools: bool,

    /// Open a tool window at start (visual tests): library, studio.
    #[arg(long, hide = true, value_name = "WINDOW")]
    pub open_window: Vec<String>,

    /// Run a UI script with --headless. The script can drive menus, press keys, take screenshots
    /// and check results. The run ends with the script or the frame limit. A failed check exits with code 1.
    #[arg(long, value_name = "FILE", help_heading = "Testing")]
    pub script: Option<PathBuf>,

    /// Save screenshots taken by a UI script in this directory (default is the current directory).
    #[arg(long, value_name = "DIR", help_heading = "Testing")]
    pub script_out: Option<PathBuf>,

    /// Start in play or studio mode. By default Ferrite uses the saved layout.
    #[arg(long, value_name = "MODE", value_parser = ["play", "studio"])]
    pub ui_mode: Option<String>,

    /// Set the scale of the off-screen Studio UI in pixels per point (0.5 to 4.0).
    #[arg(long, value_name = "FACTOR", help_heading = "Testing")]
    pub ui_scale: Option<f32>,

    /// Load a picture into the graphics studio at start: PATH (converter),
    /// sprites=PATH, tiles=PATH or font=PATH. Repeatable; the last one's
    /// tab is shown.
    #[arg(long, hide = true, value_name = "[TAB=]PICTURE")]
    pub studio_image: Vec<String>,

    /// The AI designer's API base URL (tests: a local mock).
    #[cfg(feature = "ai")]
    #[arg(long, hide = true, value_name = "URL")]
    pub ai_base_url: Option<String>,

    /// Send this message to the AI designer at start (only with a
    /// 127.0.0.1 --ai-base-url).
    #[cfg(feature = "ai")]
    #[arg(long, hide = true, value_name = "TEXT")]
    pub ai_test_send: Option<String>,

    /// The game library's cache directory (default: the platform cache).
    #[cfg(feature = "library")]
    #[arg(long, hide = true, value_name = "DIR")]
    pub library_cache: Option<PathBuf>,

    /// Search the game library for QUERY (or "id:N" for an entry) and play the first downloadable
    /// hit (network test of the library path).
    #[cfg(feature = "library")]
    #[arg(long, hide = true, value_name = "QUERY")]
    pub test_library: Option<String>,

    /// Do what Help > Play Glimmerwood does at start: power on the 128K and
    /// load the built-in demo game (fast loading, auto-play, full speed
    /// while loading). With --headless the summary line reports the title.
    #[arg(long, hide = true)]
    pub play_glimmerwood: bool,

    /// Include Studio menus and panels when rendering a test run.
    #[arg(long, help_heading = "Testing")]
    pub test_ui: bool,

    /// Pace by the display (one frame per K vertical blanks) whatever its
    /// refresh rate (tests the display-sync path on non-50 Hz displays).
    #[arg(long, value_name = "K", hide = true, value_parser = clap::value_parser!(u32).range(1..=8))]
    pub force_display_sync: Option<u32>,

    /// Resize the window during --exit-after runs (exercises swapchain recreation).
    #[arg(long, help_heading = "Testing")]
    pub resize_test: bool,
}

/// A game project on the command line: a folder holding a
/// `ferrite-game.toml`, or such a manifest itself.
pub fn project_path(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        let m = path.join(crate::project::MANIFEST);
        return m.is_file().then_some(m);
    }
    let manifest = path.file_name().is_some_and(|n| n == crate::project::MANIFEST)
        || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml"));
    (manifest && path.is_file()).then(|| path.to_path_buf())
}

/// The command line's files: the game project to open (the first one
/// given) and the files to load.
pub fn split_files(files: &[PathBuf]) -> (Option<PathBuf>, Vec<PathBuf>) {
    let mut project = None;
    let mut rest = Vec::new();
    for f in files {
        match project_path(f) {
            Some(m) if project.is_none() => project = Some(m),
            Some(_) => log::warn!("{}: only one game project at a time", f.display()),
            None => rest.push(f.clone()),
        }
    }
    (project, rest)
}

fn parse_wav_rate(s: &str) -> Result<u32, String> {
    match s.trim().parse::<u32>() {
        Ok(r) if crate::tape_export::RATES.contains(&r) => Ok(r),
        _ => Err("44100 or 48000".into()),
    }
}

fn parse_wav_bits(s: &str) -> Result<u16, String> {
    match s.trim().parse::<u16>() {
        Ok(b) if crate::tape_export::BITS.contains(&b) => Ok(b),
        _ => Err("8 or 16".into()),
    }
}

fn parse_size(s: &str) -> Result<(u32, u32), String> {
    let (w, h) = s.split_once(['x', 'X']).ok_or("expected WIDTHxHEIGHT")?;
    let w: u32 = w.trim().parse().map_err(|_| "bad width")?;
    let h: u32 = h.trim().parse().map_err(|_| "bad height")?;
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err("size out of range".into());
    }
    Ok((w, h))
}

impl Cli {
    /// True for runs started by scripts; they never write the user's config.
    pub fn is_test_run(&self) -> bool {
        self.frames.is_some() || self.exit_after.is_some()
    }

    /// Apply command-line overrides to `cfg` (session only; see `Overrides`).
    pub fn apply(&self, cfg: &mut Config) -> Overrides {
        let before = cfg.clone();
        if let Some(m) = &self.model {
            cfg.machine.model = m.clone();
        }
        if let Some(t) = self.tape_128k {
            cfg.tape.on_128k = t;
        }
        if self.fullscreen {
            cfg.video.fullscreen = true;
        }
        if let Some(p) = self.look.as_deref().and_then(crate::video::presets::find) {
            p.apply(&mut cfg.video);
        }
        if let Some(f) = self.filter {
            cfg.video.filter = f;
        }
        if let Some(s) = self.scale {
            cfg.video.window_scale = s;
        }
        if self.integer_scaling {
            cfg.video.integer_scaling = true;
        }
        if self.no_integer_scaling {
            cfg.video.integer_scaling = false;
        }
        if let Some(b) = self.border {
            cfg.video.border = b;
        }
        if let Some(a) = self.aspect {
            cfg.video.aspect = a;
        }
        if let Some(p) = self.present_mode {
            cfg.video.present_mode = p;
        }
        if let Some(g) = &self.gpu {
            cfg.video.gpu = g.clone();
        }
        if self.no_audio {
            cfg.audio.enabled = false;
        }
        Overrides { before, after: cfg.clone() }
    }
}

/// Remembers what the command line changed so that saving the config keeps
/// the user's own settings: a field still holding its command-line value is
/// written back with the value it had in the file.
pub struct Overrides {
    before: Config,
    after: Config,
}

impl Overrides {
    pub fn restore_for_save(&self, cfg: &Config) -> Config {
        let mut out = cfg.clone();
        macro_rules! keep {
            ($($f:ident).+) => {
                if out.$($f).+ == self.after.$($f).+ {
                    out.$($f).+ = self.before.$($f).+.clone();
                }
            };
        }
        keep!(machine.model);
        keep!(tape.on_128k);
        keep!(video.fullscreen);
        keep!(video.filter);
        keep!(video.window_scale);
        keep!(video.integer_scaling);
        keep!(video.border);
        keep!(video.aspect);
        keep!(video.present_mode);
        keep!(video.gpu);
        keep!(video.crt);
        keep!(video.pal);
        keep!(video.signal);
        keep!(video.motion);
        keep!(video.preset);
        keep!(audio.enabled);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn published_help_describes_every_public_option() {
        let mut command = Cli::command();
        for arg in command.get_arguments().filter(|arg| !arg.is_hide_set()) {
            assert!(arg.get_help().is_some(), "missing help for {}", arg.get_id());
        }
        let help = command.render_long_help().to_string();
        for internal_path in ["docs/studio/", "crates/", "src/script.rs"] {
            assert!(!help.contains(internal_path), "source-tree path in help: {internal_path}");
        }
        for (name, _) in crate::video::patterns::NAMES {
            assert!(help.split(|c: char| !c.is_alphanumeric()).any(|word| word == name), "missing pattern: {name}");
        }
    }

    /// --tape-128k sets the tape mode for the session only: saving keeps
    /// the user's own setting.
    #[test]
    fn tape_128k_is_a_session_override() {
        let cli = Cli::try_parse_from(["ferrite", "--tape-128k", "usr0", "--model", "128k"]).unwrap();
        let mut cfg = Config::default();
        assert_eq!(cfg.tape.on_128k, Tape128::Auto);
        let o = cli.apply(&mut cfg);
        assert_eq!(cfg.tape.on_128k, Tape128::Usr0);
        assert_eq!(cfg.machine_options().tape_128_mode, zx::Tape128Mode::Usr0);
        assert_eq!(o.restore_for_save(&cfg).tape.on_128k, Tape128::Auto);
        for (arg, want) in [("auto", Tape128::Auto), ("basic128", Tape128::Basic128), ("basic48", Tape128::Basic48)] {
            let cli = Cli::try_parse_from(["ferrite", "--tape-128k", arg]).unwrap();
            assert_eq!(cli.tape_128k, Some(want));
        }
        assert!(Cli::try_parse_from(["ferrite", "--tape-128k", "48"]).is_err());
    }
}
