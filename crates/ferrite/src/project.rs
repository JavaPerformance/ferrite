//! Game projects (`ferrite-game.toml`): building through the compilers'
//! driver (`zxc::project`, the one build path of the studio, the AI tools,
//! ferrite-games and zx-unit: asm sources with `include "file"` expanded, C
//! sources compiled, errors at the original files and lines, packaged by
//! zx-pack), quick builds for live reload and the memory patches between
//! two of them, and new projects from templates (the Game Kit when the
//! repository has it).

pub mod assets;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use zx_pack::include::normalise;
use zx_pack::{Manifest, ProjectFailure};
use zxc::project::ProjectBuild;

pub const MANIFEST: &str = "ferrite-game.toml";

/// A built program's memory image (for live reload).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    /// What the program loads (a C program's zero-initialised data is not
    /// part of it: its start-up clears that).
    pub chunks: Vec<(u16, Vec<u8>)>,
    pub symbols: Vec<(String, u16)>,
    pub entry: Option<u16>,
}

pub struct Built {
    /// Tapes, symbols and report (`project.output`), the program
    /// (`project.build`: assembler text, assembly, debug info).
    pub project: ProjectBuild,
    pub image: Image,
    /// Every file the build read (sources, binary blocks, loading screen).
    pub files: Vec<String>,
    pub millis: f64,
}

pub struct Project {
    /// The project directory and its manifest.
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl Project {
    /// Open the project whose manifest is `manifest` (or the directory
    /// holding one).
    pub fn open(path: &Path) -> Result<Project, String> {
        let file = if path.is_dir() { path.join(MANIFEST) } else { path.to_path_buf() };
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let manifest = Manifest::parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(Project { dir, manifest })
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.dir.join(MANIFEST)
    }

    pub fn path_of(&self, file: &str) -> PathBuf {
        self.dir.join(normalise(file))
    }

    pub fn read(&self, file: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.path_of(file))
    }

    fn build_with(&self, manifest: &Manifest) -> Result<Built, ProjectFailure> {
        self.build_reading(manifest, &|p| self.read(p))
    }

    /// [`Self::assemble`] with `file`'s contents replaced by `data` (an AI
    /// proposal's cost, before it is written).
    pub fn assemble_replacing(&self, file: &str, data: &[u8]) -> Result<Built, ProjectFailure> {
        let mut m = self.manifest.clone();
        m.compress = false;
        m.blocks.retain(|b| b.file.is_none());
        for b in &mut m.blocks {
            b.compress = Some(false);
        }
        m.screen = None;
        m.formats.clear();
        m.turbo = None;
        let file = normalise(file);
        self.build_reading(&m, &|p| if normalise(p) == file { Ok(data.to_vec()) } else { self.read(p) })
    }

