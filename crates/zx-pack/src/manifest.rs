//! The game manifest (`ferrite-game.toml`): a small TOML subset.
//!
//! ```toml
//! # Comments start with '#'.
//! name     = "bounce"          # tape program name (10 characters)
//! title    = "Bouncing Ball"   # TZX archive info
//! author   = "Ferrite"
//! year     = 2026
//! description = "Dodge the falling rocks."  # a line or two for the release's web page and inlay
//! model    = "48k"             # 48k | 128k
//! models   = ["48k", "128k"]   # the machines it runs on (TZX hardware block)
//! best     = "128k"            # the one it is best on (uses its features)
//! source   = "game.asm"        # assembled with z80-asm (INCBIN via the reader)
//! screen   = "loading.scr"     # optional 6912-byte loading screen
//! formats  = ["tap", "tzx"]    # and "wav": the .tzx as audio for EAR
//! wav_rate = 44100             # the .wav's sample rate (8000-192000)
//! wav_bits = 16                # 8 or 16
//! needs_48k = true             # the loader stops with a message on a 16K
//! turbo    = "3x"              # off | 2x | 3x | a factor like 2.5 (the .tzx)
//! stripes  = true              # border stripes while turbo loading
//! compress = true              # default for every block
//! border = 0                   # BORDER / PAPER / INK set by the loader
//! paper  = 0
//! ink    = 7
//! entry  = "start"             # label or address (default: END/ENT)
//! clear  = 24575               # optional CLEAR address
//! boot   = 0xF000              # optional address of the boot code
//! output = "bounce"            # base name of the files (default: name)
//! sources = ["logic.c", "fx.asm"]  # more files (compiled programs, zxc)
//!
//! kit = true                   # use the Game Kit (with any [kit] keys)
//!
//! [compile]                    # compiled languages (zxc); every key optional
//! opt = "debug"                # debug | balanced | speed | size
//! org = 0x8000                 # where compiled code goes
//! heap = 4768                  # bytes for malloc (0 = no heap)
//! checks = true                # checked heap: reports misuse
//! float = "own"                # Float arithmetic: "rom" calculator (default) or zxc's own
//! profile = "game.prof"        # profile-guided optimisation from a stored profile
//!
//! [kit]                      # the Game Kit (implies kit = true)
//! path = "kit"                 # where the Kit's .asm files are
//! modules = ["sprites", "sound"]  # modules wanted (+ what they use); default all
//! spr_slots = 12               # any `;@ config` of the Kit, by name
//!
//! [c]
//! signed_char = false
//!
//! [basic]                      # BASIC (zxbc's options of the same names)
//! array_base = 0               # first index of arrays (0 or 1)
//! string_base = 0              # first index of strings (0 or 1)
//! ignore_case = false
//! explicit = false             # every variable needs DIM
//! strict = false               # every declaration needs a type
//! fallback = "zxbc"            # zxbc | none: build with zxbc what zxc cannot yet
//! zxbc = "/path/to/zxbc"       # the zxbc to use for the fallback
//!
//! [hardware]                   # what the game uses besides the machine:
//! ay = true                    # the AY (the 128K's, or an interface on a 48K)
//! turbosound = true            # a second AY (TurboSound)
//! ulaplus = true               # the ULAplus palette
//! mouse = true                 # the Kempston mouse
//! beam_racing = true           # races the beam: needs 3.5 MHz (the studio
//!                              # warns at a turbo CPU speed)
//! joystick = ["kempston", "sinclair1"]  # kempston | cursor | sinclair1 |
//!                              # sinclair2 | fuller; the first is the one
//!                              # gamepads should act as
//!
//! [assets]                     # compiled from project sources on every build
//! title_music = "music/title.pt3"
//! ship = "gfx/ship.zxa"
//!
//! [[block]]                    # settings for one assembled chunk
//! at = "music"                 # a label or address inside it
//! name = "music"
//! compress = false
//!
//! [[block]]                    # or an extra binary file
//! file = "level1.bin"
//! addr = 0xC000
//!
//! [[block]]                    # a 128K bank block: a binary file loaded by
//! file = "bank1.bin"           # the boot code into RAM bank 1 (0-7, not
//! bank = 1                     # 2 or 5); skipped on a 48K. Stored as it is
//! addr = 0xC000                # (no compress); addr $C000-$FFFF, default
//!                              # $C000. An empty file is left out (a note).
//! ```
//!
//! Values: strings in double quotes (`\"`, `\\`, `\n`), integers (decimal,
//! `0x`/`$` hex, `0b` binary), decimals, `true`/`false`, and one-line arrays.
//! Unknown keys are errors (they are usually typos).

use crate::BuildError;
use crate::tape::{Machine, Target};
use crate::turbo::Turbo;

/// What a game uses besides the machine (`[hardware]`). The TZX hardware
/// block (0x33) lists the AY, the mouse and the joysticks (TZX 1.20 has no
/// entry for TurboSound or ULAplus: the release notes name those).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hardware {
    pub ay: bool,
    pub turbosound: bool,
    pub ulaplus: bool,
    pub mouse: bool,
    /// Code that counts T-states from the interrupt (beam racing): it only
    /// works at 3.5 MHz, so the studio warns when the CPU speed is turbo.
    /// (The Kit's `mc_` / `tg_` say so by themselves.) Not in the TZX.
    pub beam_racing: bool,
    /// The joysticks it reads; the first is the one gamepads act as.
    pub joystick: Vec<Joystick>,
    /// The section's line (0: none).
    pub line: usize,
}

/// A joystick interface a game reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joystick {
    Kempston,
    Cursor,
    Sinclair1,
    Sinclair2,
    Fuller,
}

impl Joystick {
    pub const ALL: [Joystick; 5] =
        [Joystick::Kempston, Joystick::Cursor, Joystick::Sinclair1, Joystick::Sinclair2, Joystick::Fuller];

