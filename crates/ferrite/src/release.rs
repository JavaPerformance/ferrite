//! The Release button (U2, `docs/studio/UPLAN.md`): one press builds a game
//! project for every way people load Spectrum games, checks each file in
//! the emulator, and puts them in a dated folder with a README:
//!
//! * `<name>.tap`: the tape at standard speed;
//! * `<name>.tzx`: the tape with the turbo loader, the archive information
//!   and the hardware block (the manifest's `models`, `best` and
//!   `[hardware]`);
//! * `<name>.wav`: the `.tap` as audio for a real Spectrum's EAR socket;
//! * `<name>.dsk`: a +3 disk that the +3 menu's Loader boots (`DISK`);
//! * `<name>.trd`: a TR-DOS disk (Pentagon, Beta 128) that boots (`boot`).
//!
//! The checks load each file into a fresh machine as a player would (the
//! tape on every machine the manifest lists, the TZX and the WAV on the
//! one it is built for, the +3 disk through the +3 menu, the TR-DOS disk
//! through TR-DOS when the user has chosen a TR-DOS ROM) and pass when the
//! program reaches its entry point.
//!
//! The disks hold the program as the assembler made it (no compression:
//! disks are fast) with a small BASIC loader. The parts of a program below
//! $6000 (where the loader's BASIC runs) are loaded last into the bottom
//! of the screen and moved into place by a small stub that then starts the
//! game. 128K bank blocks go first, each through a buffer at $6000 and a
//! stub that pages its bank in; on the +3 a stub first calls +3DOS's DOS
//! SET 1346 to move its cache and RAM disk out of banks 1, 3, 4 and 6.
//! Bank 7 holds +3DOS's workspace, so a game with a bank 7 block gets the
//! TR-DOS disk only. A program with code below $5B00 (the screen) is
//! released on tape only. The README says what was not made and why.
//!
//! And, each one a checkbox ([`Outputs`], the settings' `[release]`):
//!
//! * `web/`: a page with the picture, the description, the controls, the
//!   machines, the files to download and how to load them, working offline
//!   with nothing from other sites (`release/web.rs`);
//! * `divmmc/NAME/NAME.TAP`: the tape for an SD card and esxDOS
//!   (`release/divmmc.rs`);
//! * `inlay/`: a printable cassette J-card as SVG, 300 dpi PNG and PDF
//!   (`release/inlay.rs`);
//! * after the release, "Copy to The Spectrum's USB stick", with the drive
//!   checks and a confirmation (`release/usb.rs`).
//!
//! The picture is the loading screen, or else the screen 3 s after the
//! game starts from its tape.

pub mod divmmc;
pub mod inlay;
pub mod usb;
pub mod web;

use std::path::{Path, PathBuf};

use zx_pack::{Format, Machine, Target};

use crate::project::{Built, Project};

/// What to release with.
#[derive(Clone, Debug)]
pub struct Options {
    /// The folder's name: "2026-12-07".
    pub date: String,
    /// The user's TR-DOS ROM (16 KB), to boot the `.trd` in the check.
    pub trdos_rom: Option<Vec<u8>>,
    pub wav: zx_tape::WavOptions,
    /// Load each file in the emulator (off: the files only).
    pub check: bool,
    /// The web page, the DivMMC folder, the inlay.
    pub outputs: Outputs,
    /// The user's esxDOS, to boot the DivMMC folder in the check.
    pub esxdos: Option<divmmc::Esxdos>,
}

/// The optional outputs (the Release panel's checkboxes; `[release]` in
/// the settings).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Outputs {
    pub web: bool,
    /// The web page plays the game (U4.1 D15): a copy of the web port in
    /// `web/play/`, when it is built (`ports/web/build.sh`).
    pub play: bool,
    pub divmmc: bool,
    pub inlay: bool,
    /// Open "Copy to The Spectrum's USB stick" when a release is made.
    pub usb_after: bool,
}

impl Default for Outputs {
    fn default() -> Self {
        Outputs { web: true, play: true, divmmc: true, inlay: true, usb_after: false }
    }
}

impl Outputs {
    /// None of the optional outputs.
    pub const NONE: Outputs = Outputs { web: false, play: false, divmmc: false, inlay: false, usb_after: false };

    /// From a list: "web,play,divmmc,inlay" ("none": none of them; "play"
    /// implies "web").
    pub fn parse(list: &str) -> Result<Outputs, String> {
        let mut o = Outputs::NONE;
        for w in list.split(',').map(str::trim).filter(|w| !w.is_empty()) {
            match w {
                "web" => o.web = true,
                "play" => {
                    o.web = true;
                    o.play = true;
                }
                "divmmc" => o.divmmc = true,
                "inlay" => o.inlay = true,
                "none" => {}
                _ => return Err(format!("unknown release output '{w}' (web, play, divmmc, inlay or none)")),
            }
        }
        Ok(o)
    }
}

/// The game's picture: a 6912-byte screen and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub scr: Vec<u8>,
    /// The loading screen (else a frame from the game).
    pub loading_screen: bool,
}

impl Picture {
    /// 256x192 RGB.
    pub fn rgb(&self) -> Vec<u8> {
        let img = zx_gfx::Screen::from_scr(&self.scr).map(|s| s.render(false)).ok();
        match img {
            Some(i) => i.data.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
            None => vec![0; 256 * 192 * 3],
        }
    }
}

/// What the web page and the inlay say about the game.
#[derive(Clone, Debug)]
pub struct Info {
    pub title: String,
    pub author: Option<String>,
    pub year: Option<String>,
    pub description: Option<String>,
    pub controls: Vec<(String, String)>,
    /// "ZX Spectrum 48K", ...; and in short: "48K", "128K".
    pub machines: Vec<String>,
    pub machines_short: Vec<String>,
    pub best: Option<String>,
    pub uses: Vec<String>,
    pub picture: Option<Picture>,
    pub border: u8,
    /// The release's files (name, size, what for).
    pub files: Vec<File>,
    /// How to load: (where, how).
    pub loading: Vec<(String, String)>,
    pub date: String,
    /// The target machine's id ("48k").
    pub model_id: &'static str,
}

impl Info {
    /// "by Ferrite Game Kit, 2026".
    pub fn by(&self) -> Option<String> {
        match (&self.author, &self.year) {
            (Some(a), Some(y)) if !a.is_empty() => Some(format!("by {a}, {y}")),
            (Some(a), None) if !a.is_empty() => Some(format!("by {a}")),
            (_, Some(y)) => Some(y.clone()),
            _ => None,
        }
    }

    /// The description, or a line made from the manifest.
    pub fn blurb(&self) -> String {
        match &self.description {
            Some(d) if !d.trim().is_empty() => d.trim().to_string(),
            _ => format!("A game for the {}.", join_and(&self.machines)),
        }
    }

    /// The picture's alternative text.
    pub fn alt_text(&self) -> String {
        match &self.picture {
            Some(p) if p.loading_screen => format!("{}: the loading screen", self.title),
            Some(_) => format!("{}: the screen 3 seconds after the game starts", self.title),
            None => format!("{}: no picture", self.title),
        }
    }

    pub fn picture_caption(&self) -> String {
        match &self.picture {
            Some(p) if p.loading_screen => "The loading screen.".into(),
            _ => "The game 3 seconds after it starts.".into(),
        }
    }

    #[cfg(test)]
    pub fn sample() -> Info {
        let mut scr = vec![0u8; 6912];
        for (i, b) in scr.iter_mut().enumerate().take(6144) {
            *b = (i * 37 % 251) as u8;
        }
        scr[6144..].fill(0x47);
        Info {
            title: "Glimmerwood".into(),
            author: Some("Ferrite Game Kit".into()),
            year: Some("2026".into()),
            description: Some("Guide a firefly through the wood at night, lighting the way and bursting the creatures that hunt the glow.".into()),
            controls: vec![("move".into(), "O left, P right, Q up, A down".into()), ("flare".into(), "SPACE".into())],
            machines: vec!["ZX Spectrum 48K".into(), "ZX Spectrum 128K".into()],
            machines_short: vec!["48K".into(), "128K".into()],
            best: Some("ZX Spectrum 128K".into()),
            uses: vec!["AY sound".into()],
            picture: Some(Picture { scr, loading_screen: true }),
            border: 1,
            files: Vec::new(),
            loading: vec![("48K".into(), "type LOAD \"\", press ENTER, play the tape".into())],
            date: "2026-12-08".into(),
            model_id: "48k",
        }
    }
}

/// "A, B and C".
fn join_and(v: &[String]) -> String {
    match v {
        [] => "ZX Spectrum".into(),
        [a] => a.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// One file of the release.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    pub bytes: usize,
    /// What it is for, in words.
    pub what: String,
}

/// One check: a file loaded into a machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    /// "game.tap on the ZX Spectrum 48K".
    pub what: String,
    pub ok: bool,
    /// "reached $8000 after 4.2 s", or what went wrong.
    pub detail: String,
}

/// A finished release.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub dir: PathBuf,
    pub files: Vec<File>,
    pub checks: Vec<Check>,
    /// What was not made, and why.
    pub notes: Vec<String>,
}

impl Release {
    pub fn failed(&self) -> usize {
        self.checks.iter().filter(|c| !c.ok).count()
    }

    /// "5 files, 7 checks passed" or "5 files, 1 of 7 checks failed".
    pub fn summary(&self) -> String {
        let files = format!("{} file{}", self.files.len(), if self.files.len() == 1 { "" } else { "s" });
        match (self.checks.len(), self.failed()) {
            (0, _) => format!("{files}, not checked"),
            (n, 0) => format!("{files}, {n} check{} passed", if n == 1 { "" } else { "s" }),
            (n, f) => format!("{files}, {f} of {n} checks failed"),
        }
    }
}

