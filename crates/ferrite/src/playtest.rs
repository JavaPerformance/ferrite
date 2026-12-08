//! The robot playtester in the studio (docs/studio/S5.md): what to play
//! (a project's build with its symbols, image and K4 world, or any tape
//! or snapshot), sessions on a background thread for the Playtest tab,
//! and `ferrite --playtest PATH` for overnight runs. Everything stays in
//! local files.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use zx::Model;
use zx_playtest::policy::Policy;
use zx_playtest::session::{Config, Phase, Progress, Session};
use zx_playtest::target::Target;

use crate::project::{MANIFEST, Project};

/// A game ready to playtest.
pub struct Loaded {
    pub target: Target,
    /// Where results go unless told otherwise.
    pub out: PathBuf,
    /// Warnings (no world found, built without symbols...).
    pub notes: Vec<String>,
}

fn model_of(m: zx_pack::Machine) -> Model {
    use zx_pack::Machine as M;
    match m {
        M::Spectrum16k => Model::Spectrum16k,
        M::Spectrum48k => Model::Spectrum48k,
        M::Spectrum128k => Model::Spectrum128k,
        M::SpectrumPlus2 => Model::SpectrumPlus2,
        M::SpectrumPlus2A => Model::SpectrumPlus2A,
        M::SpectrumPlus3 => Model::SpectrumPlus3,
        M::Pentagon128 => Model::Pentagon128,
        M::TimexTc2048 => Model::TimexTc2048,
    }
}

/// A K4 map document of the project with a map named "world".
fn find_world(dir: &Path) -> Option<(zx_assets::model::Document, zx_assets::map::MapItem)> {
    for d in [dir.to_path_buf(), dir.join("gfx"), dir.join("assets")] {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "zxa")).collect();
        files.sort();
        for f in files {
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            let Ok(doc) = zx_assets::text::parse(&text) else { continue };
            if let Ok(map) = zx_assets::map::MapItem::find(&doc, "world") {
                return Some((doc, map));
            }
        }
    }
    None
}

/// What `path` is: a project folder (or its manifest), built in memory
/// (nothing is written into the project), or a tape or snapshot.
pub fn load(path: &Path) -> Result<Loaded, String> {
    let dir = if path.is_file() && path.file_name().is_some_and(|n| n == MANIFEST) { path.parent().unwrap_or(path).to_path_buf() } else { path.to_path_buf() };
    if dir.is_dir() {
        if !dir.join(MANIFEST).is_file() {
            return Err(format!("{}: no {MANIFEST} here (a game project's folder), and not a tape or snapshot", dir.display()));
        }
        let p = Project::open(&dir)?;
        let generated = crate::project::known_generated(&p.manifest.name).unwrap_or_default();
        let built = p.build_replacing(&generated).map_err(|e| format!("{}: the build failed: {e}", dir.display()))?;
        let files = &built.project.output.files;
        let file = files
            .iter()
            .find(|f| f.name.ends_with(".tap"))
            .or_else(|| files.iter().find(|f| f.name.ends_with(".tzx")))
            .ok_or_else(|| format!("{}: the build made no tape (formats = [\"tap\"] in {MANIFEST})", dir.display()))?;
        let title = p.manifest.title.clone().unwrap_or_else(|| p.manifest.name.clone());
        let mut t = Target::build(&title, &file.name, file.data.clone(), built.image.symbols.clone(), built.image.chunks.clone());
        t.machines = p.manifest.machines().into_iter().map(model_of).collect();
        let mut notes = Vec::new();
        if t.sym("room_cur").is_some() {
            match find_world(&dir) {
                Some((doc, map)) => t = t.with_world(&doc, &map),
                None => notes.push("The game has room_cur but no map named \"world\" was found: rooms are not tracked".into()),
            }
        }
        return Ok(Loaded { target: t, out: dir.join("build").join("playtest"), notes });
    }
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "game.tap".into());
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "game".into());
    let t = Target::file(&stem, &file_name, data);
    let out = std::env::current_dir().unwrap_or_default().join(format!("{stem}-playtest"));
    Ok(Loaded { target: t, out, notes: Vec::new() })
}

/// "48k,128k" → models.
pub fn parse_machines(s: &str) -> Result<Vec<Model>, String> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(|x| Model::from_id(&x.to_ascii_lowercase()).ok_or_else(|| format!("unknown machine {x:?} (48k, 128k, plus2, plus2a, plus3, pentagon, 16k, tc2048)")))
        .collect()
}