    /// The manifest's name.
    pub fn id(self) -> &'static str {
        match self {
            Joystick::Kempston => "kempston",
            Joystick::Cursor => "cursor",
            Joystick::Sinclair1 => "sinclair1",
            Joystick::Sinclair2 => "sinclair2",
            Joystick::Fuller => "fuller",
        }
    }

    /// In words: "Kempston", "Sinclair 1 (keys 6-0)".
    pub fn name(self) -> &'static str {
        match self {
            Joystick::Kempston => "Kempston",
            Joystick::Cursor => "cursor (Protek, AGF)",
            Joystick::Sinclair1 => "Sinclair 1 (keys 6-0)",
            Joystick::Sinclair2 => "Sinclair 2 (keys 1-5)",
            Joystick::Fuller => "Fuller",
        }
    }

    pub fn from_id(id: &str) -> Option<Joystick> {
        Joystick::ALL.into_iter().find(|j| j.id().eq_ignore_ascii_case(id))
    }

    /// TZX hardware type 4 (joysticks): 0 Kempston, 1 cursor, 2 Sinclair 2
    /// (left, keys 1-5), 3 Sinclair 1 (right, keys 6-0), 4 Fuller.
    pub fn tzx_id(self) -> u8 {
        match self {
            Joystick::Kempston => 0,
            Joystick::Cursor => 1,
            Joystick::Sinclair2 => 2,
            Joystick::Sinclair1 => 3,
            Joystick::Fuller => 4,
        }
    }
}

impl Hardware {
    /// The TZX hardware block's entries (type, ID, info) besides the
    /// computers: the AY (sound 0, "uses"), the first joystick "uses" and
    /// the others "runs with", the Kempston mouse (mice 1, "uses").
    pub fn tzx_entries(&self) -> Vec<(u8, u8, u8)> {
        let mut v = Vec::new();
        if self.ay {
            v.push((3, 0, 1));
        }
        for (i, j) in self.joystick.iter().enumerate() {
            v.push((4, j.tzx_id(), if i == 0 { 1 } else { 0 }));
        }
        if self.mouse {
            v.push((5, 1, 1));
        }
        v
    }

    /// In words, for release notes: "AY sound", "Kempston joystick (also
    /// Sinclair 1 (keys 6-0))", "the Kempston mouse" (empty: nothing).
    pub fn describe(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.ay {
            v.push("AY sound".to_string());
        }
        if self.turbosound {
            v.push("TurboSound (a second AY: 6 voices)".to_string());
        }
        if self.ulaplus {
            v.push("the ULAplus palette".to_string());
        }
        if let Some((first, rest)) = self.joystick.split_first() {
            let also: Vec<&str> = rest.iter().map(|j| j.name()).collect();
            v.push(if also.is_empty() {
                format!("{} joystick", first.name())
            } else {
                format!("{} joystick (also {})", first.name(), also.join(", "))
            });
        }
        if self.mouse {
            v.push("the Kempston mouse".to_string());
        }
        v
    }
}

/// Output formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Tap,
    Tzx,
    /// The `.tzx` (standard speed, or turbo when `turbo` is set) rendered
    /// as audio (`zx_tape::Tape::to_wav`) to play into a real Spectrum.
    Wav,
}

impl Format {
    /// The output file's extension (`<output>.<extension>`).
    pub fn extension(self) -> &'static str {
        match self {
            Format::Tap => "tap",
            Format::Tzx => "tzx",
            Format::Wav => "wav",
        }
    }
}

/// Settings for one block: an assembled chunk (`at`) or a binary file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockSpec {
    /// A label or address inside the assembled chunk this applies to.
    pub at: Option<String>,
    /// A binary file to add as a block (needs `addr`).
    pub file: Option<String>,
    pub addr: Option<u16>,
    pub name: Option<String>,
    pub compress: Option<bool>,
    /// `bank = N`: a 128K bank block (a `file` block; `addr` $C000-$FFFF,
    /// $C000 by default; never compressed), loaded by the boot code into
    /// RAM bank N and skipped on a 48K. `None`: main memory.
    pub bank: Option<u8>,
    /// Manifest line, for errors.
    pub line: usize,
}

/// A parsed manifest. See the module documentation.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub name: String,
    pub title: Option<String>,
    pub author: Option<String>,
    pub year: Option<String>,
    /// `description`: a line or two about the game, for the release's web
    /// page and cassette inlay (not used by the build).
    pub description: Option<String>,
    pub model: Target,
    /// `models`: the machines the game runs on (16k, 48k, 128k, plus2,
    /// plus2a, plus3, pentagon, tc2048). Empty: from `model` (see
    /// [`Manifest::machines`]). With `models` or `best` the TZX hardware
    /// block lists them; without, it is written from `model` as before.
    pub models: Vec<Machine>,
    /// `best`: the machine it is best on ("uses its special features" in
    /// the TZX hardware block; emulators switch a 48K to it for the tape).
    pub best: Option<Machine>,
    pub source: String,
    pub screen: Option<String>,
    pub formats: Vec<Format>,
    /// `wav_rate`, `wav_bits`: how the `.wav` is rendered.
    pub wav: zx_tape::WavOptions,
    /// `needs_48k`: the BASIC loader stops with "This program needs 48K"
    /// on a 16K Spectrum instead of loading.
    pub needs_48k: bool,
    pub turbo: Option<Turbo>,
    pub compress: bool,
    pub border: Option<u8>,
    pub paper: Option<u8>,
    pub ink: Option<u8>,
    pub entry: Option<String>,
    pub clear: Option<u16>,
    pub boot: Option<u16>,
    pub output: Option<String>,
    pub blocks: Vec<BlockSpec>,
    /// (Game label, project-relative editable file), in placement order.
    pub assets: Vec<(String, String)>,
    /// `[controls]`: what each key does, in the order written
    /// (`left = "O"`, `fire = "SPACE or Kempston fire"`). Not used by the
    /// build; the emulator shows it to the player.
    pub controls: Vec<(String, String)>,
    /// `sources`: more source files (any language the driver knows).
    pub sources: Vec<String>,
    /// `[compile]` and `[c]`: settings for the compilers (zxc).
    pub compile: Compile,
    /// `kit = true` or a `[kit]` section: the Game Kit.
    pub kit: Option<KitSpec>,
    /// `[basic]`: the BASIC dialect's options.
    pub basic: Basic,
    /// `[hardware]`: what the game uses besides the machine.
    pub hardware: Hardware,
}