    fn build_reading(&self, manifest: &Manifest, read: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Result<Built, ProjectFailure> {
        let t0 = Instant::now();
        let project = zxc::project::build_project_with(manifest, read, &zxc::project::lister(&self.dir))?;
        let image =
            Image { chunks: project.build.image(), symbols: project.output.symbols.clone(), entry: project.output.entry };
        let mut files = project.files.clone();
        for b in &self.manifest.blocks {
            if let Some(f) = &b.file {
                files.push(normalise(f));
            }
        }
        if let Some(s) = &self.manifest.screen {
            files.push(normalise(s));
        }
        Ok(Built { project, image, files, millis: t0.elapsed().as_secs_f64() * 1000.0 })
    }

    /// Build the project: tapes, image, debug info.
    pub fn build(&self) -> Result<Built, ProjectFailure> {
        self.build_with(&self.manifest)
    }

    /// [`Self::build`] with some files' contents given (project-relative
    /// paths): sources generated from an unsaved document, such as the map
    /// editor's Play from here. Nothing is written.
    pub fn build_replacing(&self, files: &HashMap<String, Vec<u8>>) -> Result<Built, ProjectFailure> {
        let files: HashMap<String, &Vec<u8>> = files.iter().map(|(k, v)| (normalise(k), v)).collect();
        self.build_reading(&self.manifest, &|p| match files.get(&normalise(p)) {
            Some(d) => Ok((*d).clone()),
            None => self.read(p),
        })
    }

    /// The same build of the program only, for live reload (the image,
    /// symbols and files): no compression (ZX0 is most of a build's
    /// time), no tapes, no binary blocks or loading screen.
    pub fn assemble(&self) -> Result<Built, ProjectFailure> {
        let mut m = self.manifest.clone();
        m.compress = false;
        m.blocks.retain(|b| b.file.is_none());
        for b in &mut m.blocks {
            b.compress = Some(false);
        }
        m.screen = None;
        m.formats.clear();
        m.turbo = None;
        self.build_with(&m)
    }

    /// Write the built files into `<project>/build/`: the tapes and
    /// `<output>.fdbg` (the debug info). Returns the directory and the
    /// names written.
    pub fn write_outputs(&self, b: &ProjectBuild) -> Result<(PathBuf, Vec<String>), String> {
        let dir = self.dir.join("build");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let fdbg = (format!("{}.fdbg", self.manifest.output_name()), b.fdbg().into_bytes());
        let mut names = Vec::new();
        for (name, data) in b.output.files.iter().map(|f| (&f.name, &f.data)).chain([(&fdbg.0, &fdbg.1)]) {
            let p = dir.join(name);
            std::fs::write(&p, data).map_err(|e| format!("{}: {e}", p.display()))?;
            names.push(name.clone());
        }
        // The generated bindings (build/include/kit.h, ...), for editors
        // and readers; the build itself serves them from memory.
        for (path, text) in &b.generated {
            let p = self.dir.join(path);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
            names.push(path.strip_prefix("build/").unwrap_or(path).to_string());
        }
        Ok((dir, names))
    }
}

/// `ferrite --test-project DIR`: the project's unit tests, as text on
/// stdout. Exit code 0 all passed, 1 a test failed, 2 no build.
pub fn run_tests_cli(path: &Path, filter: Option<String>, update_snapshots: bool, measure: bool, write_costs: bool) -> std::process::ExitCode {
    use std::process::ExitCode;
    let dir = if path.is_file() { path.parent().map(Path::to_path_buf).unwrap_or_default() } else { path.to_path_buf() };
    if !dir.join(MANIFEST).is_file() {
        eprintln!("{}: no {MANIFEST} here (a game project's folder)", dir.display());
        return ExitCode::from(2);
    }
    let opts = zx_unit::Options { filter, update_snapshots, ..Default::default() };
    let project = zx_unit::DirProject::new(&dir);
    let report = zx_unit::run_project(&project, &opts);
    print!("{}", report.text(usize::MAX));
    if measure && report.build_error.is_none() {
        let files = zx_unit::Program::build(&project).ok().and_then(|p| p.project.map(|b| b.files)).unwrap_or_default();
        let m = zx_unit::measure::measure(&project, &report, &files);
        print!("\ncosts:\n{}", zx_unit::measure::text(&m));
        if write_costs {
            for f in files {
                let mine: Vec<&zx_unit::measure::Measured> = m.iter().filter(|x| x.file == f).collect();
                if !mine.iter().any(|x| x.rewrite()) {
                    continue;
                }
                let p = dir.join(&f);
                let Ok(text) = std::fs::read_to_string(&p) else { continue };
                let (new, changed) = zx_unit::measure::write_back(&text, &mine);
                if !changed.is_empty() {
                    if let Err(e) = std::fs::write(&p, new) {
                        eprintln!("{}: {e}", p.display());
                        return ExitCode::from(2);
                    }
                    println!("wrote the cost of {} into {f}", changed.join(", "));
                }
            }
        }
    }
    if report.build_error.is_some() {
        ExitCode::from(2)
    } else if report.ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The bytes of `new` that differ from `old` (or were not in it), as runs
/// to write into memory.
pub fn patches(old: &Image, new: &Image) -> Vec<(u16, Vec<u8>)> {
    let mut before: HashMap<u16, u8> = HashMap::new();
    for (a, b) in &old.chunks {
        for (i, &v) in b.iter().enumerate() {
            before.insert(a.wrapping_add(i as u16), v);
        }
    }
    let mut out: Vec<(u16, Vec<u8>)> = Vec::new();
    for (a, b) in &new.chunks {
        for (i, &v) in b.iter().enumerate() {
            let addr = a.wrapping_add(i as u16);
            if before.get(&addr) == Some(&v) {
                continue;
            }
            match out.last_mut() {
                Some((s, run)) if s.wrapping_add(run.len() as u16) == addr && run.len() < 0xFFFF => run.push(v),
                _ => out.push((addr, vec![v])),
            }
        }
    }
    out
}

/// Modification times of the project's files (for live reload).
pub fn stamps(dir: &Path, files: &[String]) -> Vec<(String, Option<SystemTime>)> {
    files.iter().map(|f| (f.clone(), std::fs::metadata(dir.join(f)).and_then(|m| m.modified()).ok())).collect()
}

/// Templates for new projects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    /// A small self-contained program.
    Minimal,
    /// The Ferrite Game Kit demo, with a copy of the kit.
    GameKit,
    /// The Game Kit demo in C (through the generated kit.h).
    KitC,
    /// The Game Kit demo in BASIC (through the generated kit.bas).
    KitBasic,
    /// A template of the gallery (`templates.rs`, U3) in a language.
    Gallery(crate::templates::Pick),
}

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/kit_files.rs"));
}

