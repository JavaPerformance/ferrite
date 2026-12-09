//! Command line.

use std::path::{Path, PathBuf};

use clap::Parser;

use crate::config::{Aspect, Border, Config, Filter, PresentMode, Tape128};

const MODEL_IDS: [&str; 8] = ["16k", "48k", "128k", "plus2", "plus2a", "plus3", "pentagon", "tc2048"];

#[derive(Parser, Debug, Default)]
#[command(name = "ferrite", version, about = "Ferrite: a ZX Spectrum emulator", long_about = None)]
pub struct Cli {
    /// Snapshots, tapes or screens to load (SZX, Z80, SLT, SNA, TAP, TZX, CSW, PZX, WAV, SCR),
    /// or a game project to open in the studio (its folder or ferrite-game.toml).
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

    /// Initial window scale (times the full-border 352x296 frame).
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=8))]
    pub scale: Option<u32>,

    /// Integer scaling (whole multiples of the Spectrum pixel only).
    #[arg(long, overrides_with = "no_integer_scaling")]
    pub integer_scaling: bool,
    #[arg(long, hide = true)]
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

    /// GPU to use: a name substring or an index from --list-gpus.
    #[arg(long, value_name = "NAME")]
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

    /// Write the tape FILE (TAP, TZX, PZX, CSW), or the tape of the game
    /// project FILE (built), as audio to play into a real Spectrum's EAR
    /// socket, and exit: 0 written, 2 failed.
    #[arg(long, value_name = "WAV")]
    pub to_wav: Option<PathBuf>,

    /// With --to-wav: the sample rate in Hz (44100 or 48000).
    #[arg(long, value_name = "HZ", requires = "to_wav", default_value_t = 44100, value_parser = parse_wav_rate)]
    pub wav_rate: u32,

    /// With --to-wav: bits per sample (8 or 16).
    #[arg(long, value_name = "BITS", requires = "to_wav", default_value_t = 16, value_parser = parse_wav_bits)]
    pub wav_bits: u16,

    /// Release the game project DIR (U2, the Project tab's Release button):
    /// its TAP, turbo TZX, WAV and +3 and TR-DOS disks, each loaded in the
    /// emulator to check that the game starts, and (as the settings'
    /// [release] or --release-outputs say) a web page, a DivMMC folder and
    /// a cassette inlay, in DIR/release/<date> with a README. Exit: 0 released and every check passed, 1 a check
    /// failed, 2 it did not build or could not be written.
    #[arg(long, value_name = "DIR")]
    pub release: Option<PathBuf>,

    /// With --release: the optional outputs to make, instead of the
    /// settings' (a list of web, play, divmmc, inlay; or none; play: the
    /// web page plays the game, with the web port built).
    #[arg(long, value_name = "LIST", requires = "release")]
    pub release_outputs: Option<String>,

    /// List the removable drives (for The Spectrum's USB stick) and exit;
    /// with --release DIR, copy the release's .tap and .tzx to the FAT32
    /// USB stick mounted at MOUNT (8.3 names, at its top level). Nothing is
    /// written without --yes (exit 3: it only says what it would write).
    #[arg(long, value_name = "MOUNT", num_args = 0..=1, default_missing_value = "-")]
    pub usb: Option<PathBuf>,

    /// With --usb MOUNT: yes, write the files to the stick.
    #[arg(long, requires = "usb")]
    pub yes: bool,

    /// Print the machine each FILE is best on, how sure (a calibrated
    /// probability) and the evidence, then exit: 0 all assessed, 2 a file
    /// could not be. Tapes get two short test runs (about 0.3 s of CPU);
    /// four threads at most. See crates/zx/MACHINE_CHOICE.md.
    #[arg(long)]
    pub detect: bool,

    /// With --detect: JSON, an array with one object per file.
    #[arg(long, requires = "detect")]
    pub json: bool,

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

    /// With --test-project: the T-states the tests measured per routine
    /// beside each routine's `;@ cost` (whether it holds).
    #[arg(long, requires = "test_project", help_heading = "Testing")]
    pub measure: bool,

    /// With --measure: write the measured cost into the `;@` lines of the
    /// routines whose cost is missing or does not hold.
    #[arg(long, requires = "measure", help_heading = "Testing")]
    pub write_costs: bool,

    /// Playtest a game without a window (docs/studio/S5.md): PATH is a
    /// project folder (built in memory, nothing written into it) or a
    /// tape or snapshot. Robot players play it --runs times per machine
    /// for --minutes each; findings, replays and report.html/report.md
    /// go to --out (default: the project's build/playtest). Exit code 0
    /// no errors found, 1 errors found, 2 it could not run.
    #[arg(long, value_name = "PATH", help_heading = "Playtesting")]
    pub playtest: Option<PathBuf>,

    /// Profile a recording (.fzr, Ferrite's session format, or .rzx)
    /// headless and print what the performance view shows: the game loop
    /// found, the summary, the worst updates and the routines. The same
    /// recording gives the same numbers.
    #[arg(long, value_name = "FILE", help_heading = "Performance")]
    pub perf_replay: Option<PathBuf>,

    /// Study a game you own (S7, docs/studio/S7.md), headless: a tape or
    /// snapshot, played from --session (a .fzr replay of your play) or,
    /// without one, by a robot player for --study-seconds. Writes the
    /// labelled listing (it reassembles byte-identical), the reassembly
    /// proof, the hot loops and the cheat finder's POKEs to --study-out
    /// (default: the data folder's studies/NAME). Local analysis only:
    /// you are responsible for owning what you study. Exit code 0 when
    /// the listing reassembles byte-identical, 1 when not, 2 on errors.
    #[arg(long, value_name = "TAPE", help_heading = "Studying")]
    pub study: Option<PathBuf>,

    /// With --study: the recorded session (.fzr).
    #[arg(long, value_name = "FILE", requires = "study", help_heading = "Studying")]
    pub session: Option<PathBuf>,

    /// With --study: the study's folder.
    #[arg(long, value_name = "DIR", requires = "study", help_heading = "Studying")]
    pub study_out: Option<PathBuf>,

    /// With --study and no --session: seconds the robot plays.
    #[arg(long, value_name = "S", default_value_t = 150.0, requires = "study", help_heading = "Studying")]
    pub study_seconds: f64,

    /// With --study and no --session: the robot's policy (random,
    /// joystick, explorer, kit) and seed.
    #[arg(long, value_name = "POLICY", default_value = "joystick", requires = "study", help_heading = "Studying")]
    pub study_policy: String,

    #[arg(long, value_name = "N", default_value_t = 1, requires = "study", help_heading = "Studying")]
    pub study_seed: u64,

    /// With --perf-replay: write the report (report.md and PNG charts) to
    /// this folder (a local file).
    #[arg(long, value_name = "DIR", requires = "perf_replay", help_heading = "Performance")]
    pub perf_report: Option<PathBuf>,

    /// With --playtest: runs per machine.
    #[arg(long, value_name = "N", default_value_t = 20, requires = "playtest", help_heading = "Playtesting")]
    pub runs: usize,

    /// With --playtest: minutes of play per run.
    #[arg(long, value_name = "M", default_value_t = 2.0, requires = "playtest", help_heading = "Playtesting")]
    pub minutes: f64,

    /// With --playtest: the folder for the report and replays.
    #[arg(long, value_name = "DIR", requires = "playtest", help_heading = "Playtesting")]
    pub out: Option<PathBuf>,

    /// With --playtest: machines, comma-separated (48k,128k; default: the
    /// project's models, else 48k).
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

    /// With --playtest: worker threads.
    #[arg(long, value_name = "N", default_value_t = 4, requires = "playtest", help_heading = "Playtesting")]
    pub threads: usize,

    /// Serve the Debug Adapter Protocol on stdin/stdout (U7.6,
    /// docs/studio/DAP.md): editors (VS Code, Neovim, Zed) launch a game
    /// project, tape or snapshot through it and debug it at source level.
    /// Exits on `disconnect` or when stdin closes.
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

    /// With --frames: write the emulator framebuffer to this PNG and the GPU
    /// read-back of the final rendered image to <stem>-gpu.png.
    #[arg(long, value_name = "PNG", requires = "frames", help_heading = "Testing")]
    pub screenshot: Option<PathBuf>,

    /// With --frames (or --script): render off-screen without a window.
    #[arg(long, help_heading = "Testing")]
    pub headless: bool,

    /// Output size WIDTHxHEIGHT for --headless (default: the initial window size).
    #[arg(long, value_name = "WxH", value_parser = parse_size, help_heading = "Testing")]
    pub size: Option<(u32, u32)>,

    /// Smoke test: quit after N emulated frames with a visible window.
    #[arg(long, value_name = "N", help_heading = "Testing")]
    pub exit_after: Option<u64>,

    /// Show a fixed test pattern instead of the Spectrum's picture (colour
    /// bars, one-pixel checkerboard and lines) for exact read-back checks.
    #[arg(long, help_heading = "Testing")]
    pub test_pattern: bool,

    /// With --headless: show a named test pattern instead of the Spectrum's
    /// picture: bars, dither, gigascreen, cycle3, sprite, scroll, flash or
    /// flat. The moving ones advance one step per emulated frame.
    #[arg(long, value_name = "NAME", help_heading = "Testing")]
    pub pattern: Option<String>,

    /// Open the debugger, memory, assembler and sound windows (visual tests).
    #[arg(long, hide = true, help_heading = "Testing")]
    pub open_tools: bool,

    /// Open a tool window at start (visual tests): library, studio.
    #[arg(long, hide = true, value_name = "WINDOW")]
    pub open_window: Vec<String>,

    /// With --headless: run a UI script (clicks, keys, menus, waits,
    /// screenshots, checks; see src/script.rs). The UI is shown; the run
    /// ends with the script (or --frames) and exits 1 if a check failed.
    #[arg(long, hide = true, value_name = "FILE")]
    pub script: Option<PathBuf>,

    /// Where a script's screenshots go (default: the current directory).
    #[arg(long, hide = true, value_name = "DIR")]
    pub script_out: Option<PathBuf>,

    /// Start in play or studio mode (tests; otherwise the saved mode).
    #[arg(long, hide = true, value_name = "MODE", value_parser = ["play", "studio"])]
    pub ui_mode: Option<String>,

    /// With --headless --test-ui: the UI scale (pixels per point), e.g. 1.2
    /// for a 120 % desktop.
    #[arg(long, hide = true, value_name = "F")]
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

    /// Show the menu bar and statistics overlay (exercises the egui renderer).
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
        for (arg, want) in [("auto", Tape128::Auto), ("basic128", Tape128::Basic128)] {
            let cli = Cli::try_parse_from(["ferrite", "--tape-128k", arg]).unwrap();
            assert_eq!(cli.tape_128k, Some(want));
        }
        assert!(Cli::try_parse_from(["ferrite", "--tape-128k", "48"]).is_err());
    }
}