/// The `[basic]` section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Basic {
    pub array_base: u8,
    pub string_base: u8,
    pub ignore_case: bool,
    pub explicit: bool,
    pub strict: bool,
    /// `sinclair = true`: zxbc's --sinclair (bases 1, case-insensitive,
    /// POINT/ATTR/SCREEN$ built in) and the ROM's graphics exactly.
    pub sinclair: bool,
    /// `fallback = "zxbc"` (the default while zxc's BASIC grows: a program
    /// with features zxc does not compile yet is built by an installed
    /// zxbc, and every such build is reported and logged) or `"none"`.
    pub fallback: bool,
    /// `zxbc`: the zxbc program for the fallback (default: `$ZXBC`, then
    /// `zxbc` on the PATH).
    pub zxbc: Option<String>,
    /// Manifest line of `[basic]` (0 = none).
    pub line: usize,
}

impl Default for Basic {
    fn default() -> Basic {
        Basic { array_base: 0, string_base: 0, ignore_case: false, explicit: false, strict: false, sinclair: false, fallback: true, zxbc: None, line: 0 }
    }
}

/// The `[kit]` section.
#[derive(Clone, Debug, PartialEq)]
pub struct KitSpec {
    /// `path`: the directory with the Kit's `.asm` files (default `kit`).
    pub path: String,
    /// `modules`: the modules wanted; `None` = all of them.
    pub modules: Option<Vec<String>>,
    /// Configuration (`;@ config` names, any case): (name, value as an
    /// expression, manifest line). Checked against the Kit by the driver.
    pub config: Vec<(String, String, usize)>,
    /// Manifest line of `kit =` or `[kit]`.
    pub line: usize,
}

impl Default for KitSpec {
    fn default() -> KitSpec {
        KitSpec { path: "kit".into(), modules: None, config: Vec::new(), line: 0 }
    }
}

/// The `[compile]` and `[c]` sections.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compile {
    /// `opt`: debug | balanced | speed | size (default: balanced).
    pub opt: Option<String>,
    /// `org`: where compiled code goes (default: 0x8000 with a compiled
    /// main; after the asm with an asm main).
    pub org: Option<u16>,
    /// `[c] signed_char`.
    pub signed_char: bool,
    /// `heap`: bytes for the heap (`None`: the default, 4768).
    pub heap: Option<u16>,
    /// `checks`: checked heap and runtime (reports misuse).
    pub checks: bool,
    /// `float = "own"`: zxc's own Float arithmetic instead of the ROM
    /// calculator (`"rom"`, the default).
    pub own_float: bool,
    /// `profile = "FILE"`: profile-guided optimisation in release builds
    /// from a stored profile (`zxc run --profile-out`, the studio's
    /// profiler), relative to the project.
    pub profile: Option<String>,
    /// `banks = "auto"` (or a list of banks, `banks = [1, 3, 4, 6]`):
    /// 128K banking by the compiler (M8): functions that do not fit main
    /// memory go into RAM banks, loaded from the tape on a 128K. `None`:
    /// only what the program places itself (`__bank(n)`, `#pragma
    /// zxc_bank`).
    pub banks: Option<Vec<u8>>,
    /// `next`: the compilers' newer optimisations (M7.1, M9; `zxc
    /// --next`). `None`: the compiler's default, on since M9; `next =
    /// false` switches them off.
    pub next: Option<bool>,
    /// `compact`: "off" (the default), "cold" (rarely run functions) or
    /// "all": compact code (zxc's M11, shared subroutines for repeated
    /// instruction sequences).
    pub compact: Option<String>,
}

