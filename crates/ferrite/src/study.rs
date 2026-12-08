//! S7: learning from the masters (docs/studio/S7.md). Studies live in the
//! user's data folder (`studies/NAME` under Ferrite's XDG data
//! directory), never in a project: the Study panel (`ui/study.rs`) and
//! `ferrite --study TAPE` write them there. Local analysis only; the
//! user is responsible for owning what they study.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use zx_study::notes::Notes;

/// The studies folder: `<data dir>/studies`.
pub fn studies_dir() -> Option<PathBuf> {
    crate::config::project_dirs().map(|d| d.data_dir().join("studies"))
}

/// The folder of a study named `name`.
pub fn study_dir(name: &str) -> Option<PathBuf> {
    studies_dir().map(|d| d.join(zx_study::folder_name(name)))
}

pub struct CliArgs {
    pub tape: PathBuf,
    pub session: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub seconds: f64,
    pub policy: String,
    pub seed: u64,
}

/// Study `session` (a `.fzr`) into `dir`, keeping the notes there.
pub fn study_into(session: &[u8], name: &str, dir: &Path) -> Result<zx_study::Study, String> {
    let notes = Notes::load(dir);
    let st = zx_study::study(session, name, notes, &zx_study::Settings::default())?;
    zx_study::save(&st, session, dir)?;
    Ok(st)
}

/// The summary, as `--study` prints it.
pub fn summary_text(st: &zx_study::Study, dir: &Path) -> String {
    let s = &st.summary;
    let mut t = String::new();
    t += &format!("Study of {} ({}): {:.1} s of the session studied, from frame {}\n", s.name, s.model, s.seconds, s.start_frame);
    t += &format!("{}\n", zx_study::OWNERSHIP);
    t += &format!(
        "coverage: {:.1}% of RAM classified ({:.1}% without the screen)\n",
        s.split.ram_pct, s.split.program_pct
    );
    t += &format!(
        "split: code {} bytes ({} instructions), self-modifying {}, data {}, variables {}, buffers {}, unknown {}\n",
        s.split.code, s.split.instructions, s.split.smc, s.split.data, s.split.var, s.split.buffer, s.split.unknown
    );
    let labels: Vec<String> = s.labels.iter().map(|(k, v)| format!("{k} {v}")).collect();
    t += &format!("labels: {}\n", labels.join(", "));
    t += &format!("reassembly: {}\n", s.proof.summary());
    let idioms: Vec<String> = s.idioms.iter().map(|(k, v)| format!("{k} {v}")).collect();
    t += &format!("idioms: {}\n", idioms.join(", "));
    for h in s.hot.iter().take(5) {
        t += &format!("hot: {} {:.0} T-states a call, {:.2} calls a frame, {:.1}%\n", h.name, h.t_per_call, h.per_frame, h.share * 100.0);
    }
    for c in &s.cheats {
        if c.event == zx_study::cheat::Event::Death {
            t += &format!(
                "cheat: ${:04X} {}: {}{}\n",
                c.addr,
                c.event.what(),
                c.evidence,
                c.proof.as_ref().map(|p| format!("; {p}")).unwrap_or_default()
            );
        }
    }
    t += &format!("time: replay {} ms, analysis {} ms, cheat proofs {} ms\n", s.replay_ms, s.analysis_ms, s.cheat_ms);
    t += &format!("written to {}\n", dir.display());
    t
}