/// Make a release of `project` in `<project>/release/<date>` (with "-2",
/// "-3", ... when that exists). `progress` hears each step. Fails only
/// when the project does not build or the folder cannot be written; a
/// failed check is in the result.
pub fn release(project: &Project, o: &Options, progress: &dyn Fn(&str)) -> Result<Release, String> {
    progress("Building");
    let mut manifest = project.manifest.clone();
    manifest.formats = vec![Format::Tap, Format::Tzx];
    let p = Project { dir: project.dir.clone(), manifest: manifest.clone() };
    let built = p.build().map_err(|e| e.to_string())?;
    let base = manifest.output_name().to_string();
    let out = &built.project.output;
    let tap = out.file(&format!("{base}.tap")).ok_or("the build made no .tap")?.to_vec();
    let tzx = out.file(&format!("{base}.tzx")).ok_or("the build made no .tzx")?.to_vec();
    progress("Writing the tape as audio");
    let wav = crate::tape_export::tape_file_wav(&format!("{base}.tap"), &tap, &o.wav)?;

    let mut files: Vec<(String, Vec<u8>, String)> = vec![
        (format!("{base}.tap"), tap.clone(), "The tape at standard speed: emulators, DivMMC (esxDOS), TZXDuino.".into()),
        (
            format!("{base}.tzx"),
            tzx.clone(),
            match manifest.turbo {
                Some(t) => format!("The tape with its turbo loader ({}), archive and hardware information.", turbo_name(t)),
                None => "The tape with its archive and hardware information.".into(),
            },
        ),
        (
            format!("{base}.wav"),
            wav.clone(),
            format!(
                "The tape as audio ({} Hz, {}-bit): play it into a real Spectrum's EAR socket at full volume.",
                o.wav.rate, o.wav.bits
            ),
        ),
    ];
    let mut notes = Vec::new();
    let game = DiskGame::of(&p, &built);
    match &game {
        Ok(g) => {
            progress("Making the disks");
            match g.plus3_problem() {
                None => files.push((
                    format!("{base}.dsk"),
                    plus3_dsk(&g.plus3_files())?,
                    "A +3 disk: put it in drive A: and choose Loader from the +3 menu.".into(),
                )),
                Some(why) => notes.push(format!("No +3 disk: {why}.")),
            }
            files.push((
                format!("{base}.trd"),
                trdos_trd(g, &manifest.name)?,
                "A TR-DOS disk (Pentagon, Beta 128 interface): it boots by itself.".into(),
            ));
        }
        Err(why) => notes.push(format!("No disk images: {why}.")),
    }

    let mut checks = Vec::new();
    if o.check {
        match out.entry {
            None => notes.push("Not checked: the program has no entry point to wait for.".into()),
            Some(entry) => {
                let target = match manifest.model {
                    Target::Spectrum48k => zx::Model::Spectrum48k,
                    Target::Spectrum128k => zx::Model::Spectrum128k,
                };
                let mut tape_models: Vec<zx::Model> =
                    manifest.machines().iter().filter_map(|m| zx::Model::from_id(m.id())).collect();
                tape_models.dedup();
                for model in tape_models {
                    progress(&format!("Checking the tape on the {}", model.name()));
                    checks.push(check(&format!("{base}.tap"), &tap, model, entry, 60, None));
                }
                progress("Checking the turbo tape");
                checks.push(check(&format!("{base}.tzx"), &tzx, target, entry, 240, None));
                // And on the machine it is best on (what emulators that
                // read the hardware block switch to).
                if let Some(best) = manifest.best.and_then(|b| zx::Model::from_id(b.id())).filter(|&b| b != target) {
                    checks.push(check(&format!("{base}.tzx"), &tzx, best, entry, 240, None));
                }
                progress("Checking the audio");
                let secs = wav.len().saturating_sub(44) as f64 / (o.wav.rate as f64 * (o.wav.bits / 8) as f64);
                checks.push(check(&format!("{base}.wav"), &wav, target, entry, secs as u32 + 30, None));
                if game.is_ok() {
                    if let Some(dsk) = files.iter().find(|f| f.0.ends_with(".dsk")).map(|f| &f.1) {
                        progress("Checking the +3 disk");
                        checks.push(check(&format!("{base}.dsk"), dsk, zx::Model::SpectrumPlus3, entry, 60, None));
                    }
                    let trd = &files.iter().find(|f| f.0.ends_with(".trd")).expect("the .trd").1;
                    match &o.trdos_rom {
                        Some(rom) => {
                            progress("Checking the TR-DOS disk");
                            checks.push(check(&format!("{base}.trd"), trd, zx::Model::Pentagon128, entry, 60, Some(rom)));
                        }
                        None => {
                            checks.push(trd_catalogue(&format!("{base}.trd"), trd));
                            notes.push(
                                "The TR-DOS disk was checked by its catalogue only: choose a TR-DOS ROM \
                                 (Machine > Hardware) to boot it in the check."
                                    .into(),
                            );
                        }
                    }
                }
            }
        }
    }

    // The DivMMC folder, checked through esxDOS when the user has it.
    let sd = if o.outputs.divmmc { divmmc::folder(&base, &tap) } else { Vec::new() };
    if o.outputs.divmmc && o.check && let Some(entry) = out.entry {
        let on_48k = manifest.machines().iter().any(|m| m.id() == "48k");
        match &o.esxdos {
            Some(esx) if on_48k => {
                progress("Checking the DivMMC folder through esxDOS");
                checks.push(divmmc::check_esxdos(esx, &sd, entry));
            }
            _ => {
                progress("Checking the DivMMC folder");
                let model = if on_48k { zx::Model::Spectrum48k } else { target_model(&manifest) };
                checks.push(divmmc::check_structure(&sd, &tap, model, entry));
            }
        }
    }

    // The picture for the page and the inlay.
    let picture = if o.outputs.web || o.outputs.inlay {
        progress("Taking the picture");
        picture(&p, &tap, out.entry, target_model(&manifest))
    } else {
        None
    };

    progress("Writing the folder");
    let dir = free_dir(&project.dir.join("release"), &o.date);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut list = Vec::new();
    let write = |rel: &str, data: &[u8]| -> Result<(), String> {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))
    };
    for (name, data, what) in &files {
        write(name, data)?;
        list.push(File { name: name.clone(), bytes: data.len(), what: what.clone() });
    }
    for (rel, data) in &sd {
        write(&format!("divmmc/{rel}"), data)?;
        list.push(File {
            name: format!("divmmc/{rel}"),
            bytes: data.len(),
            what: "The tape for an SD card (DivMMC, esxDOS): copy its folder to the card, then .tapein and LOAD \"\".".into(),
        });
    }
    let mut info = info(&manifest, &list, picture, &o.date, !sd.is_empty());
    let mut downloads: Vec<(String, Vec<u8>)> = files.iter().map(|f| (f.0.clone(), f.1.clone())).collect();
    if o.outputs.inlay {
        progress("Drawing the cassette inlay");
        let inl = inlay::make(&info)?;
        for (ext, data, what) in [
            ("pdf", inl.pdf.clone(), "The cassette inlay to print (A4, actual size): cut, fold, put in the case."),
            ("png", inl.png.clone(), "The cassette inlay as a 300 dpi picture."),
            ("svg", inl.svg.clone().into_bytes(), "The cassette inlay as a drawing (SVG, in millimetres)."),
        ] {
            let name = format!("inlay/{base}-inlay.{ext}");
            write(&name, &data)?;
            list.push(File { name: name.clone(), bytes: data.len(), what: what.into() });
            if ext == "pdf" {
                downloads.push((format!("{base}-inlay.pdf"), data));
            }
        }
        if o.check {
            checks.push(inlay_check(&dir.join(format!("inlay/{base}-inlay.png"))));
        }
    }
    if o.outputs.web {
        progress("Making the web page");
        info.files = list.clone();
        for f in &mut info.files {
            if let Some(n) = f.name.strip_prefix("inlay/") {
                f.name = n.to_string();
            }
        }
        let png = match &info.picture {
            Some(pic) => Some(inlay::png_rgb(&pic.rgb(), 256, 192, None)?),
            None => None,
        };
        let play = if o.outputs.play {
            match web::find_port() {
                Some(dist) => Some(web::Play { dist, entry: out.entry }),
                None => {
                    notes.push(
                        "The web page does not play the game: Ferrite's web port is not built (ports/web/build.sh, \
                         or FERRITE_WEB_PORT=its dist folder)."
                            .into(),
                    );
                    None
                }
            }
        } else {
            None
        };
        let page = web::make(&info, &downloads, png, play.as_ref())?;
        let playable = page.iter().any(|f| f.0 == "play/index.html");
        let mut bytes = 0;
        for (rel, data) in &page {
            write(&format!("web/{rel}"), data)?;
            bytes += data.len();
        }
        list.push(File {
            name: "web/index.html".into(),
            bytes,
            what: format!(
                "A web page for the game and its {} files to download ({} in web/{}): it works offline and uses nothing \
                 from other sites. Ferrite does not put it online.",
                downloads.len(),
                crate::ui::fmt::size(bytes as u64),
                if playable { ", with the game to play in the browser in web/play/" } else { "" }
            ),
        });
        if o.check {
            let (bad, n) = web::problems(&dir.join("web"));
            checks.push(Check {
                what: "web/index.html".into(),
                ok: bad.is_empty(),
                detail: if bad.is_empty() {
                    format!(
                        "{n} links and pictures, each a file of the folder; nothing from other sites{}",
                        if playable { "; the game plays from play/ (the web port; its CSP keeps connect-src 'self')" } else { "" }
                    )
                } else {
                    bad.join("; ")
                },
            });
        }
    }
    let mut r = Release { dir: dir.clone(), files: list, checks, notes };
    let readme = readme(&manifest, &r, &o.date);
    std::fs::write(dir.join("README.txt"), &readme).map_err(|e| format!("README.txt: {e}"))?;
    r.files.push(File { name: "README.txt".into(), bytes: readme.len(), what: "What is here and how to load it.".into() });
    Ok(r)
}