impl Manifest {
    /// Source languages named by the manifest, entry file first.
    pub fn source_languages(&self) -> Vec<&'static str> {
        let mut result = Vec::new();
        for source in std::iter::once(&self.source).chain(&self.sources) {
            let language = match source.rsplit_once('.').map_or("", |(_, ext)| ext).to_ascii_lowercase().as_str() {
                "c" => "C",
                "bas" => "BASIC",
                "h" | "bi" => continue, // headers are read through includes
                _ => "Z80 assembly",
            };
            if !result.contains(&language) { result.push(language); }
        }
        result
    }

    /// A manifest with defaults: `.tap` and `.tzx`, compression on, no
    /// turbo, 48K.
    pub fn new(name: &str, source: &str) -> Manifest {
        Manifest {
            name: name.to_string(),
            title: None,
            author: None,
            year: None,
            description: None,
            model: Target::Spectrum48k,
            models: Vec::new(),
            best: None,
            source: source.to_string(),
            screen: None,
            formats: vec![Format::Tap, Format::Tzx],
            wav: zx_tape::WavOptions::default(),
            needs_48k: false,
            turbo: None,
            compress: true,
            border: None,
            paper: None,
            ink: None,
            entry: None,
            clear: None,
            boot: None,
            output: None,
            blocks: Vec::new(),
            assets: Vec::new(),
            controls: Vec::new(),
            sources: Vec::new(),
            compile: Compile::default(),
            kit: None,
            basic: Basic::default(),
            hardware: Hardware::default(),
        }
    }

    /// Base name of the output files.
    pub fn output_name(&self) -> &str {
        self.output.as_deref().unwrap_or(&self.name)
    }

    /// The machines the game runs on: `models`, or from `model` (48k: the
    /// 48K and the 128K, as the hardware block of a `model`-only manifest
    /// says; 128k: the 128K), with `best` added.
    pub fn machines(&self) -> Vec<Machine> {
        let mut v = if !self.models.is_empty() {
            self.models.clone()
        } else if self.model == Target::Spectrum128k {
            vec![Machine::Spectrum128k]
        } else {
            vec![Machine::Spectrum48k, Machine::Spectrum128k]
        };
        if let Some(b) = self.best
            && !v.contains(&b)
        {
            v.push(b);
        }
        v
    }

    /// The 128K-family machine a 16K/48K should become for this game's
    /// tape: `best` when it is one; with no `best`, the first 128K-family
    /// machine (the plain 128K first) when [`Manifest::machines`] has
    /// nothing that is not one (a 128K-only game). `None`: it runs on the
    /// 48K (or is best there).
    pub fn better_on_128k(&self) -> Option<Machine> {
        match self.best {
            Some(b) if b.is_128k_family() => Some(b),
            Some(_) => None,
            None => {
                let ms = self.machines();
                if ms.iter().all(|m| m.is_128k_family()) {
                    Machine::FAMILY_128.into_iter().find(|m| ms.contains(m))
                } else {
                    None
                }
            }
        }
    }

    /// The game project whose own tape `path` is: a ferrite-game.toml
    /// beside the file, or one up from a `build/` directory, whose output
    /// name is the file's stem (glimmerwood.tap of games/showcase, and its
    /// build/glimmerwood.tap). For tools that choose a machine for a tape.
    pub fn of_tape(path: &std::path::Path) -> Option<Manifest> {
        let stem = path.file_stem()?.to_string_lossy();
        let dir = path.parent()?;
        let up = dir.file_name().filter(|n| *n == "build").and_then(|_| dir.parent());
        [Some(dir), up].into_iter().flatten().find_map(|d| {
            let text = std::fs::read_to_string(d.join(crate::include::MANIFEST)).ok()?;
            Manifest::parse(&text).ok().filter(|m| m.output_name() == stem)
        })
    }

    pub fn parse(text: &str) -> Result<Manifest, BuildError> {
        let mut m = Manifest::new("", "");
        let mut have_name = false;
        let mut have_source = false;
        let (mut model_line, mut models_line, mut best_line) = (0, 0, 0);
        let mut stripes: Option<bool> = None;
        let mut turbo_line = 0;
        let mut in_block = false;
        let mut in_controls = false;
        let mut in_compile = false;
        let mut in_c = false;
        let mut in_basic = false;
        let mut in_kit = false;
        let mut in_hardware = false;
        let mut in_assets = false;
        let mut kit_off = None;
        for (i, raw) in text.lines().enumerate() {
            let line_no = i + 1;
            let err = |message: String| BuildError::Manifest { line: line_no, message };
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                (in_block, in_controls, in_compile, in_c, in_kit, in_basic) = (false, false, false, false, false, false);
                in_hardware = false;
                in_assets = false;
                match line {
                    "[[block]]" => {
                        m.blocks.push(BlockSpec { line: line_no, ..Default::default() });
                        in_block = true;
                    }
                    "[assets]" => in_assets = true,
                    "[controls]" => in_controls = true,
                    "[compile]" => in_compile = true,
                    "[c]" => in_c = true,
                    "[basic]" => {
                        in_basic = true;
                        m.basic.line = line_no;
                    }
                    "[kit]" => {
                        in_kit = true;
                        m.kit.get_or_insert_with(|| KitSpec { line: line_no, ..Default::default() });
                    }
                    "[hardware]" => {
                        in_hardware = true;
                        m.hardware.line = line_no;
                    }
                    _ => {
                        return Err(err(format!(
                            "unknown section {line} (known: [[block]], [assets], [controls], [compile], [c], [basic], [kit], [hardware])"
                        )));
                    }
                }
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(err(format!("expected key = value, found '{line}'")));
            };
            let key = key.trim();
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return Err(err(format!("bad key '{key}'")));
            }
            let value = parse_value(value.trim()).map_err(err)?;
            if in_assets {
                let path = value.string().map_err(err)?;
                validate_asset(key, &path).map_err(err)?;
                if m.assets.iter().any(|(label, file)| label.eq_ignore_ascii_case(key) || file == &path) {
                    return Err(err(format!("duplicate asset label or file: {key} = {path}")));
                }
                m.assets.push((key.to_owned(), path));
                continue;
            }
            if in_controls {
                m.controls.push((key.to_string(), value.text().map_err(err)?));
                continue;
            }
            if in_compile {
                match key {
                    "opt" => {
                        let o = value.string().map_err(err)?.to_ascii_lowercase();
                        if !["debug", "balanced", "speed", "size"].contains(&o.as_str()) {
                            return Err(err(format!("opt must be debug, balanced, speed or size, not '{o}'")));
                        }
                        m.compile.opt = Some(o);
                    }
                    "org" => m.compile.org = Some(value.word().map_err(err)?),
                    "heap" => m.compile.heap = Some(value.word().map_err(err)?),
                    "checks" => m.compile.checks = value.bool().map_err(err)?,
                    "next" => m.compile.next = Some(value.bool().map_err(err)?),
                    "compact" => {
                        let c = value.string().map_err(err)?.to_ascii_lowercase();
                        if !["off", "cold", "all"].contains(&c.as_str()) {
                            return Err(err(format!("compact must be \"off\", \"cold\" or \"all\", not '{c}'")));
                        }
                        m.compile.compact = Some(c);
                    }
                    "float" => {
                        let f = value.string().map_err(err)?.to_ascii_lowercase();
                        m.compile.own_float = match f.as_str() {
                            "rom" => false,
                            "own" => true,
                            _ => return Err(err(format!("float must be \"rom\" (the ROM calculator) or \"own\" (zxc's own routines), not '{f}'"))),
                        };
                    }
                    "profile" => m.compile.profile = Some(value.string().map_err(err)?),
                    "banks" => {
                        m.compile.banks = match value {
                            Value::Array(items) => {
                                let mut v = Vec::new();
                                for it in items {
                                    match it {
                                        Value::Int(n @ (0 | 1 | 3 | 4 | 6 | 7)) => v.push(n as u8),
                                        it => return Err(err(format!("banks lists 128K RAM banks 0, 1, 3, 4, 6 or 7 (2 and 5 are main memory), not {it:?}"))),
                                    }
                                }
                                Some(v)
                            }
                            v => match v.string().map_err(err)?.to_ascii_lowercase().as_str() {
                                "auto" => Some(Vec::new()),
                                "off" => None,
                                o => return Err(err(format!("banks must be \"auto\", \"off\" or a list of banks ([1, 3, 4, 6]), not '{o}'"))),
                            },
                        };
                    }
                    "runtime" => {
                        return Err(err(format!("[compile] {key} is not supported yet")));
                    }
                    _ => return Err(err(format!("unknown [compile] key '{key}' (opt, org, heap, checks, float, profile, banks, next)"))),
                }
                continue;
            }
            if in_hardware {
                let h = &mut m.hardware;
                match key {
                    "ay" => h.ay = value.bool().map_err(err)?,
                    "turbosound" => h.turbosound = value.bool().map_err(err)?,
                    "ulaplus" => h.ulaplus = value.bool().map_err(err)?,
                    "mouse" => h.mouse = value.bool().map_err(err)?,
                    "beam_racing" => h.beam_racing = value.bool().map_err(err)?,
                    "joystick" => {
                        let items = match value {
                            Value::Array(items) => items,
                            v @ Value::Str(_) => vec![v],
                            v => return Err(err(format!("joystick must be a name or a list of names, not {v:?}"))),
                        };
                        h.joystick.clear();
                        for v in items {
                            let name = v.string().map_err(err)?;
                            let known: Vec<&str> = Joystick::ALL.iter().map(|j| j.id()).collect();
                            let j = Joystick::from_id(&name).ok_or_else(|| {
                                err(format!("unknown joystick '{name}' (known: {})", known.join(", ")))
                            })?;
                            if h.joystick.contains(&j) {
                                return Err(err(format!("joystick lists {} twice", j.id())));
                            }
                            h.joystick.push(j);
                        }
                    }
                    _ => {
                        return Err(err(format!(
                            "unknown [hardware] key '{key}' (ay, turbosound, ulaplus, mouse, beam_racing, joystick)"
                        )));
                    }
                }
                continue;
            }
            if in_c {
                match key {
                    "signed_char" => m.compile.signed_char = value.bool().map_err(err)?,
                    _ => return Err(err(format!("unknown [c] key '{key}' (signed_char)"))),
                }
                continue;
            }
            if in_basic {
                let base = |v: &Value| -> Result<u8, String> {
                    match v {
                        Value::Int(0) => Ok(0),
                        Value::Int(1) => Ok(1),
                        v => Err(format!("{key} must be 0 or 1, not {v:?}")),
                    }
                };
                match key {
                    "array_base" => m.basic.array_base = base(&value).map_err(err)?,
                    "string_base" => m.basic.string_base = base(&value).map_err(err)?,
                    "ignore_case" => m.basic.ignore_case = value.bool().map_err(err)?,
                    "explicit" => m.basic.explicit = value.bool().map_err(err)?,
                    "strict" => m.basic.strict = value.bool().map_err(err)?,
                    "sinclair" => m.basic.sinclair = value.bool().map_err(err)?,
                    "fallback" => {
                        m.basic.fallback = match value.string().map_err(err)?.to_ascii_lowercase().as_str() {
                            "zxbc" => true,
                            "none" | "off" => false,
                            o => return Err(err(format!("fallback must be \"zxbc\" or \"none\", not '{o}'"))),
                        }
                    }
                    "zxbc" => m.basic.zxbc = Some(value.string().map_err(err)?),
                    _ => {
                        return Err(err(format!(
                            "unknown [basic] key '{key}' (array_base, string_base, ignore_case, explicit, strict, fallback, zxbc)"
                        )));
                    }
                }
                continue;
            }
            if in_kit {
                let k = m.kit.as_mut().unwrap();
                match key {
                    "path" => k.path = value.string().map_err(err)?,
                    "modules" => {
                        let Value::Array(items) = value else { return Err(err("modules must be an array".into())) };
                        k.modules = Some(items.iter().map(|v| v.string()).collect::<Result<_, _>>().map_err(err)?);
                    }
                    _ => {
                        let v = match value {
                            Value::Int(n) => n.to_string(),
                            Value::Bool(b) => (b as u8).to_string(),
                            Value::Str(s) => s,
                            v => return Err(err(format!("[kit] {key}: expected a number or an expression in quotes, found {v:?}"))),
                        };
                        if k.config.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(key)) {
                            return Err(err(format!("[kit] {key} is set twice")));
                        }
                        k.config.push((key.to_string(), v, line_no));
                    }
                }
                continue;
            }
            if in_block {
                let b = m.blocks.last_mut().unwrap();
                match key {
                    "at" => b.at = Some(value.text().map_err(err)?),
                    "file" => b.file = Some(value.string().map_err(err)?),
                    "addr" => b.addr = Some(value.word().map_err(err)?),
                    "name" => b.name = Some(value.string().map_err(err)?),
                    "compress" => b.compress = Some(value.bool().map_err(err)?),
                    "bank" => {
                        let n = match value {
                            Value::Int(n) if (0..=7).contains(&n) => n as u8,
                            v => return Err(err(format!("bank must be a 128K RAM bank 0-7, not {v:?}"))),
                        };
                        if let Some(why) = crate::bankload::bad_bank(n) {
                            return Err(err(why));
                        }
                        b.bank = Some(n);
                    }
                    _ => return Err(err(format!("unknown block key '{key}' (at, file, addr, name, compress, bank)"))),
                }
                continue;
            }
            match key {
                "name" => {
                    m.name = value.string().map_err(err)?;
                    have_name = true;
                }
                "title" => m.title = Some(value.text().map_err(err)?),
                "author" => m.author = Some(value.text().map_err(err)?),
                "year" => m.year = Some(value.text().map_err(err)?),
                "description" => m.description = Some(value.text().map_err(err)?),
                "model" => {
                    model_line = line_no;
                    m.model = match value.text().map_err(err)?.to_ascii_lowercase().as_str() {
                        "48k" | "48" => Target::Spectrum48k,
                        "128k" | "128" => Target::Spectrum128k,
                        other => return Err(err(format!("model must be 48k or 128k, not '{other}'"))),
                    }
                }
                "models" => {
                    models_line = line_no;
                    let Value::Array(items) = value else {
                        return Err(err("models must be an array of machines, like [\"48k\", \"128k\"]".into()));
                    };
                    if items.is_empty() {
                        return Err(err("models is empty: list the machines the game runs on".into()));
                    }
                    m.models.clear();
                    for v in items {
                        let mm = machine(&v.text().map_err(err)?, "models").map_err(err)?;
                        if m.models.contains(&mm) {
                            return Err(err(format!("models lists {} twice", mm.id())));
                        }
                        m.models.push(mm);
                    }
                }
                "best" => {
                    best_line = line_no;
                    m.best = Some(machine(&value.text().map_err(err)?, "best").map_err(err)?);
                }
                "source" => {
                    m.source = value.string().map_err(err)?;
                    have_source = true;
                }
                "screen" => m.screen = Some(value.string().map_err(err)?),
                "formats" => {
                    let Value::Array(items) = value else { return Err(err("formats must be an array".into())) };
                    m.formats.clear();
                    for v in items {
                        m.formats.push(match v.string().map_err(err)?.to_ascii_lowercase().as_str() {
                            "tap" => Format::Tap,
                            "tzx" => Format::Tzx,
                            "wav" => Format::Wav,
                            other => return Err(err(format!("unknown format '{other}' (tap, tzx, wav)"))),
                        });
                    }
                }
                "turbo" => {
                    turbo_line = line_no;
                    m.turbo = match value {
                        Value::Bool(false) => None,
                        Value::Bool(true) => Some(Turbo::x3()),
                        Value::Int(n) => Some(Turbo::speed(n as f64)),
                        Value::Float(f) => Some(Turbo::speed(f)),
                        Value::Str(s) => match s.to_ascii_lowercase().trim_end_matches('x') {
                            "off" | "no" | "none" | "" => None,
                            f => Some(Turbo::speed(f.parse::<f64>().map_err(|_| err(format!("bad turbo '{s}'")))?)),
                        },
                        Value::Array(_) => return Err(err("bad turbo value".into())),
                    }
                }
                "wav_rate" => {
                    m.wav.rate = match value {
                        Value::Int(r) if (8_000..=192_000).contains(&r) => r as u32,
                        v => return Err(err(format!("wav_rate must be 8000-192000 (Hz), not {v:?}"))),
                    }
                }
                "wav_bits" => {
                    m.wav.bits = match value {
                        Value::Int(8) => 8,
                        Value::Int(16) => 16,
                        v => return Err(err(format!("wav_bits must be 8 or 16, not {v:?}"))),
                    }
                }
                "needs_48k" => m.needs_48k = value.bool().map_err(err)?,
                "stripes" => stripes = Some(value.bool().map_err(err)?),
                "compress" => m.compress = value.bool().map_err(err)?,
                "border" => m.border = Some(value.colour().map_err(err)?),
                "paper" => m.paper = Some(value.colour().map_err(err)?),
                "ink" => m.ink = Some(value.colour().map_err(err)?),
                "entry" => m.entry = Some(value.text().map_err(err)?),
                "clear" => m.clear = Some(value.word().map_err(err)?),
                "boot" => m.boot = Some(value.word().map_err(err)?),
                "output" => m.output = Some(value.string().map_err(err)?),
                "sources" => {
                    let Value::Array(items) = value else { return Err(err("sources must be an array".into())) };
                    m.sources = items.iter().map(|v| v.string()).collect::<Result<_, _>>().map_err(err)?;
                }
                "kit" => {
                    if value.bool().map_err(err)? {
                        m.kit.get_or_insert_with(|| KitSpec { line: line_no, ..Default::default() });
                    } else {
                        kit_off = Some(line_no);
                    }
                }
                _ => return Err(err(format!("unknown key '{key}'"))),
            }
        }
        if !have_name {
            return Err(BuildError::Manifest { line: 0, message: "missing 'name'".into() });
        }
        if let (Some(line), Some(_)) = (kit_off, &m.kit) {
            return Err(BuildError::Manifest { line, message: "kit = false, but there is a [kit] section".into() });
        }
        if !have_source {
            return Err(BuildError::Manifest { line: 0, message: "missing 'source'".into() });
        }
        if !m.models.is_empty() {
            let err = |message: String| Err(BuildError::Manifest { line: models_line, message });
            if let Some(b) = m.best
                && !m.models.contains(&b)
            {
                return Err(BuildError::Manifest {
                    line: best_line,
                    message: format!("best = \"{}\" is not one of the models: add it to models", b.id()),
                });
            }
            let by_model = if m.model == Target::Spectrum128k { "model = \"128k\"" } else { "model (48k by default)" };
            if m.model == Target::Spectrum128k && !m.models.iter().any(|x| x.is_128k_family()) {
                return err(format!("models lists no 128K machine, but {by_model} builds the game for the 128K"));
            }
            if m.model == Target::Spectrum48k && m.models.iter().all(|x| x.is_128k_family()) {
                let line = if model_line > 0 { format!(" (line {model_line})") } else { String::new() };
                return err(format!(
                    "models lists only 128K machines, but {by_model}{line} builds the game for the 48K: set model = \"128k\""
                ));
            }
        }
        if let (Some(t), Some(s)) = (m.turbo.as_mut(), stripes) {
            *t = t.with_stripes(s);
        }
        if let Some(t) = &m.turbo
            && let Err(e) = t.constants()
        {
            return Err(BuildError::Manifest { line: turbo_line, message: format!("turbo: {e}") });
        }
        // Bank blocks: binary files at $C000-$FFFF (default $C000), stored.
        for b in m.blocks.iter_mut().filter(|b| b.bank.is_some()) {
            let err = |message: String| Err(BuildError::Manifest { line: b.line, message });
            if b.at.is_some() {
                return err("a bank block is a binary file ('file'): assembled code ('at') is one flat 64K and cannot go into a bank".into());
            }
            if b.compress == Some(true) {
                return err("bank blocks are stored as they are (the boot code loads them straight into their bank): remove compress = true".into());
            }
            let addr = *b.addr.get_or_insert(0xC000);
            if addr < 0xC000 {
                return err(format!("a bank block's addr must be $C000-$FFFF (the bank is paged in there), not ${addr:04X}"));
            }
        }
        for b in &m.blocks {
            let err = |message: &str| Err(BuildError::Manifest { line: b.line, message: message.into() });
            match (&b.at, &b.file) {
                (Some(_), Some(_)) => return err("a block has either 'at' or 'file'"),
                (None, None) => return err("a block needs 'at' (an assembled chunk) or 'file'"),
                (None, Some(_)) if b.addr.is_none() => return err("a file block needs 'addr'"),
                _ => {}
            }
        }
        Ok(m)
    }
}