/// The Game Kit built into Ferrite (build.rs): (path in the kit, contents).
pub fn kit_files() -> &'static [(&'static str, &'static [u8])] {
    embedded::KIT_FILES
}

fn kit_file(path: &str) -> Option<&'static [u8]> {
    kit_files().iter().find(|(p, _)| *p == path).map(|(_, d)| *d)
}

/// The Kit templates can be made (the Kit is built in).
pub fn kit_available() -> bool {
    kit_file("core.asm").is_some() && kit_file("demo/main.asm").is_some()
}

/// The generated sources (`gen/`) of the Game Kit games in this repository,
/// by project name: they are not kept with the sources.
pub(crate) fn known_generated(name: &str) -> Option<std::collections::HashMap<String, Vec<u8>>> {
    match name {
        "kitdemo" | "kitdemoc" | "kitdemob" => Some(ferrite_games::demo::assets()),
        "swarm" => Some(ferrite_games::swarm::assets()),
        "rooms" => Some(ferrite_games::rooms::assets()),
        "glimmer" => Some(ferrite_games::showcase::assets()),
        _ => None,
    }
}

/// A Kit game of this repository opened without its `gen/` (the demos,
/// Swarm): write the generated files it lacks. Returns how many were
/// written (0 for other projects; existing files are kept).
pub fn ensure_generated(dir: &Path, name: &str) -> Result<usize, String> {
    let Some(files) = known_generated(name) else { return Ok(0) };
    let mut n = 0;
    for (path, data) in files {
        let p = dir.join(&path);
        if p.exists() {
            continue;
        }
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&p, data).map_err(|e| format!("{}: {e}", p.display()))?;
        n += 1;
    }
    Ok(n)
}

/// The `name` of a manifest file, read without opening the project.
pub fn manifest_name(manifest: &Path) -> Option<String> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let v: toml::Value = toml::from_str(&text).ok()?;
    v.get("name")?.as_str().map(str::to_string)
}

/// The Game Kit's sources in this repository, when present (tests; the
/// templates use the built-in copy, [`kit_files`]).
#[cfg(test)]
pub fn kit_dir() -> Option<PathBuf> {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/kit");
    (d.join("demo").join(MANIFEST).is_file()).then(|| d.canonicalize().unwrap_or(d))
}

const MINIMAL_MANIFEST: &str = r#"# A Ferrite game project (zx-pack): Tools > Game project builds it.
name     = "NAME"
title    = "TITLE"
author   = ""
year     = 2026
model    = "48k"
source   = "main.asm"
formats  = ["tap", "tzx"]
turbo    = "3x"
stripes  = true
compress = true
border   = 0
paper    = 0
ink      = 7
entry    = "start"
"#;

const MINIMAL_SOURCE: &str = r#"; A minimal Spectrum program: a message and a bar that moves with the
; keys O and P. Edit and save with live reload on to see it change in the
; running machine.

        org $8000
start:  ld a,2
        call $1601              ; CHAN-OPEN: print to the upper screen
        ld hl,message
.print: ld a,(hl)
        or a
        jr z,.done
        rst $10
        inc hl
        jr .print
.done:
main:   halt
        call draw
        ld bc,$dffe             ; keys Y U I O P
        in a,(c)
        bit 1,a                 ; O
        jr nz,.right
        ld a,(xpos)
        or a
        jr z,.right
        dec a
        ld (xpos),a
.right: ld bc,$dffe
        in a,(c)
        bit 0,a                 ; P
        jr nz,main
        ld a,(xpos)
        cp 31
        jr z,main
        inc a
        ld (xpos),a
        jr main

; The bar: row 12 of the attributes, colour `barcol` at xpos.
draw:   ld hl,$5800+12*32
        ld b,32
        ld a,(xpos)
        ld c,a
.cell:  ld a,32
        sub b
        cp c
        ld a,barcol
        jr z,.set
        ld a,$07
.set:   ld (hl),a
        inc hl
        djnz .cell
        ret

barcol  equ $50                 ; bright red paper
xpos:   db 15
message:
        db "Hello from TITLE!", 13, 13
        db "O / P move the bar.", 0
        end start
