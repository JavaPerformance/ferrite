//! The robot playtester's results for the designer (S5,
//! docs/studio/S5.md): `playtest_findings` reads a session's
//! findings.json (the Playtest tab and `ferrite --playtest` write them
//! under the project's build/playtest) and tells what the runs found,
//! ranked, with the moments and replays.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::json;
use zx_playtest::session::{Session, latest, read};

use super::{Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

pub fn tools() -> Vec<Tool> {
    vec![Tool::new(
        "playtest_findings",
        "What the robot playtester found in its last session (or the one at `path`): crashes, resets, hangs, \
         frame overruns, stack depth and leaks, writes into code (with the instruction that wrote), beam races, \
         clash hotspots, rooms never reached and uninitialised reads; ranked (errors first), each with how many \
         runs it happened in, when, the evidence and its replay (.fzr, project-relative; it opens at the \
         moment). Also the deepest stack, the clash heat map's hottest cells and the rooms the runs reached. \
         The sessions come from the Playtest tab or `ferrite --playtest`; this tool only reads them.",
        Effect::ReadOnly,
        object(
            json!({
                "path": {"type": "string", "description": "A session folder (with findings.json) or a folder of sessions, project-relative. Default: build/playtest (the newest session)."},
                "kind": {"type": "string", "description": "Only findings of this kind: crash, reset, basic, hang, needs-key, di-halt, screen-exec, code-write, code-range, stack-floor, stack-leak, overrun, task-overrun, late-frame, beam-race, clash, unreached-room, uninit-read."},
                "examples": {"type": "boolean", "description": "Every example of each finding (default: the first)."}
            }),
            &[],
        ),
        playtest_findings,
    )]
}

fn playtest_findings(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let rel = a.str("path").unwrap_or("build/playtest");
    let dir = ws.resolve(rel)?;
    let Some(file) = latest(&dir) else {
        return Ok(ToolOutput::error(format!(
            "No playtest results in {rel}: run one from the Playtest tab or with `ferrite --playtest <project> --out {rel}/<name>`"
        )));
    };
    let s = read(&file)?;
    let session_dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    Ok(ToolOutput::text(describe(ws, &s, &session_dir, a.str("kind"), a.bool_or("examples", false))))
}

fn describe(ws: &Workspace, s: &Session, dir: &Path, kind: Option<&str>, all: bool) -> String {
    let mut o = String::new();
    let _ = writeln!(
        o,
        "Playtest of {} ({}): {} runs of {} min on {}; players {}; seed {}. Folder: {}",
        s.target,
        s.file,
        s.runs.len(),
        s.minutes,
        s.machines.join(", "),
        s.policies.join(", "),
        s.seed,
        ws.relative(dir)
    );
    let crashed = s.runs.iter().filter(|r| r.outcome != "ok").count();
    let _ = writeln!(o, "{} of {} runs ended badly (not \"ok\").", crashed, s.runs.len());
    let groups: Vec<_> = s.groups.iter().filter(|g| kind.is_none_or(|k| g.kind == k)).collect();
    let _ = writeln!(o, "\nFindings ({}), most serious first:", groups.len());
    if groups.is_empty() {
        let _ = writeln!(o, "  none");
    }
    for (i, g) in groups.iter().enumerate() {
        let runs = if g.kind == "unreached-room" { format!("in none of {} runs", g.of_runs) } else { format!("{} of {} runs, {} times", g.runs, g.of_runs, g.count) };
        let _ = writeln!(o, "{}. [{}] {}: {} ({runs}; {})", i + 1, g.severity, g.title, g.key, g.machines.join(", "));
        let _ = writeln!(o, "   {}", g.summary);
        for e in g.examples.iter().take(if all { usize::MAX } else { 1 }) {
            let replay = match (&e.replay, &e.replay_error) {
                (Some(r), _) => format!("replay {} (the moment is frame {} of it)", ws.relative(&dir.join(r)), e.replay_at),
                (None, Some(err)) => format!("no replay: {err}"),
                _ => "no replay".into(),
            };
            let pc = e.pc.map_or(String::new(), |p| format!(", PC ${p:04X}"));
            let addr = e.addr.map_or(String::new(), |p| format!(", address ${p:04X}"));
            let _ = writeln!(o, "   - run {} ({}, {}, seed {}) at {}{pc}{addr}: {replay}", e.run + 1, e.machine, e.policy, e.seed, e.time);
            if e.evidence != g.summary {
                let _ = writeln!(o, "     {}", e.evidence);
            }
        }
    }
    if kind.is_none() {
        for st in &s.stacks {
            if let Some((lo, hi)) = st.window {
                let _ = writeln!(o, "\nStack ({}): deepest {} of {} bytes (${lo:04X}-${hi:04X}), run {}.", st.machine, st.max_depth, hi - lo, st.run + 1);
            }
        }
        for h in &s.heat {
            let mut cells: Vec<(usize, u32)> = h.cells.iter().copied().enumerate().filter(|(_, n)| *n > 0).collect();
            cells.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let top: Vec<String> = cells.iter().take(5).map(|(c, n)| format!("{},{} ({n})", c % 32, c / 32)).collect();
            let _ = writeln!(
                o,
                "Clash ({}): {} of {} frames; hottest cells (column,row): {}.",
                h.machine,
                h.clash_frames,
                h.frames,
                if top.is_empty() { "none".into() } else { top.join(", ") }
            );
        }
        for c in &s.coverage {
            let present: Vec<usize> = (0..c.names.len()).filter(|&r| c.present[r]).collect();
            let entered: Vec<&str> = present.iter().filter(|&&r| c.runs[r] > 0).map(|&r| c.names[r].as_str()).collect();
            let never: Vec<&str> = present.iter().filter(|&&r| c.runs[r] == 0).map(|&r| c.names[r].as_str()).collect();
            let _ = writeln!(
                o,
                "Rooms ({}): {} of {} entered ({}); never: {}.",
                c.machine,
                entered.len(),
                present.len(),
                entered.join(", "),
                if never.is_empty() { "none".into() } else { never.join(", ") }
            );
        }
        for n in &s.notes {
            let _ = writeln!(o, "Note: {n}");
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use zx_playtest::session::{Example, Group, RunRow};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferrite-ai-playtest-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A made-up session (no emulation): a crash and a clash.
    fn fake() -> Session {
        Session {
            version: 1,
            target: "Fake".into(),
            file: "fake.tap".into(),
            machines: vec!["48k".into()],
            policies: vec!["random".into()],
            runs_per_machine: 2,
            minutes: 1.0,
            seed: 7,
            threads: 1,
            runs: vec![RunRow { index: 0, machine: "48k".into(), outcome: "crash".into(), ..Default::default() }, RunRow { index: 1, machine: "48k".into(), outcome: "ok".into(), ..Default::default() }],
            groups: vec![
                Group {
                    kind: "crash".into(),
                    title: "Crash".into(),
                    key: "wild-pc".into(),
                    severity: "error".into(),
                    runs: 1,
                    of_runs: 2,
                    count: 3,
                    machines: vec!["48k".into()],
                    summary: "code ran at $3A00, in the ROM's empty space".into(),
                    examples: vec![Example {
                        run: 0,
                        machine: "48k".into(),
                        policy: "random".into(),
                        seed: "0x7".into(),
                        frame: 480,
                        time: "0:09.60".into(),
                        replay: Some("replays/crash-1-run1-1.fzr".into()),
                        replay_at: 250,
                        evidence: "code ran at $3A00, in the ROM's empty space; inputs just before: kempston down+fire".into(),
                        ..Default::default()
                    }],
                    deliberate: false,
                },
                Group { kind: "clash".into(), title: "Clash hotspot".into(), key: "cell 15,10".into(), severity: "info".into(), runs: 2, of_runs: 2, count: 400, machines: vec!["48k".into()], summary: "moving graphics crossed".into(), ..Default::default() },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn reads_the_newest_session() {
        let root = tmp("read");
        let mut ws = Workspace::new(&root).unwrap();
        // An older session and a newer one.
        for (name, target) in [("2026-12-01-100000", "Old"), ("2026-12-07-100000", "Fake")] {
            let d = root.join("build/playtest").join(name);
            std::fs::create_dir_all(&d).unwrap();
            let mut s = fake();
            s.target = target.into();
            std::fs::write(d.join("findings.json"), serde_json::to_string(&s).unwrap()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let r = super::super::Registry::new();
        let out = r.call(&mut ws, "playtest_findings", &json!({}));
        assert!(!out.is_error, "{}", out.text_content());
        let t = out.text_content();
        assert!(t.contains("Playtest of Fake"), "{t}");
        assert!(t.contains("1. [error] Crash: wild-pc (1 of 2 runs, 3 times; 48k)"), "{t}");
        assert!(t.contains("replay build/playtest/2026-12-07-100000/replays/crash-1-run1-1.fzr (the moment is frame 250 of it)"), "{t}");
        assert!(t.contains("kempston down+fire"), "{t}");
        assert!(t.contains("1 of 2 runs ended badly"), "{t}");
        // A kind only.
        let out = r.call(&mut ws, "playtest_findings", &json!({"kind": "clash"}));
        let t = out.text_content();
        assert!(t.contains("Clash hotspot: cell 15,10") && !t.contains("wild-pc"), "{t}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_results_and_outside_paths() {
        let root = tmp("none");
        let mut ws = Workspace::new(&root).unwrap();
        let r = super::super::Registry::new();
        let out = r.call(&mut ws, "playtest_findings", &json!({}));
        assert!(out.is_error && out.text_content().contains("No playtest results"), "{}", out.text_content());
        let out = r.call(&mut ws, "playtest_findings", &json!({"path": "../elsewhere"}));
        assert!(out.is_error, "{}", out.text_content());
        let _ = std::fs::remove_dir_all(&root);
    }
}