/// A machine named in `models` or `best`.
fn machine(name: &str, key: &str) -> Result<Machine, String> {
    Machine::from_id(name).ok_or_else(|| {
        let known: Vec<&str> = Machine::ALL.iter().map(|m| m.id()).collect();
        format!("unknown machine '{name}' in {key} (known: {})", known.join(", "))
    })
}

fn validate_asset(key: &str, path: &str) -> Result<(), String> {
    if !key.starts_with(|c: char| c.is_ascii_alphabetic()) || !key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
        return Err(format!("asset label '{key}' must start with a letter and contain letters, digits or underscores"));
    }
    if path.contains([':', '\\']) || path.split('/').any(|part| matches!(part, "" | "." | "..")) || path.chars().any(char::is_control) {
        return Err(format!("asset '{key}' needs a project-relative path using /"));
    }
    Ok(())
}

/// Edit one registration in a valid Ferrite manifest, preserving comments, other
/// entries, and Ferrite-specific numeric literals. Parse the result before saving.
pub fn edit_asset(text: &str, existing: Option<&str>, label: Option<&str>, path: &str) -> Result<String, String> {
    if let Some(key) = label { validate_asset(key, path)?; }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut in_assets = false;
    let mut insert_at = None;
    let mut offset = 0;
    for row in text.split_inclusive('\n') {
        let line = strip_comment(row).trim();
        if line.starts_with('[') {
            in_assets = line == "[assets]";
        } else if in_assets && let Some((key, _)) = line.split_once('=')
            && Some(key.trim()) == existing {
            let mut out = text.to_owned();
            if let Some(label) = label {
                let start = offset + row.len() - row.trim_start().len();
                out.replace_range(start..start + key.trim().len(), label);
            } else {
                out.replace_range(offset..offset + row.len(), "");
            }
            return Ok(out);
        }
        offset += row.len();
        if in_assets { insert_at = Some(offset); }
    }
    let Some(label) = label else { return Ok(text.to_string()) };
    let at = insert_at.unwrap_or(text.len());
    let mut out = text[..at].to_owned();
    if !out.is_empty() && !out.ends_with('\n') { out.push_str(newline); }
    if insert_at.is_none() {
        if !out.is_empty() { out.push_str(newline); }
        out.push_str("[assets]");
        out.push_str(newline);
    }
    let quoted = path.replace('"', "\\\"");
    out.push_str(&format!("{label} = \"{quoted}\"{newline}"));
    out.push_str(&text[at..]);
    Ok(out)
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escape = false;
    for (i, c) in line.char_indices() {
        match c {
            _ if escape => escape = false,
            '\\' if in_str => escape = true,
            '"' => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<Value>),
}

impl Value {
    fn string(&self) -> Result<String, String> {
        match self {
            Value::Str(s) => Ok(s.clone()),
            v => Err(format!("expected a string, found {v:?}")),
        }
    }

    /// A string, or a number written as text (years, labels or addresses).
    fn text(&self) -> Result<String, String> {
        match self {
            Value::Str(s) => Ok(s.clone()),
            Value::Int(n) => Ok(n.to_string()),
            v => Err(format!("expected a string, found {v:?}")),
        }
    }

    fn bool(&self) -> Result<bool, String> {
        match self {
            Value::Bool(b) => Ok(*b),
            v => Err(format!("expected true or false, found {v:?}")),
        }
    }

    fn word(&self) -> Result<u16, String> {
        match self {
            Value::Int(n) if (0..=0xFFFF).contains(n) => Ok(*n as u16),
            v => Err(format!("expected an address 0..65535, found {v:?}")),
        }
    }

    fn colour(&self) -> Result<u8, String> {
        match self {
            Value::Int(n) if (0..=7).contains(n) => Ok(*n as u8),
            v => Err(format!("expected a colour 0..7, found {v:?}")),
        }
    }
}

/// Parse a number: decimal, `0x`/`$`/`#` hex, `0b`/`%` binary.
pub(crate) fn parse_int(s: &str) -> Option<i64> {
    let s = s.replace('_', "");
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, s),
    };
    let lower = s.to_ascii_lowercase();
    let v = if let Some(h) = lower.strip_prefix("0x").or(lower.strip_prefix('$')).or(lower.strip_prefix('#')) {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(b) = lower.strip_prefix("0b").or(lower.strip_prefix('%')) {
        i64::from_str_radix(b, 2).ok()?
    } else if !lower.is_empty() && lower.bytes().all(|c| c.is_ascii_digit()) {
        lower.parse().ok()?
    } else {
        return None;
    };
    Some(if neg { -v } else { v })
}