/// `ferrite --study TAPE [--session FILE] [--study-out DIR]`.
pub fn run_cli(a: &CliArgs) -> ExitCode {
    let t0 = Instant::now();
    let data = match std::fs::read(&a.tape) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{}: {e}", a.tape.display());
            return ExitCode::from(2);
        }
    };
    let file_name = a.tape.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "tape.tap".into());
    let name = a.tape.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "study".into());
    let session = match &a.session {
        Some(p) => match std::fs::read(p) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: {e}", p.display());
                return ExitCode::from(2);
            }
        },
        None => {
            let Some(policy) = zx_playtest::policy::Policy::from_id(&a.policy) else {
                eprintln!("--study-policy: random, joystick, explorer or kit");
                return ExitCode::from(2);
            };
            let t = zx_playtest::target::Target::file(&name, &file_name, data.clone());
            let play = zx_study::record::Play { model: zx::Model::Spectrum48k, policy, seed: a.seed, seconds: a.seconds };
            match zx_study::record::record(&t, &play) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("the robot player could not play {file_name}: {e}");
                    return ExitCode::from(2);
                }
            }
        }
    };
    let Some(dir) = a.out.clone().or_else(|| study_dir(&name)) else {
        eprintln!("no data folder: give --study-out");
        return ExitCode::from(2);
    };
    match study_into(&session, &name, &dir) {
        Ok(st) => {
            print!("{}", summary_text(&st, &dir));
            println!("total {:.1} s", t0.elapsed().as_secs_f64());
            if st.summary.proof.identical { ExitCode::SUCCESS } else { ExitCode::from(1) }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

/// The panel's "Study this session": wait for the replay the emulation
/// thread is writing to `incoming`, then study it into `dir`.
pub fn study_incoming(incoming: &Path, name: &str, dir: &Path) -> Result<PathBuf, String> {
    let t0 = Instant::now();
    let data = loop {
        if let Ok(d) = std::fs::read(incoming)
            && zx_history::file::parse(&d).is_ok()
        {
            break d;
        }
        if t0.elapsed() > Duration::from_secs(20) {
            return Err("No session came: is the session history (Time travel) on?".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = std::fs::remove_file(incoming);
    study_into(&data, name, dir)?;
    Ok(dir.to_path_buf())
}

/// Re-analyse a saved study (its session and the user's notes).
pub fn reanalyse(dir: &Path) -> Result<PathBuf, String> {
    let data = std::fs::read(dir.join("session.fzr")).map_err(|e| format!("{}: {e}", dir.join("session.fzr").display()))?;
    let name = zx_study::load_saved(dir).map(|s| s.summary.name).unwrap_or_else(|_| "study".into());
    study_into(&data, &name, dir)?;
    Ok(dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// --study on a tape of ours (a copy), robot-played, written to a
    /// scratch folder: the listing reassembles byte-identical.
    #[test]
    fn study_cli_on_a_copy_of_glimmerwood() {
        let root = std::env::temp_dir().join(format!("ferrite-study-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let tape = root.join("glimmerwood.tap");
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/showcase/glimmerwood.tap"), &tape).unwrap();
        let out = root.join("studies/glimmerwood");
        let code = run_cli(&CliArgs { tape, session: None, out: Some(out.clone()), seconds: 40.0, policy: "joystick".into(), seed: 1, });
        assert_eq!(code, ExitCode::SUCCESS);
        let saved = zx_study::load_saved(&out).unwrap();
        assert!(saved.summary.proof.identical, "{}", saved.summary.proof.summary());
        assert!(saved.summary.split.program_pct > 30.0, "{:?}", saved.summary.split);
        assert!(saved.verify().identical);
        // Re-analysis keeps a rename.
        let mut notes = Notes::load(&out);
        let sub = saved.listing.lines.iter().find_map(|l| l.label.clone().filter(|n| n.starts_with("sub_"))).unwrap();
        let addr = u16::from_str_radix(&sub[4..], 16).unwrap();
        notes.rename(addr, "studied_routine", &|_| None).unwrap();
        notes.save(&out).unwrap();
        reanalyse(&out).unwrap();
        let text = std::fs::read_to_string(out.join("listing.asm")).unwrap();
        assert!(text.contains("studied_routine:"), "the rename is kept");
        assert!(zx_study::load_saved(&out).unwrap().summary.proof.identical);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Alt+M ("I just died"): a death marker on the session's timeline,
    /// kept by the replay file the panel studies.
    #[test]
    fn marking_the_moment_reaches_the_saved_session() {
        use crate::emu::tests::{spawn, wait_for};
        use crate::emu::{Command, TravelCmd};
        let dir = std::env::temp_dir().join(format!("ferrite-study-mark-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let h = spawn(&crate::config::Config::default());
        h.send(Command::SetSpeed(crate::config::Speed::Unlimited));
        let recording = |s: &crate::emu::Status| s.travel.as_deref().is_some_and(|t| t.history.recording && t.history.end >= 200);
        wait_for(&h, "history", 60.0, recording);
        h.send(Command::Travel(TravelCmd::Mark("I just died".into())));
        let st = wait_for(&h, "the marker", 10.0, |s| {
            s.travel.as_deref().is_some_and(|t| t.history.markers.iter().any(|m| m.kind == zx_history::MarkKind::Death))
        });
        let at = st.travel.as_deref().unwrap().history.markers.iter().find(|m| m.kind == zx_history::MarkKind::Death).unwrap().frame;
        wait_for(&h, "more history", 30.0, |s| s.travel.as_deref().is_some_and(|t| t.history.end >= at + 100));
        h.send(Command::SetSpeed(crate::config::Speed::Normal));
        let path = dir.join("incoming.fzr");
        h.send(Command::Travel(TravelCmd::SaveReplay(path.clone())));
        wait_for(&h, "replay written", 10.0, |_| path.exists());
        std::thread::sleep(Duration::from_millis(100));
        let r = zx_history::file::parse(&std::fs::read(&path).unwrap()).unwrap();
        let mk = r.markers.iter().find(|m| m.kind == zx_history::MarkKind::Death).expect("the death marker is saved");
        assert_eq!((mk.pos.frame, mk.label.as_str()), (at, "I just died"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