/// The command line's extras for `--release`.
#[derive(Clone, Debug, Default)]
pub struct CliOptions {
    /// `--release-outputs`: instead of the settings' `[release]`.
    pub outputs: Option<Outputs>,
    /// `--usb MOUNT`: copy the tape files to the USB stick mounted there.
    pub usb: Option<PathBuf>,
    /// `--yes`: the confirmation for `--usb`.
    pub yes: bool,
}

/// `ferrite --usb`: list the removable drives and whether games can go on
/// them (exit 0).
pub fn usb_list_cli() -> std::process::ExitCode {
    let d = usb::devices();
    if d.is_empty() {
        println!("No removable drive is mounted.");
    }
    for x in &d {
        match x.problem() {
            None => println!("{}  [ok]  {}", x.mount.display(), x.describe()),
            Some(p) => println!("{}  [not usable: {p}]  {}", x.mount.display(), x.describe()),
        }
    }
    std::process::ExitCode::SUCCESS
}

/// `ferrite --release DIR`: release the project, print the steps and the
/// result (0 every check passed, 1 a check failed, 2 no release). With
/// `--usb MOUNT`, then copy the tape files to that USB stick: with `--yes`
/// only (otherwise it says what it would write, and exits 3).
pub fn run_cli(dir: &Path, cfg: &crate::config::Config, c: &CliOptions) -> std::process::ExitCode {
    let project = match Project::open(dir) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return std::process::ExitCode::from(2);
        }
    };
    // The stick first: no release when it cannot take the files.
    let device = match &c.usb {
        None => None,
        Some(m) => {
            let want = std::fs::canonicalize(m).unwrap_or_else(|_| m.clone());
            match usb::devices().into_iter().find(|d| d.mount == want) {
                Some(d) => match d.problem() {
                    None => Some(d),
                    Some(p) => {
                        eprintln!("{}: {p}", d.mount.display());
                        return std::process::ExitCode::from(2);
                    }
                },
                None => {
                    eprintln!("{}: no removable drive is mounted there (ferrite --usb lists them)", m.display());
                    return std::process::ExitCode::from(2);
                }
            }
        }
    };
    // A Kit game of this repository without its gen/ (as opening it in
    // the studio does).
    if let Err(e) = crate::project::ensure_generated(&project.dir, &project.manifest.name) {
        eprintln!("{e}");
    }
    let mut o = crate::ui::release::options(cfg, project.manifest.wav);
    if let Some(out) = c.outputs {
        o.outputs = out;
    }
    let r = match release(&project, &o, &|s| eprintln!("{s}…")) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("release failed: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    println!("{}: {}", r.dir.display(), r.summary());
    for c in &r.checks {
        println!("  [{}] {}: {}", if c.ok { "ok" } else { "FAILED" }, c.what, c.detail);
    }
    for n in &r.notes {
        println!("  - {n}");
    }
    let code = if r.failed() == 0 { 0 } else { 1 };
    let Some(device) = device else { return std::process::ExitCode::from(code) };
    let plan = match usb::stick_files(&r.dir, &r.files).and_then(|f| usb::plan(&device, f)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Not copied to the USB stick: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    println!("Copy to the USB stick {}:", device.describe());
    for f in &plan.files {
        let replaces = f.replaces.map(|b| format!(" (replaces the file there, {})", crate::ui::fmt::size(b))).unwrap_or_default();
        println!("  {}  {}{replaces}", f.name, crate::ui::fmt::size(f.data.len() as u64));
    }
    if !c.yes {
        println!("Nothing written: add --yes to copy these files.");
        return std::process::ExitCode::from(3);
    }
    match usb::write(&plan, true) {
        Ok(done) => {
            for d in done {
                println!("  {d}");
            }
            println!("Copied. Eject the stick before you unplug it.");
            std::process::ExitCode::from(code)
        }
        Err(e) => {
            eprintln!("Copy to the USB stick failed: {e}");
            std::process::ExitCode::from(2)
        }
    }
}

fn turbo_name(t: zx_pack::Turbo) -> String {
    format!("{}x", (t.factor() * 10.0).round() / 10.0)
}

/// `<parent>/<date>`, or `<date>-2`, `-3`, ... when it exists.
fn free_dir(parent: &Path, date: &str) -> PathBuf {
    let first = parent.join(date);
    if !first.exists() {
        return first;
    }
    (2..).map(|n| parent.join(format!("{date}-{n}"))).find(|p| !p.exists()).expect("a free name")
}

/// Load `data` (as the file `name`) into a fresh `model` and run until the
/// program's entry point, `seconds` at most.
fn check(name: &str, data: &[u8], model: zx::Model, entry: u16, seconds: u32, trdos: Option<&[u8]>) -> Check {
    let what = format!("{name} on the {}", model.name());
    match boot(name, data, model, entry, seconds * 50, trdos) {
        Ok(frames) => Check {
            what,
            ok: true,
            detail: format!(
                "started (reached {}) after {} and kept running",
                crate::ui::fmt::addr(entry),
                crate::ui::fmt::duration(frames as f64 / 50.0)
            ),
        },
        Err(e) => Check { what, ok: false, detail: e },
    }
}

/// The frames until `entry` runs.
pub fn boot(name: &str, data: &[u8], model: zx::Model, entry: u16, frames: u32, trdos: Option<&[u8]>) -> Result<u32, String> {
    let mut m = zx::Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    if let Some(rom) = trdos {
        m.attach_beta128(rom.to_vec(), true)?;
    }
    m.load_file(name, data)?;
    m.set_breakpoints(&[entry]);
    let started = (1..=frames).find(|_| m.run_frame().breakpoint && m.cpu().pc == entry).ok_or_else(|| {
        format!("did not start: {} not reached in {}", crate::ui::fmt::addr(entry), crate::ui::fmt::duration(frames as f64 / 50.0))
    })?;
    keeps_running(&mut m)?;
    Ok(started)
}

/// A started program keeps running: no reset (address 0) and no DI, HALT
/// in the next RUNNING frames.
pub fn keeps_running(m: &mut zx::Machine) -> Result<(), String> {
    m.set_breakpoints(&[0]);
    for f in 0..RUNNING {
        if m.run_frame().breakpoint && m.cpu().pc == 0 {
            return Err(format!("started, then reset itself {} later", crate::ui::fmt::duration(f as f64 / 50.0)));
        }
        if m.cpu().halted && !m.cpu().iff1 {
            return Err(format!("started, then stopped (DI, HALT at {}) {} later", crate::ui::fmt::addr(m.cpu().pc), crate::ui::fmt::duration(f as f64 / 50.0)));
        }
    }
    Ok(())
}

fn target_model(m: &zx_pack::Manifest) -> zx::Model {
    match m.model {
        Target::Spectrum48k => zx::Model::Spectrum48k,
        Target::Spectrum128k => zx::Model::Spectrum128k,
    }
}

/// The loading screen, or else the screen 3 s after the program starts
/// from its tape on `model`.
fn picture(p: &Project, tap: &[u8], entry: Option<u16>, model: zx::Model) -> Option<Picture> {
    if let Some(s) = &p.manifest.screen
        && let Ok(d) = p.read(s)
        && d.len() == 6912
    {
        return Some(Picture { scr: d, loading_screen: true });
    }
    let entry = entry?;
    let mut m = zx::Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file("x.tap", tap).ok()?;
    m.set_breakpoints(&[entry]);
    (1..=60 * 50).find(|_| m.run_frame().breakpoint && m.cpu().pc == entry)?;
    m.set_breakpoints(&[]);
    for _ in 0..RUNNING {
        m.run_frame();
    }
    Some(Picture { scr: m.save_screen(), loading_screen: false })
}

/// The machines in short, as on a cassette: "48K", "+3".
fn machine_short(m: Machine) -> String {
    match m.id() {
        "plus2" => "+2".into(),
        "plus2a" => "+2A".into(),
        "plus3" => "+3".into(),
        id => id.to_ascii_uppercase(),
    }
}

/// How to load, for the page, the inlay and the README.
fn loading(r_files: &[File], divmmc: bool) -> Vec<(String, String)> {
    let has = |ext: &str| r_files.iter().any(|f| f.name.ends_with(ext));
    let mut v = vec![
        ("48K".to_string(), "type LOAD \"\" (J, then SYMBOL SHIFT+P twice), press ENTER and play the tape or the .wav".to_string()),
        ("128K, +2, +2A, +3".into(), "choose Tape Loader from the menu and play the tape".into()),
    ];
    if has(".dsk") {
        v.push(("+3 from disk".into(), "the .dsk in drive A:, then Loader from the menu".into()));
    }
    if has(".trd") {
        v.push(("Pentagon, Beta 128".into(), "the .trd in drive A: boots by itself (or RUN at the TR-DOS prompt)".into()));
    }
    if divmmc {
        let tap = r_files.iter().find(|f| f.name.starts_with("divmmc/")).map(|f| &f.name["divmmc/".len()..]).unwrap_or("");
        v.push(("DivMMC (esxDOS)".into(), format!("copy the folder to the SD card, then .tapein {tap} and LOAD \"\"")));
    }
    v.push(("The Spectrum (2024)".into(), "copy the .tzx or the .tap to a FAT32 USB stick and load it from the stick".into()));
    v
}

fn info(m: &zx_pack::Manifest, files: &[File], picture: Option<Picture>, date: &str, divmmc: bool) -> Info {
    Info {
        title: m.title.clone().unwrap_or_else(|| m.name.clone()),
        author: m.author.clone().filter(|a| !a.is_empty()),
        year: m.year.clone(),
        description: m.description.clone(),
        controls: m.controls.clone(),
        machines: m.machines().iter().map(|&x| machine_name(x).to_string()).collect(),
        machines_short: m.machines().iter().map(|&x| machine_short(x)).collect(),
        best: m.best.map(|b| machine_name(b).to_string()),
        uses: m.hardware.describe(),
        picture,
        border: m.border.unwrap_or(0),
        files: files.to_vec(),
        loading: loading(files, divmmc),
        date: date.to_string(),
        // The machine the web page plays it on: the manifest's `best` when
        // it names one the emulator has (Glimmerwood: built for the 48K,
        // best on the 128K), else the build target.
        model_id: match m.best.map(|b| b.id()).filter(|&id| zx::Model::from_id(id).is_some()) {
            Some(id) => id,
            None => match m.model {
                Target::Spectrum48k => "48k",
                Target::Spectrum128k => "128k",
            },
        },
    }
}

/// The inlay's PNG read back: A4 at 300 dpi.
fn inlay_check(png_path: &Path) -> Check {
    let what = "the cassette inlay".to_string();
    let r = std::fs::read(png_path).map_err(|e| e.to_string()).and_then(|d| {
        let dec = png::Decoder::new(std::io::Cursor::new(d)).read_info().map_err(|e| e.to_string())?;
        let i = dec.info();
        if (i.width, i.height) != inlay::png_size() {
            return Err(format!("the PNG is {} x {}, not {} x {}", i.width, i.height, inlay::png_size().0, inlay::png_size().1));
        }
        Ok(format!(
            "J-card {:.1} x {:.1} mm (flap {:.1}, spine {:.1}, front {:.1}) on A4; PNG {} x {} at {} dpi",
            inlay::CARD_W,
            inlay::CARD_H,
            inlay::FLAP_W,
            inlay::SPINE_W,
            inlay::FRONT_W,
            i.width,
            i.height,
            inlay::DPI
        ))
    });
    match r {
        Ok(detail) => Check { what, ok: true, detail },
        Err(detail) => Check { what, ok: false, detail },
    }
}

/// The frames a started program must keep running (3 s).
const RUNNING: u32 = 150;

/// The TR-DOS disk's catalogue: the boot loader and the files it loads.
fn trd_catalogue(name: &str, trd: &[u8]) -> Check {
    let what = format!("{name}'s catalogue");
    let r = zx::beta::Disk::from_trd(trd).and_then(|d| {
        let names: Vec<String> = d.catalogue().iter().map(|f| f.name()).collect();
        if names.iter().any(|n| n.trim_end() == "boot") { Ok(names) } else { Err(format!("no boot file in {names:?}")) }
    });
    match r {
        Ok(names) => Check { what, ok: true, detail: format!("{} files: {}", names.len(), names.join(", ")) },
        Err(e) => Check { what, ok: false, detail: e },
    }
}

/// The program as the disks hold it.
#[derive(Clone, Debug, PartialEq)]
pub struct DiskGame {
    /// Runs of memory from $6000 up, in address order (near ones merged),
    /// loaded where they go.
    pub chunks: Vec<(u16, Vec<u8>)>,
    /// Runs below $6000: loaded last into the screen, then moved into
    /// place by the stub (see [`DiskGame::staged`]).
    pub low: Vec<(u16, Vec<u8>)>,
    pub entry: u16,
    /// 128K bank blocks (bank, address, data): each loaded at
    /// [`BANK_BUFFER`] with a stub that pages the bank in, copies it there
    /// and pages back (see [`DiskGame::bank_files`]).
    pub banks: Vec<(u8, u16, Vec<u8>)>,
    /// The loader's CLEAR ($5FFF when there are low runs).
    pub clear: u16,
    /// The stack the stub leaves for the game (as the tape's CLEAR would).
    pub sp: u16,
    pub screen: Option<Vec<u8>>,
    pub colours: (Option<u8>, Option<u8>, Option<u8>),
    /// The files' base name: at most 6 letters or digits.
    pub stem: String,
}

/// The lowest address the disks' loaders can load to: below it is the
/// loader's BASIC and its stack (TR-DOS moves BASIC up to $5D3B).
pub const DISK_LOWEST: u16 = 0x6000;

/// Where a bank block's file loads (its stub, then the data) before the
/// stub copies it into its bank, and the stub's length.
pub const BANK_BUFFER: u16 = 0x6000;
const BANK_STUB: usize = 28;

/// The 128K's paging variables: the last value written to $7FFD, and to
/// $1FFD on the +2A/+3.
const BANKM: u16 = 0x5B5C;
const BANK678: u16 = 0x5B67;

/// The lowest address a disk release can hold at all: what goes below
/// [`DISK_LOWEST`] waits in the screen, so it must not overlap it.
pub const STAGED_LOWEST: u16 = 0x5B00;

impl DiskGame {
    /// The disk version of a build, or why there is none.
    pub fn of(project: &Project, built: &Built) -> Result<DiskGame, String> {
        let m = &project.manifest;
        let entry = built.project.output.entry.ok_or("the program has no entry point")?;
        let mut parts: Vec<(u16, Vec<u8>)> = built.image.chunks.clone();
        let mut banks = Vec::new();
        for b in &m.blocks {
            let Some(file) = &b.file else { continue };
            match (b.bank, b.addr) {
                (None, Some(addr)) => parts.push((addr, project.read(file).map_err(|e| format!("{file}: {e}"))?)),
                (None, None) => {}
                // Bank 0 is the RAM at $C000 while the loader runs.
                (Some(0), addr) => parts.push((addr.unwrap_or(0xC000), project.read(file).map_err(|e| format!("{file}: {e}"))?)),
                (Some(n), addr) => {
                    let d = project.read(file).map_err(|e| format!("{file}: {e}"))?;
                    if !d.is_empty() {
                        banks.push((n, addr.unwrap_or(0xC000), d));
                    }
                }
            }
        }
        parts.retain(|p| !p.1.is_empty());
        parts.sort_by_key(|p| p.0);
        let mut chunks: Vec<(u16, Vec<u8>)> = Vec::new();
        for (a, d) in parts {
            match chunks.last_mut() {
                // Merge runs at most 256 bytes apart (the gap zeroed).
                Some((la, ld)) if (a as usize) <= *la as usize + ld.len() + 256 => {
                    let at = a as usize - *la as usize;
                    if ld.len() < at + d.len() {
                        ld.resize(at + d.len(), 0);
                    }
                    ld[at..at + d.len()].copy_from_slice(&d);
                }
                _ => chunks.push((a, d)),
            }
        }
        let lowest = chunks.first().map(|c| c.0).ok_or("the program is empty")?;
        if lowest < STAGED_LOWEST {
            return Err(format!(
                "the program loads at {}, below {} (the screen, where the disk loader puts what goes below {})",
                crate::ui::fmt::addr(lowest),
                crate::ui::fmt::addr(STAGED_LOWEST),
                crate::ui::fmt::addr(DISK_LOWEST)
            ));
        }
        // What goes below $6000 waits in the screen for the stub.
        let (mut low, mut high) = (Vec::new(), Vec::new());
        for (a, d) in chunks {
            let end = a as usize + d.len();
            if (a as usize) < DISK_LOWEST as usize {
                let cut = (DISK_LOWEST as usize).min(end) - a as usize;
                low.push((a, d[..cut].to_vec()));
                if end > DISK_LOWEST as usize {
                    high.push((DISK_LOWEST, d[cut..].to_vec()));
                }
            } else {
                high.push((a, d));
            }
        }
        let chunks = high;
        let sp = m.clear.unwrap_or(lowest - 1).min(lowest - 1);
        let clear = if low.is_empty() { sp } else { DISK_LOWEST - 1 };
        let screen = match &m.screen {
            Some(s) => {
                let d = project.read(s).map_err(|e| format!("{s}: {e}"))?;
                (d.len() == 6912).then_some(d)
            }
            None => None,
        };
        let stem: String = m.output_name().chars().filter(|c| c.is_ascii_alphanumeric()).take(6).collect();
        let stem = if stem.is_empty() { "game".to_string() } else { stem.to_ascii_lowercase() };
        Ok(DiskGame { chunks, low, banks, entry, clear, sp, screen, colours: (m.border, m.paper, m.ink), stem })
    }

    /// The bank blocks' files for the TR-DOS disk: (name, load address,
    /// stub and data). The stub: interrupts off, the bank paged in at $C000
    /// with the 48K ROM (TR-DOS runs under it), the data copied, bank 0
    /// back, interrupts on, back to BASIC.
    pub fn bank_files(&self) -> Vec<(String, u16, Vec<u8>)> {
        self.banks
            .iter()
            .enumerate()
            .map(|(i, (bank, addr, data))| {
                let w = |v: &mut Vec<u8>, op: u8, x: u16| {
                    v.push(op);
                    v.extend_from_slice(&x.to_le_bytes());
                };
                let mut f = vec![0xF3]; // DI
                w(&mut f, 0x01, 0x7FFD); // LD BC,$7FFD
                f.extend_from_slice(&[0x3E, 0x10 | (bank & 7), 0xED, 0x79]); // LD A,$10+bank: OUT (C),A
                w(&mut f, 0x21, BANK_BUFFER + BANK_STUB as u16); // LD HL,data
                w(&mut f, 0x11, *addr); // LD DE,address
                w(&mut f, 0x01, data.len() as u16); // LD BC,length
                f.extend_from_slice(&[0xED, 0xB0]); // LDIR
                w(&mut f, 0x01, 0x7FFD); // LD BC,$7FFD
                f.extend_from_slice(&[0x3E, 0x10, 0xED, 0x79, 0xFB, 0xC9]); // LD A,$10: OUT (C),A: EI: RET
                debug_assert_eq!(f.len(), BANK_STUB);
                f.extend_from_slice(data);
                (format!("{}b{i}", self.stem), BANK_BUFFER, f)
            })
            .collect()
    }

    /// The +3 disk's bank files: first a stub that calls +3DOS's DOS SET
    /// 1346 to take its cache and RAM disk out of banks 1, 3, 4 and 6 (they
    /// would overwrite the banks with the next file loaded), then a file
    /// per block whose stub pages its bank in as BANKM ($5B5C) says, with
    /// the bank in bits 0-2, copies the data and pages back. None without
    /// bank blocks.
    pub fn plus3_bank_files(&self) -> Vec<(String, u16, Vec<u8>)> {
        if self.banks.is_empty() {
            return Vec::new();
        }
        let w = |v: &mut Vec<u8>, op: &[u8], x: u16| {
            v.extend_from_slice(op);
            v.extend_from_slice(&x.to_le_bytes());
        };
        // +3DOS is called with ROM 2 and RAM 7 paged in, interrupts on.
        let mut c = vec![0xF3]; // DI
        w(&mut c, &[0x3A], BANKM); // LD A,(BANKM)
        c.extend_from_slice(&[0xF5, 0xE6, 0xE8, 0xF6, 0x07]); // PUSH AF: AND $E8: OR 7 (RAM 7, ROM bit 4 off)
        w(&mut c, &[0x01], 0x7FFD); // LD BC,$7FFD
        w(&mut c, &[0x32], BANKM); // LD (BANKM),A
        c.extend_from_slice(&[0xED, 0x79]); // OUT (C),A
        w(&mut c, &[0x3A], BANK678); // LD A,(BANK678)
        c.extend_from_slice(&[0xF5, 0xF6, 0x04, 0x06, 0x1F]); // PUSH AF: OR 4 (ROM 2): LD B,$1F
        w(&mut c, &[0x32], BANK678); // LD (BANK678),A
        c.extend_from_slice(&[0xED, 0x79, 0xFB]); // OUT (C),A: EI
        w(&mut c, &[0x11], 0x0000); // LD DE,0: no cache buffers
        w(&mut c, &[0x21], 0x0000); // LD HL,0: no RAM disk
        w(&mut c, &[0xCD], 0x013F); // CALL DOS SET 1346
        c.extend_from_slice(&[0xF3, 0xF1]); // DI: POP AF
        w(&mut c, &[0x01], 0x1FFD); // LD BC,$1FFD
        w(&mut c, &[0x32], BANK678); // LD (BANK678),A
        c.extend_from_slice(&[0xED, 0x79, 0xF1, 0x06, 0x7F]); // OUT (C),A: POP AF: LD B,$7F
        w(&mut c, &[0x32], BANKM); // LD (BANKM),A
        c.extend_from_slice(&[0xED, 0x79, 0xFB, 0xC9]); // OUT (C),A: EI: RET
        let mut v = vec![(format!("{}c", self.stem), BANK_BUFFER, c)];
        for (i, (bank, addr, data)) in self.banks.iter().enumerate() {
            let mut f = vec![0xF3]; // DI
            w(&mut f, &[0x3A], BANKM); // LD A,(BANKM)
            f.extend_from_slice(&[0xF5, 0xE6, 0xF8, 0xF6, bank & 7]); // PUSH AF: AND $F8: OR bank
            w(&mut f, &[0x01], 0x7FFD); // LD BC,$7FFD
            f.extend_from_slice(&[0xED, 0x79]); // OUT (C),A
            let head = f.len() + 3 + 3 + 3 + 2 + 1 + 3 + 4;
            w(&mut f, &[0x21], BANK_BUFFER + head as u16); // LD HL,data
            w(&mut f, &[0x11], *addr); // LD DE,address
            w(&mut f, &[0x01], data.len() as u16); // LD BC,length
            f.extend_from_slice(&[0xED, 0xB0, 0xF1]); // LDIR: POP AF
            w(&mut f, &[0x01], 0x7FFD); // LD BC,$7FFD
            f.extend_from_slice(&[0xED, 0x79, 0xFB, 0xC9]); // OUT (C),A: EI: RET
            debug_assert_eq!(f.len(), head);
            f.extend_from_slice(data);
            v.push((format!("{}b{i}", self.stem), BANK_BUFFER, f));
        }
        v
    }

    /// Why there is no +3 disk (None: there is one): bank 7 holds +3DOS's
    /// workspace while the loader runs.
    pub fn plus3_problem(&self) -> Option<String> {
        self.banks.iter().any(|b| b.0 == 7).then(|| {
            "the game has a bank 7 block, and +3DOS keeps its workspace in bank 7 while the +3 loader runs (the TR-DOS disk has it)"
                .to_string()
        })
    }

    /// The low runs and the stub as one file: (its name, load address,
    /// contents, the stub's address). The file ends at $57FF, the bottom
    /// of the screen's pixels; the stub moves each run into place with
    /// interrupts off, sets the stack and jumps to the entry.
    pub fn staged(&self) -> Option<(String, u16, Vec<u8>, u16)> {
        if self.low.is_empty() {
            return None;
        }
        let n: usize = self.low.iter().map(|l| l.1.len()).sum();
        let stub_len = 8 + 11 * self.low.len();
        let stage = (0x5800 - n - stub_len) as u16;
        let mut data: Vec<u8> = self.low.iter().flat_map(|l| l.1.iter().copied()).collect();
        let w = |v: &mut Vec<u8>, op: u8, x: u16| v.extend_from_slice(&[op, x as u8, (x >> 8) as u8]);
        data.push(0xF3); // DI
        let mut off = 0usize;
        for (addr, d) in &self.low {
            w(&mut data, 0x21, stage + off as u16); // LD HL,source
            w(&mut data, 0x11, *addr); // LD DE,destination
            w(&mut data, 0x01, d.len() as u16); // LD BC,length
            data.extend_from_slice(&[0xED, 0xB0]); // LDIR
            off += d.len();
        }
        w(&mut data, 0x31, self.sp); // LD SP,sp
        data.push(0xFB); // EI
        w(&mut data, 0xC3, self.entry); // JP entry
        debug_assert_eq!(data.len(), n + stub_len);
        Some((format!("{}l", self.stem), stage, data, stage + n as u16))
    }

    /// The code files: (name, address, data).
    fn code_files(&self) -> Vec<(String, u16, &[u8])> {
        self.chunks.iter().enumerate().map(|(i, (a, d))| (format!("{}{i}", self.stem), *a, &d[..])).collect()
    }

    /// The loader: colours and CLEAR, the screen, each code file, the
    /// entry. `load(name)` is the statements that load one file.
    fn loader(&self, bank_files: &[(String, u16, Vec<u8>)], load: &dyn Fn(&str, bool) -> Vec<Stmt>) -> Vec<u8> {
        let mut p = Vec::new();
        let mut first = Vec::new();
        let (border, paper, ink) = self.colours;
        for (tok, v) in [(BORDER, border), (PAPER, paper), (INK, ink)] {
            if let Some(v) = v {
                first.push(Stmt::new().tok(tok).num(v as u16));
            }
        }
        // With bank blocks: first the banks through the buffer at $6000,
        // then the program's own CLEAR.
        first.push(Stmt::new().tok(CLEAR).num(if bank_files.is_empty() { self.clear } else { BANK_BUFFER - 1 }));
        line(&mut p, 10, first);
        let mut n = 20;
        for (name, addr, _) in bank_files {
            line(&mut p, n, load(name, false));
            line(&mut p, n + 5, vec![Stmt::new().tok(RANDOMIZE).tok(USR).num(*addr)]);
            n += 10;
        }
        if !bank_files.is_empty() && self.clear != BANK_BUFFER - 1 {
            line(&mut p, n, vec![Stmt::new().tok(CLEAR).num(self.clear)]);
            n += 10;
        }
        if self.screen.is_some() {
            line(&mut p, n, load("screen", true));
            n += 10;
        }
        for (name, _, _) in self.code_files() {
            line(&mut p, n, load(&name, false));
            n += 10;
        }
        // The low runs last (they wait in the screen), then the stub.
        let start = match self.staged() {
            Some((name, _, _, stub)) => {
                line(&mut p, n, load(&name, false));
                n += 10;
                stub
            }
            None => self.entry,
        };
        line(&mut p, n, vec![Stmt::new().tok(RANDOMIZE).tok(USR).num(start)]);
        p
    }

    /// The +3 disk's files (name, contents with the +3DOS header).
    pub fn plus3_files(&self) -> Vec<(String, Vec<u8>)> {
        let upper = |s: &str| s.to_ascii_uppercase();
        let banks = self.plus3_bank_files();
        let basic = self.loader(&banks, &|name, screen| {
            let s = Stmt::new().tok(LOAD).string(&upper(name));
            vec![if screen { s.tok(SCREEN) } else { s.tok(CODE) }]
        });
        let mut v = vec![("DISK".to_string(), plus3dos(0, &basic, 10, basic.len() as u16))];
        for (name, addr, data) in banks {
            v.push((upper(&name), plus3dos(3, &data, addr, 0x8000)));
        }
        if let Some(s) = &self.screen {
            v.push(("SCREEN".into(), plus3dos(3, s, 0x4000, 0x8000)));
        }
        for (name, addr, data) in self.code_files() {
            v.push((upper(&name), plus3dos(3, data, addr, 0x8000)));
        }
        if let Some((name, addr, data, _)) = self.staged() {
            v.push((upper(&name), plus3dos(3, &data, addr, 0x8000)));
        }
        v
    }
}

// Tokenised BASIC (the few keywords the loaders use).
const CLEAR: u8 = 0xFD;
const BORDER: u8 = 0xE7;
const PAPER: u8 = 0xDA;
const INK: u8 = 0xD9;
const LOAD: u8 = 0xEF;
const CODE: u8 = 0xAF;
const SCREEN: u8 = 0xAA;
const RANDOMIZE: u8 = 0xF9;
const USR: u8 = 0xC0;
const REM: u8 = 0xEA;

struct Stmt(Vec<u8>);

impl Stmt {
    fn new() -> Stmt {
        Stmt(Vec::new())
    }
    fn tok(mut self, t: u8) -> Stmt {
        self.0.push(t);
        self
    }
    fn ch(mut self, c: u8) -> Stmt {
        self.0.push(c);
        self
    }
    /// A number: its digits, then 0x0E and the 5-byte small-integer form.
    fn num(mut self, n: u16) -> Stmt {
        self.0.extend_from_slice(n.to_string().as_bytes());
        self.0.extend_from_slice(&[0x0E, 0, 0, n as u8, (n >> 8) as u8, 0]);
        self
    }
    fn string(mut self, s: &str) -> Stmt {
        self.0.push(b'"');
        self.0.extend_from_slice(s.as_bytes());
        self.0.push(b'"');
        self
    }
}

fn line(p: &mut Vec<u8>, n: u16, stmts: Vec<Stmt>) {
    let mut body = Vec::new();
    for (i, s) in stmts.into_iter().enumerate() {
        if i > 0 {
            body.push(b':');
        }
        body.extend(s.0);
    }
    body.push(0x0D);
    p.extend_from_slice(&n.to_be_bytes());
    p.extend_from_slice(&(body.len() as u16).to_le_bytes());
    p.extend(body);
}

/// A file with its 128-byte +3DOS header: `kind` 0 a BASIC program
/// (`param1` the autostart line, `param2` the program's length), 3 bytes
/// (`param1` the address).
fn plus3dos(kind: u8, data: &[u8], param1: u16, param2: u16) -> Vec<u8> {
    let mut h = vec![0u8; 128];
    h[..8].copy_from_slice(b"PLUS3DOS");
    h[8] = 0x1A;
    h[9] = 1;
    h[10] = 0;
    h[11..15].copy_from_slice(&((128 + data.len()) as u32).to_le_bytes());
    h[15] = kind;
    h[16..18].copy_from_slice(&(data.len() as u16).to_le_bytes());
    h[18..20].copy_from_slice(&param1.to_le_bytes());
    h[20..22].copy_from_slice(&param2.to_le_bytes());
    h[127] = h[..127].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    h.extend_from_slice(data);
    h
}

/// The +3 format: 40 tracks of 9 sectors of 512 bytes, one side; track 0
/// reserved (its first sector holds the disk specification), 1 KB blocks,
/// a two-block directory (64 entries).
const P3_TRACKS: usize = 40;
const P3_SECTORS: usize = 9;
const P3_BLOCK: usize = 1024;
const P3_DIR_BLOCKS: usize = 2;

/// A +3 disk image (extended DSK) holding `files` (8.3 names, contents
/// with their +3DOS headers).
pub fn plus3_dsk(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let area_len = (P3_TRACKS - 1) * P3_SECTORS * 512;
    let blocks = area_len / P3_BLOCK;
    let mut area = vec![0xE5u8; area_len];
    let mut next_block = P3_DIR_BLOCKS;
    let mut entry = 0;
    for (name, data) in files {
        let (stem, ext) = name.split_once('.').unwrap_or((name, ""));
        let mut fname = [b' '; 11];
        for (d, c) in fname[..8].iter_mut().zip(stem.bytes()) {
            *d = c.to_ascii_uppercase();
        }
        for (d, c) in fname[8..].iter_mut().zip(ext.bytes()) {
            *d = c.to_ascii_uppercase();
        }
        let n = data.len().div_ceil(P3_BLOCK);
        if next_block + n > blocks {
            return Err(format!("the +3 disk is full ({} KB)", (blocks - P3_DIR_BLOCKS)));
        }
        let first = next_block;
        area[first * P3_BLOCK..first * P3_BLOCK + data.len()].copy_from_slice(data);
        next_block += n;
        // One directory entry (extent) per 16 blocks.
        for (k, ext_blocks) in (first..first + n).collect::<Vec<_>>().chunks(16).enumerate() {
            if entry >= P3_DIR_BLOCKS * P3_BLOCK / 32 {
                return Err("the +3 disk's directory is full".into());
            }
            let e = &mut area[entry * 32..entry * 32 + 32];
            e.fill(0);
            e[0] = 0;
            e[1..12].copy_from_slice(&fname);
            e[12] = (k & 0x1F) as u8;
            e[14] = (k >> 5) as u8;
            let done = k * 16 * P3_BLOCK;
            e[15] = (data.len() - done).div_ceil(128).min(128) as u8;
            for (i, b) in ext_blocks.iter().enumerate() {
                e[16 + i] = *b as u8;
            }
            entry += 1;
        }
    }
    // The extended DSK.
    let track_len = 256 + P3_SECTORS * 512;
    let mut dsk = Vec::with_capacity(256 + P3_TRACKS * track_len);
    let mut info = [0u8; 256];
    info[..34].copy_from_slice(b"EXTENDED CPC DSK File\r\nDisk-Info\r\n");
    info[0x22..0x22 + 14].copy_from_slice(b"Ferrite       ");
    info[0x30] = P3_TRACKS as u8;
    info[0x31] = 1;
    for t in 0..P3_TRACKS {
        info[0x34 + t] = (track_len / 256) as u8;
    }
    dsk.extend_from_slice(&info);
    for t in 0..P3_TRACKS {
        let mut ti = [0u8; 256];
        ti[..12].copy_from_slice(b"Track-Info\r\n");
        ti[0x10] = t as u8;
        ti[0x11] = 0;
        ti[0x14] = 2;
        ti[0x15] = P3_SECTORS as u8;
        ti[0x16] = 0x2A;
        ti[0x17] = 0xE5;
        for s in 0..P3_SECTORS {
            let at = 0x18 + s * 8;
            ti[at..at + 8].copy_from_slice(&[t as u8, 0, (s + 1) as u8, 2, 0, 0, 0x00, 0x02]);
        }
        dsk.extend_from_slice(&ti);
        for s in 0..P3_SECTORS {
            if t == 0 {
                let mut sec = [0xE5u8; 512];
                if s == 0 {
                    // The disk specification: +3 format, one side, 40
                    // tracks, 9 sectors of 512 bytes, 1 reserved track,
                    // 1 KB blocks, 2 directory blocks, gaps.
                    sec[..16].copy_from_slice(&[0, 0, 40, 9, 2, 1, 3, 2, 0x2A, 0x52, 0, 0, 0, 0, 0, 0]);
                }
                dsk.extend_from_slice(&sec);
            } else {
                let at = ((t - 1) * P3_SECTORS + s) * 512;
                dsk.extend_from_slice(&area[at..at + 512]);
            }
        }
    }
    Ok(dsk)
}

/// A TR-DOS disk image (80 tracks, two sides) with the `boot` loader and
/// the game's files.
pub fn trdos_trd(g: &DiskGame, label: &str) -> Result<Vec<u8>, String> {
    let mut d = zx::beta::Disk::new_trdos(80, 2, label);
    // Each file through TR-DOS: RANDOMIZE USR 15619: REM : LOAD "name" CODE.
    let banks = g.bank_files();
    let basic = g.loader(&banks, &|name, _| {
        vec![
            Stmt::new().tok(RANDOMIZE).tok(USR).num(15619),
            Stmt::new().tok(REM).ch(b':').tok(LOAD).string(name).tok(CODE),
        ]
    });
    // A BASIC file: its length twice (no variables), then 0x80 0xAA and
    // the autostart line.
    let mut file = basic.clone();
    file.extend_from_slice(&[0x80, 0xAA, 10, 0]);
    d.add_file("boot", b'B', basic.len() as u16, basic.len() as u16, &file)?;
    for (name, addr, data) in g.bank_files() {
        d.add_file(&name, b'C', addr, data.len() as u16, &data)?;
    }
    if let Some(s) = &g.screen {
        d.add_file("screen", b'C', 0x4000, s.len() as u16, s)?;
    }
    for (name, addr, data) in g.code_files() {
        d.add_file(&name, b'C', addr, data.len() as u16, data)?;
    }
    if let Some((name, addr, data, _)) = g.staged() {
        d.add_file(&name, b'C', addr, data.len() as u16, &data)?;
    }
    Ok(d.to_trd())
}

/// The README of a release.
fn readme(m: &zx_pack::Manifest, r: &Release, date: &str) -> String {
    let mut s = String::new();
    let title = m.title.clone().unwrap_or_else(|| m.name.clone());
    s.push_str(&format!("{title}\n{}\n", "=".repeat(title.chars().count())));
    match (&m.author, &m.year) {
        (Some(a), Some(y)) if !a.is_empty() => s.push_str(&format!("by {a}, {y}\n")),
        (Some(a), None) if !a.is_empty() => s.push_str(&format!("by {a}\n")),
        (_, Some(y)) => s.push_str(&format!("{y}\n")),
        _ => {}
    }
    s.push_str(&format!("\nReleased {date} with Ferrite {}.\n\n", env!("CARGO_PKG_VERSION")));
    let names: Vec<&str> = m.machines().iter().map(|&x| machine_name(x)).collect();
    s.push_str(&format!("Machines: {}", names.join(", ")));
    if let Some(b) = m.best {
        s.push_str(&format!(" (best on the {})", machine_name(b)));
    }
    s.push_str(".\n");
    let uses = m.hardware.describe();
    if !uses.is_empty() {
        s.push_str(&format!("Uses: {}.\n", uses.join("; ")));
    }
    if !m.controls.is_empty() {
        s.push_str("\nControls\n");
        let w = m.controls.iter().map(|c| c.0.chars().count()).max().unwrap_or(0);
        for (k, v) in &m.controls {
            s.push_str(&format!("  {k:<w$}  {v}\n"));
        }
    }
    s.push_str("\nFiles\n");
    let w = r.files.iter().map(|f| f.name.len()).max().unwrap_or(0);
    for f in &r.files {
        s.push_str(&format!("  {:<w$}  {:>9} bytes  {}\n", f.name, crate::ui::fmt::thousands(f.bytes as u64), f.what));
    }
    s.push_str(
        "\nLoading\n  \
         48K: type LOAD \"\" (J, then Symbol Shift+P twice), press Enter and play the tape or the .wav.\n  \
         128K, +2, +2A, +3: choose Tape Loader from the menu and play the tape.\n",
    );
    if r.files.iter().any(|f| f.name.ends_with(".dsk")) {
        s.push_str("  +3 from disk: the .dsk in drive A:, then Loader.\n");
    }
    if r.files.iter().any(|f| f.name.ends_with(".trd")) {
        s.push_str("  Pentagon or Beta 128: the .trd in drive A: boots by itself (or RUN at the TR-DOS prompt).\n");
    }
    if let Some(f) = r.files.iter().find(|f| f.name.starts_with("divmmc/")) {
        let tap = &f.name["divmmc/".len()..];
        s.push_str(&format!(
            "  DivMMC (esxDOS): copy the folder {} to the SD card, then .tapein {tap} and LOAD \"\".\n",
            tap.split('/').next().unwrap_or("")
        ));
    }
    s.push_str("  The Spectrum (2024): copy the .tzx or the .tap to a FAT32 USB stick (Ferrite's Release panel can) and load it from the stick.\n");
    if r.files.iter().any(|f| f.name.starts_with("inlay/")) {
        s.push_str("\nThe cassette inlay: print inlay/*.pdf at actual size (100 %), cut at the corner marks, fold at the FOLD marks.\n");
    }
    if !r.checks.is_empty() {
        s.push_str("\nChecked before release (each file loaded in the Ferrite emulator)\n");
        for c in &r.checks {
            s.push_str(&format!("  [{}] {}: {}\n", if c.ok { "ok" } else { "FAILED" }, c.what, c.detail));
        }
    }
    if !r.notes.is_empty() {
        s.push_str("\nNotes\n");
        for n in &r.notes {
            s.push_str(&format!("  - {n}\n"));
        }
    }
    s
}

fn machine_name(m: Machine) -> &'static str {
    zx::Model::from_id(m.id()).map_or(m.id(), |x| x.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(check: bool) -> Options {
        Options {
            date: "2026-12-07".into(),
            trdos_rom: None,
            wav: zx_tape::WavOptions::default(),
            check,
            outputs: Outputs::default(),
            esxdos: None,
        }
    }

    fn minimal(name: &str) -> (PathBuf, Project) {
        let dir = std::env::temp_dir().join(format!("ferrite-release-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::project::create(&dir, crate::project::Template::Minimal).unwrap();
        let p = Project::open(&dir).unwrap();
        (dir, p)
    }

    #[test]
    fn plus3dos_header() {
        let h = plus3dos(3, &[1, 2, 3], 0x8000, 0x8000);
        assert_eq!(&h[..8], b"PLUS3DOS");
        assert_eq!(u32::from_le_bytes(h[11..15].try_into().unwrap()), 131);
        assert_eq!((h[15], u16::from_le_bytes([h[16], h[17]]), u16::from_le_bytes([h[18], h[19]])), (3, 3, 0x8000));
        assert_eq!(h[127], h[..127].iter().fold(0u8, |a, &b| a.wrapping_add(b)));
        assert_eq!(&h[128..], &[1, 2, 3]);
    }

    /// The +3 disk reads back through the emulator's disk code: 40 tracks,
    /// the specification in track 0, a file of 20 KB in two extents.
    #[test]
    fn plus3_disk_layout() {
        let big = vec![7u8; 20 * 1024];
        let dsk = plus3_dsk(&[("DISK".into(), vec![1; 300]), ("BIG.BIN".into(), big)]).unwrap();
        assert_eq!(dsk.len(), 256 + 40 * (256 + 9 * 512));
        let track = |t: usize| 256 + t * (256 + 9 * 512) + 256;
        assert_eq!(&dsk[track(0)..track(0) + 10], &[0, 0, 40, 9, 2, 1, 3, 2, 0x2A, 0x52]);
        let dir = &dsk[track(1)..track(1) + 128];
        assert_eq!(&dir[1..12], b"DISK       ");
        assert_eq!((dir[15], dir[16], dir[17]), (3, 2, 0), "300 bytes: 3 records in block 2");
        assert_eq!(&dir[33..44], b"BIG     BIN");
        assert_eq!((dir[44], dir[47], dir[48]), (0, 128, 3), "the first extent: 16 KB from block 3");
        assert_eq!((dir[64 + 12], dir[64 + 15], dir[64 + 16]), (1, 32, 19), "the second: 4 KB from block 19");
        zx::Machine::new(zx::Model::SpectrumPlus3).load_file("t.dsk", &dsk).unwrap();
    }

    /// A Minimal project released: every file, each one starting the
    /// program in a fresh machine, the README.
    #[test]
    fn release_a_minimal_project() {
        let (dir, p) = minimal("all");
        let steps = std::cell::RefCell::new(Vec::new());
        let r = release(&p, &options(true), &|s| steps.borrow_mut().push(s.to_string())).unwrap();
        assert_eq!(r.dir, dir.join("release/2026-12-07"));
        let names: Vec<&str> = r.files.iter().map(|f| f.name.as_str()).collect();
        let name = p.manifest.output_name();
        for ext in ["tap", "tzx", "wav", "dsk", "trd"] {
            let f = format!("{name}.{ext}");
            assert!(names.contains(&f.as_str()), "{f} in {names:?}");
            assert!(r.dir.join(&f).is_file());
        }
        assert!(r.failed() == 0, "{:#?}", r.checks);
        let what: Vec<&str> = r.checks.iter().map(|c| c.what.as_str()).collect();
        for w in ["tap on the ZX Spectrum 48K", "tap on the ZX Spectrum 128K", "tzx on", "wav on", "dsk on the ZX Spectrum +3", "trd's catalogue"] {
            assert!(what.iter().any(|x| x.contains(w)), "{w}: {what:?}");
        }
        let readme = std::fs::read_to_string(r.dir.join("README.txt")).unwrap();
        assert!(readme.contains("Machines: ZX Spectrum 48K, ZX Spectrum 128K."), "{readme}");
        assert!(readme.contains("[ok]") && !readme.contains("FAILED"), "{readme}");
        assert!(readme.contains(&format!("{name}.dsk")) && readme.contains("Loader"));
        assert!(steps.borrow().iter().any(|s| s == "Checking the +3 disk"));
        // Again the same day: a second folder.
        let r2 = release(&p, &options(false), &|_| {}).unwrap();
        assert_eq!(r2.dir, dir.join("release/2026-12-07-2"));
        assert!(r2.checks.is_empty() && r2.summary().ends_with("not checked"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A program that stops (DI, HALT) or resets itself after its entry
    /// fails the check, whichever file it came from.
    #[test]
    fn a_program_that_stops_fails() {
        for (code, why) in [("di\n        halt", "stopped (DI, HALT"), ("ld b,0\n.w:     djnz .w\n        jp 0", "reset itself")] {
            let (dir, _) = minimal("stop");
            let src = dir.join("main.asm");
            let asm = std::fs::read_to_string(&src).unwrap().replacen("start:  ld a,2", &format!("start:  {code}\n        ld a,2"), 1);
            std::fs::write(&src, asm).unwrap();
            let p = Project::open(&dir).unwrap();
            let r = release(&p, &options(true), &|_| {}).unwrap();
            assert!(r.failed() > 0 && r.checks.iter().filter(|c| !c.ok).all(|c| c.detail.contains(why)), "{why}: {:#?}", r.checks);
            let readme = std::fs::read_to_string(r.dir.join("README.txt")).unwrap();
            assert!(readme.contains("[FAILED]"));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The TR-DOS disk boots through TR-DOS when a ROM is at hand (the
    /// repository's third_party copy; skipped without it).
    #[test]
    fn trdos_disk_boots() {
        let Ok(rom) = std::fs::read("/root/thingy/third_party/trdos/trdos503.rom") else { return };
        let (dir, p) = minimal("trd");
        let built = p.build().unwrap();
        let g = DiskGame::of(&p, &built).unwrap();
        let trd = trdos_trd(&g, "test").unwrap();
        let frames = boot("t.trd", &trd, zx::Model::Pentagon128, g.entry, 3000, Some(&rom));
        assert!(frames.is_ok(), "{frames:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The DivMMC folder boots through esxDOS when the user has it (the
    /// repository's third_party copy, as a user's download would be:
    /// ESXMMC.BIN with SYS/ and BIN/ beside it; skipped without it), and
    /// without it the structural check passes.
    #[test]
    fn divmmc_folder_loads_through_esxdos() {
        let (dir, p) = minimal("sd");
        let built = p.build().unwrap();
        let entry = built.project.output.entry.unwrap();
        let name = p.manifest.output_name().to_string();
        let tap = built.project.output.file(&format!("{name}.tap")).unwrap().to_vec();
        let sd = divmmc::folder(&name, &tap);
        let c = divmmc::check_structure(&sd, &tap, zx::Model::Spectrum48k, entry);
        assert!(c.ok, "{c:?}");
        let fw = std::path::Path::new("/root/thingy/third_party/esxdos/0.8.9/ESXMMC.BIN");
        if let Some(esx) = divmmc::esxdos(Some(fw), None) {
            let c = divmmc::check_esxdos(&esx, &sd, entry);
            assert!(c.ok, "{c:?}");
            assert!(c.what.contains("through esxDOS"));
            // And a tape that never starts fails.
            let mut bad = sd.clone();
            // One data block and no header: LOAD "" waits for ever.
            let mut b = vec![0xFFu8; 11];
            b.push(b.iter().fold(0, |a, c| a ^ c));
            bad[0].1 = [(b.len() as u16).to_le_bytes().to_vec(), b].concat();
            assert!(!divmmc::check_esxdos(&esx, &bad, entry).ok);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 128K bank blocks on the disks: after the +3 disk (its cache and RAM
    /// disk moved out of the way first) and the TR-DOS disk load, each bank
    /// holds its blocks and the program runs; a bank 7 block gets no +3
    /// disk, with the reason.
    #[test]
    fn bank_blocks_on_disks() {
        let (dir, _) = minimal("banks");
        let toml = dir.join(crate::project::MANIFEST);
        let text = std::fs::read_to_string(&toml).unwrap();
        let b1: Vec<u8> = (0..3000u32).map(|i| (i * 7 + 1) as u8).collect();
        let b6: Vec<u8> = (0..16384u32 - 0x1000).map(|i| (i * 13 + 5) as u8 ^ 0x5A).collect();
        std::fs::write(dir.join("bank1.bin"), &b1).unwrap();
        std::fs::write(dir.join("bank6.bin"), &b6).unwrap();
        let blocks = "\n[[block]]\nfile = \"bank1.bin\"\nbank = 1\n\n[[block]]\nfile = \"bank6.bin\"\nbank = 6\naddr = 0xD000\n";
        std::fs::write(&toml, format!("{text}{blocks}")).unwrap();
        let p = Project::open(&dir).unwrap();
        let r = release(&p, &options(true), &|_| {}).unwrap();
        assert!(r.failed() == 0, "{:#?}", r.checks);
        let name = p.manifest.output_name().to_string();
        let mut disks = vec![(format!("{name}.dsk"), zx::Model::SpectrumPlus3, None)];
        if let Ok(rom) = std::fs::read("/root/thingy/third_party/trdos/trdos503.rom") {
            disks.push((format!("{name}.trd"), zx::Model::Pentagon128, Some(rom)));
        }
        let entry = p.build().unwrap().project.output.entry.unwrap();
        for (file, model, rom) in disks {
            let data = std::fs::read(r.dir.join(&file)).unwrap();
            let mut m = zx::Machine::new(model);
            m.set_options(zx::Options { tape_sound: false, ..Default::default() });
            if let Some(rom) = rom {
                m.attach_beta128(rom, true).unwrap();
            }
            m.load_file(&file, &data).unwrap();
            m.set_breakpoints(&[entry]);
            assert!((1..=3000).any(|_| m.run_frame().breakpoint && m.cpu().pc == entry), "{file}");
            assert!(m.ram_bank(1)[..b1.len()] == b1[..], "{file}: bank 1");
            assert!(m.ram_bank(6)[0x1000..] == b6[..], "{file}: bank 6 from $D000");
            keeps_running(&mut m).unwrap();
        }
        // Bank 7: the TR-DOS disk has it, the +3 disk cannot.
        std::fs::write(&toml, format!("{text}{}", blocks.replace("bank = 6", "bank = 7"))).unwrap();
        let p = Project::open(&dir).unwrap();
        let r = release(&p, &options(false), &|_| {}).unwrap();
        assert!(!r.files.iter().any(|f| f.name.ends_with(".dsk")) && r.files.iter().any(|f| f.name.ends_with(".trd")));
        assert!(r.notes.iter().any(|n| n.contains("No +3 disk") && n.contains("bank 7")), "{:?}", r.notes);
        let Ok(rom) = std::fs::read("/root/thingy/third_party/trdos/trdos503.rom") else { return };
        let data = std::fs::read(r.dir.join(format!("{name}.trd"))).unwrap();
        let mut m = zx::Machine::new(zx::Model::Pentagon128);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.attach_beta128(rom, true).unwrap();
        m.load_file("t.trd", &data).unwrap();
        m.set_breakpoints(&[entry]);
        assert!((1..=3000).any(|_| m.run_frame().breakpoint && m.cpu().pc == entry));
        assert!(m.ram_bank(7)[0x1000..] == b6[..], "bank 7 from $D000");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `[hardware]` and the release notes; a program below $6000 gets
    /// disks (its low part moved into place by the stub) that start it on
    /// the +3 and through TR-DOS, and one below $5B00 none, with the reason.
    #[test]
    fn hardware_and_low_programs() {
        let (dir, _) = minimal("hw");
        let toml = dir.join(crate::project::MANIFEST);
        let text = std::fs::read_to_string(&toml).unwrap();
        std::fs::write(&toml, format!("{text}\n[hardware]\nay = true\njoystick = [\"kempston\", \"sinclair1\"]\n")).unwrap();
        let src = dir.join("main.asm");
        let asm = std::fs::read_to_string(&src).unwrap().replace("org $8000", "org $5E00");
        std::fs::write(&src, &asm).unwrap();
        let p = Project::open(&dir).unwrap();
        let r = release(&p, &options(true), &|_| {}).unwrap();
        assert!(r.failed() == 0, "{:#?}", r.checks);
        assert!(r.checks.iter().any(|c| c.what.contains(".dsk on the ZX Spectrum +3") && c.ok), "{:#?}", r.checks);
        let built = p.build().unwrap();
        let g = DiskGame::of(&p, &built).unwrap();
        assert_eq!(g.low.first().map(|l| l.0), Some(0x5E00));
        assert!(g.chunks.iter().all(|c| c.0 >= DISK_LOWEST) && g.clear == 0x5FFF && g.sp == 0x5DFF);
        let (_, stage, staged, stub) = g.staged().unwrap();
        assert_eq!(stage as usize + staged.len(), 0x5800, "it ends at the bottom of the screen's pixels");
        assert_eq!(staged[(stub - stage) as usize], 0xF3, "the stub starts with DI");
        // At the entry, from the +3 disk (and through TR-DOS): every byte
        // in place and the stack where the tape's CLEAR would put it.
        let mut disks = vec![("t.dsk", plus3_dsk(&g.plus3_files()).unwrap(), zx::Model::SpectrumPlus3, None)];
        if let Ok(rom) = std::fs::read("/root/thingy/third_party/trdos/trdos503.rom") {
            disks.push(("t.trd", trdos_trd(&g, "test").unwrap(), zx::Model::Pentagon128, Some(rom)));
        }
        for (name, data, model, rom) in disks {
            let mut m = zx::Machine::new(model);
            m.set_options(zx::Options { tape_sound: false, ..Default::default() });
            if let Some(rom) = rom {
                m.attach_beta128(rom, true).unwrap();
            }
            m.load_file(name, &data).unwrap();
            m.set_breakpoints(&[g.entry]);
            assert!((1..=3000).any(|_| m.run_frame().breakpoint && m.cpu().pc == g.entry), "{name}");
            for (a, d) in g.low.iter().chain(&g.chunks) {
                let got: Vec<u8> = (0..d.len()).map(|i| m.peek(a + i as u16)).collect();
                assert!(&got == d, "{name}: the run at {a:#06x}");
            }
            assert_eq!(m.cpu().sp, g.sp, "{name}");
        }
        let readme = std::fs::read_to_string(r.dir.join("README.txt")).unwrap();
        assert!(readme.contains("Uses: AY sound; Kempston joystick (also Sinclair 1 (keys 6-0))."), "{readme}");
        let tzx = std::fs::read(r.dir.join(format!("{}.tzx", p.manifest.output_name()))).unwrap();
        let t = zx_tape::Tape::from_bytes(&tzx, "t.tzx").unwrap();
        let hw: Vec<(u8, u8, u8)> = t.hardware().iter().map(|h| (h.hw_type, h.hw_id, h.info)).collect();
        assert!(hw.contains(&(3, 0, 1)) && hw.contains(&(4, 0, 1)) && hw.contains(&(4, 3, 0)), "{hw:?}");
        // Below the screen's end: tape only.
        std::fs::write(&src, asm.replace("org $5E00", "org $5A00")).unwrap();
        let p = Project::open(&dir).unwrap();
        let r = release(&p, &options(false), &|_| {}).unwrap();
        assert!(!r.files.iter().any(|f| f.name.ends_with(".dsk")));
        assert!(r.notes.iter().any(|n| n.contains("below $5B00")), "{:?}", r.notes);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