fn parse_value(s: &str) -> Result<Value, String> {
    if s.is_empty() {
        return Err("missing value".into());
    }
    if let Some(rest) = s.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        loop {
            match chars.next() {
                None => return Err("unterminated string".into()),
                Some('"') => break,
                Some('\\') => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    other => return Err(format!("bad escape \\{}", other.map(String::from).unwrap_or_default())),
                },
                Some(c) => out.push(c),
            }
        }
        if !chars.as_str().trim().is_empty() {
            return Err(format!("unexpected text after the string: '{}'", chars.as_str().trim()));
        }
        return Ok(Value::Str(out));
    }
    if let Some(inner) = s.strip_prefix('[') {
        let Some(inner) = inner.trim_end().strip_suffix(']') else { return Err("unterminated array".into()) };
        let mut items = Vec::new();
        let mut cur = String::new();
        let mut in_str = false;
        for c in inner.chars() {
            match c {
                '"' => {
                    in_str = !in_str;
                    cur.push(c);
                }
                ',' if !in_str => {
                    if !cur.trim().is_empty() {
                        items.push(parse_value(cur.trim())?);
                    }
                    cur.clear();
                }
                _ => cur.push(c),
            }
        }
        if !cur.trim().is_empty() {
            items.push(parse_value(cur.trim())?);
        }
        return Ok(Value::Array(items));
    }
    match s {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    if let Some(n) = parse_int(s) {
        return Ok(Value::Int(n));
    }
    if let Ok(f) = s.parse::<f64>() {
        return Ok(Value::Float(f));
    }
    Err(format!("cannot read value '{s}' (strings need double quotes)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_manifest() {
        let m = Manifest::parse(
            r#"
            # A game
            name = "bounce"   # tape name
            title = "Bounce # 1"
            author = "Me"
            year = 2026
            model = "128k"
            source = "game.asm"
            screen = "s.scr"
            formats = ["tap"]
            turbo = "2x"
            stripes = false
            compress = false
            border = 1
            ink = 7
            entry = "start"
            clear = $5FFF
            [[block]]
            at = "music"
            compress = true
            [[block]]
            file = "lvl.bin"
            addr = 0xC000
            "#,
        )
        .unwrap();
        assert_eq!(m.name, "bounce");
        assert_eq!(m.title.as_deref(), Some("Bounce # 1"));
        assert_eq!(m.year.as_deref(), Some("2026"));
        assert_eq!(m.model, Target::Spectrum128k);
        assert_eq!(m.formats, vec![Format::Tap]);
        let t = m.turbo.unwrap();
        assert_eq!((t.zero, t.stripes), (428, None));
        assert!(!m.compress);
        assert_eq!((m.border, m.paper, m.ink), (Some(1), None, Some(7)));
        assert_eq!(m.clear, Some(0x5FFF));
        assert_eq!(m.blocks.len(), 2);
        assert_eq!(m.blocks[0].at.as_deref(), Some("music"));
        assert_eq!(m.blocks[1].addr, Some(0xC000));
    }

    #[test]
    fn errors_name_the_line() {
        let e = Manifest::parse("name = \"x\"\nsource = \"a.asm\"\nborder = 9\n").unwrap_err();
        assert!(matches!(e, BuildError::Manifest { line: 3, .. }), "{e}");
        let e = Manifest::parse("name = \"x\"\nsource = \"a.asm\"\ncolour = 1\n").unwrap_err();
        assert!(e.to_string().contains("unknown key 'colour'"), "{e}");
        let e = Manifest::parse("name = x\n").unwrap_err();
        assert!(e.to_string().contains("double quotes"), "{e}");
        assert!(Manifest::parse("source = \"a.asm\"\n").is_err());
        let e = Manifest::parse("name = \"x\"\nsource = \"a\"\nturbo = 6\n").unwrap_err();
        assert!(matches!(e, BuildError::Manifest { line: 3, .. }), "{e}");
        let e = Manifest::parse("name = \"x\"\nsource = \"a\"\n[[block]]\nfile = \"f\"\n").unwrap_err();
        assert!(e.to_string().contains("addr"), "{e}");
    }
}

#[cfg(test)]
mod controls_tests {
    use super::*;

    #[test]
    fn controls_section_is_kept_in_order() {
        let m = Manifest::parse(
            "name = \"game\"\nsource = \"game.asm\"\n\n[controls]\nleft = \"O\"\nright = \"P\"\nfire = \"SPACE or Kempston fire\"\n",
        )
        .unwrap();
        assert_eq!(
            m.controls,
            vec![
                ("left".into(), "O".into()),
                ("right".into(), "P".into()),
                ("fire".into(), "SPACE or Kempston fire".into())
            ]
        );
        assert!(Manifest::parse("name = \"g\"\nsource = \"g.asm\"\n[sound]\n").is_err());
    }
}

#[cfg(test)]
mod kit_tests {
    use super::*;

    #[test]
    fn kit_section() {
        let m = Manifest::parse("name = \"g\"\nsource = \"g.c\"\nkit = true\n").unwrap();
        assert_eq!(m.kit, Some(KitSpec { line: 3, ..Default::default() }));
        let m = Manifest::parse(
            "name = \"g\"\nsource = \"g.c\"\n[compile]\nheap = 1000\nchecks = true\n[kit]\npath = \"..\"\nmodules = [\"sprites\"]\nSPR_SLOTS = 12\nkit_vars = \"$5B00\"\n",
        )
        .unwrap();
        let k = m.kit.unwrap();
        assert_eq!((k.path.as_str(), k.modules), ("..", Some(vec!["sprites".to_string()])));
        assert_eq!(k.config, vec![("SPR_SLOTS".into(), "12".into(), 9), ("kit_vars".into(), "$5B00".into(), 10)]);
        assert_eq!((m.compile.heap, m.compile.checks), (Some(1000), true));
        assert!(Manifest::parse("name = \"g\"\nsource = \"g.c\"\nkit = false\n[kit]\n").is_err());
        assert!(Manifest::parse("name = \"g\"\nsource = \"g.c\"\n[kit]\na = 1\nA = 2\n").is_err());
        assert!(Manifest::parse("name = \"g\"\nsource = \"g.c\"\nkit = false\n").unwrap().kit.is_none());
    }
}

#[cfg(test)]
mod basic_tests {
    use super::*;

    #[test]
    fn basic_section() {
        let m = Manifest::parse("name = \"g\"\nsource = \"g.bas\"\n").unwrap();
        assert_eq!(m.basic, Basic::default());
        assert!(m.basic.fallback);
        let m = Manifest::parse(
            "name = \"g\"\nsource = \"g.bas\"\n[basic]\narray_base = 1\nstring_base = 1\nignore_case = true\nexplicit = true\nstrict = true\nfallback = \"none\"\nzxbc = \"/opt/zxbc\"\n",
        )
        .unwrap();
        assert_eq!(
            m.basic,
            Basic {
                array_base: 1,
                string_base: 1,
                ignore_case: true,
                explicit: true,
                strict: true,
                sinclair: false,
                fallback: false,
                zxbc: Some("/opt/zxbc".into()),
                line: 3
            }
        );
        assert!(Manifest::parse("name = \"g\"\nsource = \"g.bas\"\n[basic]\narray_base = 2\n").is_err());
        assert!(Manifest::parse("name = \"g\"\nsource = \"g.bas\"\n[basic]\nfallback = \"maybe\"\n").is_err());
        assert!(Manifest::parse("name = \"g\"\nsource = \"g.bas\"\n[basic]\nbase = 1\n").is_err());
    }
}