"#;

/// The longest program name on tape: a Spectrum tape header holds 10
/// characters (it is what `LOAD ""` prints as "Program: ...").
pub const NAME_MAX: usize = 10;

/// Why `name` cannot be a project's (tape) name, if it cannot.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Give the game a name".into());
    }
    if name.trim() != name {
        return Err("No spaces at the start or the end".into());
    }
    if let Some(c) = name.chars().find(|c| !(c.is_ascii_alphanumeric() || " -_".contains(*c))) {
        return Err(format!("\"{c}\" cannot be used: letters, digits, spaces, - and _ only"));
    }
    let n = name.chars().count();
    if n > NAME_MAX {
        return Err(format!("{n} characters: a Spectrum tape name holds at most {NAME_MAX}"));
    }
    Ok(())
}

/// A name that passes [`check_name`], as close to `name` as it can be:
/// unusable characters go; too long, the words are run together with a
/// vowel or two dropped ("My First Game" -> "MyFrstGame"), or the last
/// words go, or the first word loses vowels and is cut.
pub fn suggest_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || " -_".contains(*c)).collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    let joined = words.join(" ");
    if joined.is_empty() {
        return "game".into();
    }
    if joined.chars().count() <= NAME_MAX {
        return joined;
    }
    // Vowels that do not start a word (or a part after '-' / '_') go, from
    // the left, until `limit` is reached or `max` are gone.
    let squeeze = |text: &[&str], max: usize| -> String {
        let mut chars: Vec<(char, bool)> = Vec::new();
        for w in text {
            let b = w.as_bytes();
            for (i, c) in w.chars().enumerate() {
                chars.push((c, i == 0 || b[i - 1] == b'-' || b[i - 1] == b'_'));
            }
        }
        let mut dropped = 0;
        while chars.len() > NAME_MAX && dropped < max {
            match chars.iter().position(|(c, start)| !start && "aeiouAEIOU".contains(*c)) {
                Some(i) => {
                    chars.remove(i);
                    dropped += 1;
                }
                None => break,
            }
        }
        chars.into_iter().map(|(c, _)| c).collect()
    };
    let run_together = squeeze(&words, 2);
    if run_together.chars().count() <= NAME_MAX {
        return run_together;
    }
    for n in (1..words.len()).rev() {
        let fewer = words[..n].join(" ");
        if fewer.chars().count() <= NAME_MAX {
            return fewer;
        }
    }
    let first: String = squeeze(&words[..1], usize::MAX).chars().take(NAME_MAX).collect();
    first.trim_matches(['-', '_']).to_string()
}

/// A project's folder (and output file) name: lower case, spaces as '-'.
pub fn folder_name(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() { '-' } else { c.to_ascii_lowercase() })
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if s.is_empty() { "game".into() } else { s }
}

/// Where new projects go by default: `~/ferrite-games`.
pub fn games_dir() -> PathBuf {
    directories::UserDirs::new()
        .map(|u| u.home_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ferrite-games")
}

/// A folder the new project can go into: missing, or empty.
pub fn check_location(dir: &Path) -> Result<(), String> {
    if dir.join(MANIFEST).exists() {
        return Err(format!("{} already has a project (use Open)", dir.display()));
    }
    if dir.is_file() {
        return Err(format!("{} is a file", dir.display()));
    }
    if let Ok(mut entries) = std::fs::read_dir(dir)
        && entries.next().is_some()
    {
        return Err(format!("{} is not empty: choose a new folder", dir.display()));
    }
    Ok(())
}

/// Create a project in `dir` (made if needed), named after the folder;
/// returns the manifest path.
#[cfg(test)]
pub fn create(dir: &Path, template: Template) -> Result<PathBuf, String> {
    let name: String = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "game".into())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(NAME_MAX)
        .collect();
    let name = if name.is_empty() { "game".to_string() } else { name.to_lowercase() };
    create_named(dir, &name, template, zx_pack::Target::Spectrum48k)
}