/// "random,explorer" → policies.
pub fn parse_policies(s: &str) -> Result<Vec<Policy>, String> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(|x| Policy::from_id(&x.to_ascii_lowercase()).ok_or_else(|| format!("unknown policy {x:?} (random, joystick, explorer, kit)")))
        .collect()
}

/// The policies that suit the game: the Kit policy only for Kit games.
pub fn default_policies(t: &Target) -> Vec<Policy> {
    let kit = t.sym("in_keys").is_some() || t.sym("fr_stats").is_some();
    Policy::ALL.into_iter().filter(|p| *p != Policy::Kit || kit).collect()
}

/// A session's own folder under `out`: the time it started.
pub fn session_dir(out: &Path) -> PathBuf {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    // UTC, as yyyy-mm-dd-hhmmss.
    let days = secs / 86400;
    let (y, mo, d) = civil(days as i64);
    let s = secs % 86400;
    out.join(format!("{y:04}-{mo:02}-{d:02}-{:02}{:02}{:02}", s / 3600, s / 60 % 60, s % 60))
}

fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// What the Playtest tab asks for (empty lists: what suits the game).
#[derive(Clone, Debug)]
pub struct Ask {
    pub runs: usize,
    pub minutes: f64,
    pub machines: Vec<Model>,
    pub policies: Vec<Policy>,
    pub seed: u64,
    pub threads: usize,
}

/// A session running on a background thread (the Playtest tab): the
/// game is built or read there too.
pub struct Job {
    pub progress: Arc<Mutex<Progress>>,
    pub cancel: Arc<AtomicBool>,
    /// The session and its folder.
    pub result: Arc<Mutex<Option<Result<(Session, PathBuf), String>>>>,
    /// "Rooms (rooms.tap)", once loaded.
    pub game: Arc<Mutex<Option<String>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Job {
    pub fn start(path: PathBuf, ask: Ask) -> Job {
        let progress = Arc::new(Mutex::new(Progress { phase: Phase::Loading, done: 0, total: 0, findings: 0, last: String::new() }));
        let cancel = Arc::new(AtomicBool::new(false));
        let result = Arc::new(Mutex::new(None));
        let game = Arc::new(Mutex::new(None));
        let (p, c, r, g) = (progress.clone(), cancel.clone(), result.clone(), game.clone());
        let handle = std::thread::Builder::new()
            .name("playtest".into())
            .spawn(move || {
                let res = (|| {
                    let l = load(&path)?;
                    let t = l.target;
                    *g.lock().unwrap() = Some(format!("{} ({})", t.name, t.file_name));
                    let machines = if ask.machines.is_empty() { t.machines.clone() } else { ask.machines.clone() };
                    let policies = if ask.policies.is_empty() { default_policies(&t) } else { ask.policies.clone() };
                    let cfg = Config { runs: ask.runs.max(1), minutes: ask.minutes, machines, policies, seed: ask.seed, threads: ask.threads, examples: 3 };
                    let dir = session_dir(&l.out);
                    let mut s = zx_playtest::session::play(&t, &cfg, &dir, &|pr| *p.lock().unwrap() = pr, &c)?;
                    s.notes.extend(l.notes);
                    Ok((s, dir))
                })();
                *r.lock().unwrap() = Some(res);
            })
            .ok();
        Job { progress, cancel, result, game, handle }
    }

    pub fn finished(&self) -> bool {
        self.result.lock().unwrap().is_some()
    }

    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The result, once (joins the thread).
    pub fn take(&mut self) -> Option<Result<(Session, PathBuf), String>> {
        let r = self.result.lock().unwrap().take()?;
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        Some(r)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Earlier sessions in `out` (newest first): (folder, findings.json).
pub fn sessions_in(out: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(out)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.join("findings.json").is_file()).collect())
        .unwrap_or_default();
    v.sort();
    v.reverse();
    v
}

/// What `--playtest` was given.
pub struct CliArgs {
    pub path: PathBuf,
    pub runs: usize,
    pub minutes: f64,
    pub out: Option<PathBuf>,
    pub machines: Option<String>,
    pub policies: Option<String>,
    pub seed: u64,
    pub threads: usize,
}

/// `ferrite --playtest PATH`: play the game N times per machine, write
/// findings.json, report.md, report.html, the pictures and the replays
/// into the out folder. Exit code 0 nothing serious found, 1 errors
/// found, 2 it could not run.
pub fn run_cli(a: &CliArgs) -> ExitCode {
    let loaded = match load(&a.path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    for n in &loaded.notes {
        eprintln!("note: {n}");
    }
    let t = loaded.target;
    let machines = match a.machines.as_deref().map(parse_machines).transpose() {
        Ok(Some(m)) if !m.is_empty() => m,
        Ok(_) => t.machines.clone(),
        Err(e) => {
            eprintln!("--machines: {e}");
            return ExitCode::from(2);
        }
    };
    let policies = match a.policies.as_deref().map(parse_policies).transpose() {
        Ok(Some(p)) if !p.is_empty() => p,
        Ok(_) => default_policies(&t),
        Err(e) => {
            eprintln!("--policies: {e}");
            return ExitCode::from(2);
        }
    };
    let cfg = Config { runs: a.runs.max(1), minutes: a.minutes.max(0.05), machines, policies, seed: a.seed, threads: a.threads.clamp(1, 64), examples: 3 };
    let out = a.out.clone().unwrap_or(loaded.out);
    eprintln!(
        "playtesting {} ({}): {} runs of {} min on {}, policies {}, seed {}, {} threads, into {}",
        t.name,
        t.file_name,
        cfg.runs,
        cfg.minutes,
        cfg.machines.iter().map(|m| m.id()).collect::<Vec<_>>().join(", "),
        cfg.policies.iter().map(|p| p.id()).collect::<Vec<_>>().join(", "),
        cfg.seed,
        cfg.threads,
        out.display()
    );
    let last = Mutex::new((Phase::Loading, 0usize));
    let progress = |p: Progress| {
        let mut l = last.lock().unwrap();
        // A line per tenth of the runs (and per phase).
        let step = (p.total / 10).max(1);
        if p.phase != l.0 || p.done == p.total || p.done / step != l.1 / step {
            let what = match p.phase {
                Phase::Loading => "loading".to_string(),
                Phase::Running => format!("runs {}/{} ({} findings)", p.done, p.total, p.findings),
                Phase::Replays => format!("replays {}/{}", p.done, p.total),
                Phase::Writing => "writing the report".to_string(),
                Phase::Done => "done".to_string(),
            };
            eprintln!("  {what}");
        }
        *l = (p.phase.clone(), p.done);
    };
    let cancel = AtomicBool::new(false);
    match zx_playtest::session::play(&t, &cfg, &out, &progress, &cancel) {
        Ok(s) => {
            print!("{}", summary(&s));
            println!("report: {}", out.join("report.html").display());
            if s.groups.iter().any(|g| g.severity == "error") { ExitCode::from(1) } else { ExitCode::SUCCESS }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

/// A few lines for the terminal.
pub fn summary(s: &Session) -> String {
    let mut o = format!(
        "{}: {} runs, {} findings, {:.1} runs a minute per thread ({:.0} s)\n",
        s.target,
        s.runs.len(),
        s.groups.len(),
        s.runs_per_min_per_thread,
        s.wall_s
    );
    for g in &s.groups {
        let icon = match g.severity.as_str() {
            "error" => "✖",
            "warning" => "⚠",
            _ => "ℹ",
        };
        o += &format!("  {icon} {}: {} ({} of {} runs, {} times)\n", g.title, g.key, g.runs, g.of_runs, g.count);
    }
    for n in &s.notes {
        o += &format!("  {n}\n");
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_429), (2025, 12, 7));
    }

    #[test]
    fn lists() {
        assert_eq!(parse_machines("48k, 128k").unwrap(), vec![Model::Spectrum48k, Model::Spectrum128k]);
        assert!(parse_machines("48k,c64").is_err());
        assert_eq!(parse_policies("random,kit").unwrap(), vec![Policy::Random, Policy::Kit]);
    }

    #[test]
    fn a_tape_loads_as_a_file() {
        let dir = std::env::temp_dir().join(format!("ferrite-s5-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let asm = z80_asm::assemble("  org $8000\nstart: halt\n  jr start\n  end start").unwrap();
        let p = dir.join("loop.tap");
        std::fs::write(&p, asm.to_tap("loop")).unwrap();
        let l = load(&p).unwrap();
        assert_eq!(l.target.file_name, "loop.tap");
        assert!(l.target.symbols.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