/// Create a project called `name` (see [`check_name`]) for `model` in
/// `dir` (made if needed); returns the manifest path.
pub fn create_named(dir: &Path, name: &str, template: Template, model: zx_pack::Target) -> Result<PathBuf, String> {
    check_name(name)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let manifest = dir.join(MANIFEST);
    if manifest.exists() {
        return Err(format!("{} already has a project", dir.display()));
    }
    let output = folder_name(name);
    let model_id = if model == zx_pack::Target::Spectrum128k { "128k" } else { "48k" };
    // The manifest's name, output, title and model lines for this project.
    let fix_manifest = |text: &str, title: &str| -> String {
        let key = |l: &str, k: &str| {
            let t = l.trim_start();
            t.starts_with(k) && t[k.len()..].trim_start().starts_with('=')
        };
        let mut out = Vec::new();
        for l in text.lines() {
            if key(l, "name") {
                out.push(format!("name     = \"{name}\""));
                if output != name {
                    out.push(format!("output   = \"{output}\""));
                }
            } else if key(l, "output") {
            } else if key(l, "title") {
                out.push(format!("title    = \"{title}\""));
            } else if key(l, "model") {
                out.push(format!("model    = \"{model_id}\""));
            } else {
                out.push(l.to_string());
            }
        }
        out.join("\n") + "\n"
    };
    let write = |p: &Path, data: &[u8]| -> Result<(), String> {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(p, data).map_err(|e| format!("{}: {e}", p.display()))
    };
    match template {
        Template::Gallery(pick) => return crate::templates::create(dir, name, pick, model),
        Template::Minimal => {
            let title = format!("{}{}", name[..1].to_uppercase(), &name[1..]);
            write(&manifest, fix_manifest(MINIMAL_MANIFEST, &title).as_bytes())?;
            write(&dir.join("main.asm"), MINIMAL_SOURCE.replace("TITLE", &title).as_bytes())?;
        }
        Template::GameKit | Template::KitC | Template::KitBasic => {
            if !kit_available() {
                return Err("this build of Ferrite has no Game Kit".into());
            }
            // The kit's sources go into kit/, its unit tests into tests/.
            for (path, data) in kit_files() {
                if !path.contains('/') {
                    write(&dir.join("kit").join(path), data)?;
                }
            }
            if let Some(data) = kit_file("tests/kit.toml") {
                write(&dir.join("tests/kit.toml"), data)?;
            }
            let text = |p: &str| -> Result<String, String> {
                kit_file(p).map(|d| String::from_utf8_lossy(d).into_owned()).ok_or_else(|| format!("the Game Kit lacks {p}"))
            };
            let demo = match template {
                Template::KitC => "demo-c",
                Template::KitBasic => "demo-bas",
                _ => "demo",
            };
            if template == Template::GameKit {
                // The demo includes the kit from its parent folder; here from kit/.
                write(&dir.join("main.asm"), text("demo/main.asm")?.replace("include \"../", "include \"kit/").as_bytes())?;
            } else {
                for (path, data) in kit_files() {
                    if let Some(f) = path.strip_prefix(&format!("{demo}/"))
                        && f != MANIFEST
                    {
                        write(&dir.join(f), data)?;
                    }
                }
            }
            // The [kit] section points at the kit's folder: kit/ here.
            let m = text(&format!("{demo}/{MANIFEST}"))?
                .lines()
                .map(|l| {
                    let t = l.trim_start();
                    if t.starts_with("path") && t[4..].trim_start().starts_with('=') { "path    = \"kit\"" } else { l }
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
            write(&manifest, fix_manifest(&m, name).as_bytes())?;
            // Generated assets (font, sprites, note tables) the demo includes.
            for (path, data) in ferrite_games::demo::assets() {
                write(&dir.join(&path), &data)?;
            }
        }
    }
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferrite-project-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn minimal_project_builds_and_patches() {
        let dir = temp("minimal");
        let m = create(&dir.join("demo"), Template::Minimal).unwrap();
        let p = Project::open(&m).unwrap();
        let b = p.build().unwrap_or_else(|f| panic!("{} {:?}", f.message, f.errors));
        assert!(b.project.output.file("demo.tap").is_some() && b.project.output.file("demo.tzx").is_some());
        assert_eq!(b.image.entry, Some(0x8000));
        assert!(b.files.contains(&"main.asm".to_string()));
        // Live reload: change the bar colour; only that byte differs.
        let src = std::fs::read_to_string(dir.join("demo/main.asm")).unwrap();
        std::fs::write(dir.join("demo/main.asm"), src.replace("barcol  equ $50", "barcol  equ $60")).unwrap();
        let img2 = p.assemble().unwrap().image;
        let d = patches(&b.image, &img2);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].1, vec![0x60]);
        // An error points at its file and line.
        std::fs::write(dir.join("demo/main.asm"), src.replace("djnz .cell", "djnz .nowhere")).unwrap();
        let f = p.build().err().expect("an error");
        assert_eq!(f.errors[0].file, "main.asm");
        assert_eq!(f.errors[0].line, src.lines().position(|l| l.contains("djnz .cell")).unwrap() + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn includes_map_to_their_files() {
        let dir = temp("inc");
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        std::fs::write(dir.join(MANIFEST), "name = \"inc\"\nsource = \"main.asm\"\nformats = [\"tap\"]\n").unwrap();
        std::fs::write(dir.join("main.asm"), "  org $8000\n  include \"lib/a.asm\"\n  ret\n").unwrap();
        std::fs::write(dir.join("lib/a.asm"), "  nop\n  include \"../lib/b.asm\"\n").unwrap();
        std::fs::write(dir.join("lib/b.asm"), "  ld a,1\n  bogus x\n").unwrap();
        let p = Project::open(&dir).unwrap();
        let f = p.build().err().unwrap();
        assert_eq!(
            f.errors[0],
            zx_pack::SourceError {
                file: "lib/b.asm".into(),
                line: 2,
                column: f.errors[0].column,
                message: f.errors[0].message.clone()
            }
        );
        std::fs::write(dir.join("lib/b.asm"), "  ld a,1\n").unwrap();
        let b = p.build().unwrap();
        assert_eq!(b.image.chunks[0].1, vec![0x00, 0x3E, 0x01, 0xC9]);
        assert_eq!(b.files, vec!["main.asm", "lib/a.asm", "lib/b.asm"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A C project builds the same way: its image (without the
    /// zero-initialised data) and entry, the `.fdbg` next to the tapes,
    /// live reload patches, errors at their C line.
    #[test]
    fn c_project_builds_and_patches() {
        let dir = temp("c");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST), "name = \"cgame\"\nsource = \"main.c\"\nformats = [\"tap\"]\n\n[compile]\nopt = \"debug\"\n")
            .unwrap();
        let src = "int count;\nint step = 3;\n\nint main(void)\n{\n    count = count + step;\n    return count;\n}\n";
        std::fs::write(dir.join("main.c"), src).unwrap();
        let p = Project::open(&dir).unwrap();
        let b = p.build().unwrap_or_else(|f| panic!("{f}"));
        let pb = &b.project.build;
        assert!(pb.symbol("__zxc_start").is_some());
        assert_eq!(b.image.entry, pb.symbol("__zxc_start"));
        assert_eq!(b.project.output.entry, b.image.entry);
        assert_eq!(b.image.chunks, pb.image());
        let count = pb.symbol("_count").unwrap() as u32;
        assert!(!b.image.chunks.iter().any(|(a, d)| (*a as u32..*a as u32 + d.len() as u32).contains(&count)));
        assert!(b.image.symbols.iter().any(|(n, _)| n == "_main"));
        assert_eq!(b.files, ["main.c"]);
        let (out, names) = p.write_outputs(&b.project).unwrap();
        assert_eq!(names, ["cgame.tap", "cgame.fdbg"]);
        assert!(std::fs::read_to_string(out.join("cgame.fdbg")).unwrap().contains("main.c"));
        // Live reload: another initial value, one byte.
        std::fs::write(dir.join("main.c"), src.replace("step = 3", "step = 5")).unwrap();
        let img2 = p.assemble().unwrap().image;
        assert_eq!(patches(&b.image, &img2), [(pb.symbol("_step").unwrap(), vec![5])]);
        // An error points at its C line.
        std::fs::write(dir.join("main.c"), src.replace("count + step", "count +")).unwrap();
        let f = p.build().err().expect("an error");
        assert_eq!((f.errors[0].file.as_str(), f.errors[0].line), ("main.c", 6), "{f}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A BASIC project (a BASIC main with a BASIC source) builds, writes
    /// its `.fdbg` with the BASIC files, live reload patches a changed
    /// initial value, and an error points at its BASIC line.
    #[test]
    fn basic_project_builds_and_patches() {
        let dir = temp("bas");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(MANIFEST),
            "name = \"bgame\"\nsource = \"main.bas\"\nsources = [\"util.bas\"]\nformats = [\"tap\"]\n",
        )
        .unwrap();
        let src = "DIM base AS UByte = 3\nDIM total AS UInteger\ntotal = triple(base)\nPRINT total\n";
        std::fs::write(dir.join("main.bas"), src).unwrap();
        std::fs::write(dir.join("util.bas"), "FUNCTION triple(x AS UByte) AS UInteger\n    RETURN x * 3\nEND FUNCTION\n").unwrap();
        let p = Project::open(&dir).unwrap();
        let b = p.build().unwrap_or_else(|f| panic!("{f}"));
        let pb = &b.project.build;
        assert_eq!(b.image.entry, pb.symbol("__zxc_start"));
        assert!(b.files.iter().any(|f| f == "main.bas") && b.files.iter().any(|f| f == "util.bas"), "{:?}", b.files);
        let (out, names) = p.write_outputs(&b.project).unwrap();
        assert_eq!(names, ["bgame.tap", "bgame.fdbg"]);
        let fdbg = std::fs::read_to_string(out.join("bgame.fdbg")).unwrap();
        assert!(fdbg.contains("main.bas") && fdbg.contains("util.bas"));
        // Live reload: another initial value, one byte.
        std::fs::write(dir.join("main.bas"), src.replace("= 3", "= 5")).unwrap();
        let img2 = p.assemble().unwrap().image;
        assert_eq!(patches(&b.image, &img2), [(pb.symbol("_base").unwrap(), vec![5])]);
        // An error points at its BASIC line.
        std::fs::write(dir.join("util.bas"), "FUNCTION triple(x AS UByte) AS UInteger\n    RETURN x *\nEND FUNCTION\n").unwrap();
        let f = p.build().err().expect("an error");
        assert_eq!((f.errors[0].file.as_str(), f.errors[0].line), ("util.bas", 2), "{f}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_names_fit_a_tape_header() {
        assert!(check_name("Snake").is_ok());
        assert!(check_name("My Game 2").is_ok());
        assert!(check_name("pip_quest-").is_ok());
        assert!(check_name("").is_err());
        assert!(check_name(" Snake").is_err());
        let e = check_name("Glimmerwood").unwrap_err();
        assert!(e.contains("11 characters") && e.contains("10"), "{e}");
        assert!(check_name("bad/name").unwrap_err().contains('/'));
        assert!(check_name("Ünïcode").is_err());
        // Suggestions keep what they can and always pass.
        assert_eq!(suggest_name("Snake"), "Snake");
        assert_eq!(suggest_name("  Pip's   Quest! "), "Pips Quest");
        assert_eq!(suggest_name("My First Game"), "MyFrstGame");
        assert_eq!(suggest_name("Glimmerwood"), "Glmmerwood");
        assert_eq!(suggest_name("!!!"), "game");
        assert_eq!(suggest_name("Glimmerwood Returns"), "Glmmerwood");
        assert_eq!(suggest_name("The Great Escape"), "The Great");
        for n in [
            "Supercalifragilistic",
            "The Great Escape From Space",
            "xyzzyxyzzyxyzzy",
            "a-b-c-d-e-f-g-h",
            "Ünïcode Gämé",
        ] {
            let s = suggest_name(n);
            assert!(check_name(&s).is_ok(), "{n:?} -> {s:?}: {:?}", check_name(&s));
        }
        assert_eq!(folder_name("My Game 2"), "my-game-2");
        assert!(games_dir().ends_with("ferrite-games"));
    }

    /// A project with a name and a model: the manifest says so, the
    /// files are named after the folder, it builds.
    #[test]
    fn named_project_for_the_128k() {
        let dir = temp("named");
        let m =
            create_named(&dir.join("my-game"), "My Game", Template::Minimal, zx_pack::Target::Spectrum128k).unwrap();
        let p = Project::open(&m).unwrap();
        assert_eq!(p.manifest.name, "My Game");
        assert_eq!(p.manifest.title.as_deref(), Some("My Game"));
        assert_eq!(p.manifest.model, zx_pack::Target::Spectrum128k);
        assert_eq!(p.manifest.output_name(), "my-game");
        let b = p.build().unwrap_or_else(|f| panic!("{} {:?}", f.message, f.errors));
        assert!(b.project.output.file("my-game.tap").is_some());
        // The folder now has a project; a non-empty one is refused too.
        assert!(check_location(&dir.join("my-game")).unwrap_err().contains("already has a project"));
        assert!(create_named(&dir.join("my-game"), "Again", Template::Minimal, zx_pack::Target::Spectrum48k).is_err());
        std::fs::create_dir_all(dir.join("full")).unwrap();
        std::fs::write(dir.join("full/x.txt"), "x").unwrap();
        assert!(check_location(&dir.join("full")).unwrap_err().contains("not empty"));
        assert!(check_location(&dir.join("fresh")).is_ok());
        assert!(
            create_named(&dir.join("bad"), "Far Too Long A Name", Template::Minimal, zx_pack::Target::Spectrum48k)
                .is_err()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn game_kit_template_builds() {
        if kit_dir().is_none() {
            eprintln!("no Game Kit in this repository; skipped");
            return;
        }
        let dir = temp("kit");
        let m = create(&dir.join("mygame"), Template::GameKit).unwrap();
        let p = Project::open(&m).unwrap();
        let b = p.build().unwrap_or_else(|f| panic!("{} {:?}", f.message, f.errors.first()));
        assert!(b.project.output.file("mygame.tap").is_some());
        assert!(b.files.iter().any(|f| f == "kit/core.asm"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// U1-6: the C and BASIC Kit templates, from the Kit built into the
    /// binary (no repository path at run time).
    #[test]
    fn kit_templates_in_c_and_basic_build() {
        assert!(kit_available(), "build.rs embeds games/kit");
        for (t, src) in [(Template::KitC, "main.c"), (Template::KitBasic, "main.bas")] {
            let dir = temp(&format!("kit-{t:?}"));
            let m = create(&dir.join("mygame"), t).unwrap();
            assert!(dir.join("mygame").join(src).is_file() && dir.join("mygame/kit/core.asm").is_file());
            let text = std::fs::read_to_string(&m).unwrap();
            assert!(text.contains("path    = \"kit\""), "{text}");
            let p = Project::open(&m).unwrap();
            let b = p.build().unwrap_or_else(|f| panic!("{t:?}: {} {:?}", f.message, f.errors.first()));
            assert!(b.project.output.file("mygame.tap").is_some());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    fn copy_tree(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let (p, q) = (e.path(), to.join(e.file_name()));
            if p.is_dir() {
                if e.file_name() != "gen" {
                    copy_tree(&p, &q);
                }
            } else {
                std::fs::copy(&p, &q).unwrap();
            }
        }
    }

    /// U1-6: the repository's Kit demos and Swarm come without gen/;
    /// opening one makes it (here on copies: tests never write into the
    /// repository), and then it builds.
    #[test]
    fn kit_games_get_their_gen_folder() {
        let Some(kit) = kit_dir() else { return };
        let root = temp("gen");
        copy_tree(&kit, &root.join("kit"));
        for (sub, name) in [("kit/demo", "kitdemo"), ("kit/demo-c", "kitdemoc"), ("kit/demo-bas", "kitdemob")] {
            let dir = root.join(sub);
            assert_eq!(manifest_name(&dir.join(MANIFEST)).as_deref(), Some(name));
            assert!(ensure_generated(&dir, name).unwrap() > 0, "{sub}");
            assert_eq!(ensure_generated(&dir, name).unwrap(), 0, "kept");
            let p = Project::open(&dir.join(MANIFEST)).unwrap();
            p.build().unwrap_or_else(|f| panic!("{sub}: {} {:?}", f.message, f.errors.first()));
        }
        let swarm = kit.join("../swarm");
        if swarm.join(MANIFEST).is_file() {
            copy_tree(&swarm, &root.join("swarm"));
            assert!(ensure_generated(&root.join("swarm"), "swarm").unwrap() > 0);
            assert!(root.join("swarm/gen/sprites.asm").is_file());
        }
        assert_eq!(ensure_generated(&root, "someone-elses-game").unwrap(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `--measure --write-costs`: the tests' T-states written into the
    /// `;@ cost` of a routine without one and of one whose cost is wrong.
    #[test]
    fn measured_costs_are_written_back() {
        let dir = temp("measure");
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::write(dir.join(MANIFEST), "name = \"m\"\nsource = \"main.asm\"\n").unwrap();
        let main = "        org $8000\n;@ twice(A=x:u8) -> A=y:u8\n;@   clobbers F\n;@   cost 3\ntwice:  add a,a\n        ret\n\
                    ;@ zero() -> A=z:u8\nzero:   xor a\n        ret\n";
        std::fs::write(dir.join("main.asm"), main).unwrap();
        std::fs::write(
            dir.join("tests/t.toml"),
            "[[test]]\nname = \"twice\"\nroutine = \"twice\"\nargs = { x = 4 }\nexpect = { A = 8 }\n\n[[test]]\nname = \"zero\"\nroutine = \"zero\"\n",
        )
        .unwrap();
        let code = run_tests_cli(&dir, None, false, true, true);
        assert_eq!(code, std::process::ExitCode::SUCCESS);
        let text = std::fs::read_to_string(dir.join("main.asm")).unwrap();
        assert!(!text.contains(";@   cost 3\n") && text.contains(";@   clobbers F\n;@   cost 14\n"), "{text}");
        assert!(text.contains(";@ zero() -> A=z:u8\n;@   cost 14\nzero:"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
