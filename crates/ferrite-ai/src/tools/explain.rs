//! "Why did it crash?" for the designer (S8, docs/studio/S8.md):
//!
//! * `explain_crash`: the deterministic crash walk-back (crate zx-crash)
//!   over the session history of the frames the tools ran: the bad
//!   control transfer, the write that put its target there and that
//!   write's source line, each piece of evidence with its history frame
//!   (for `history_seek`) and its line. The model only puts it in words.
//! * `source_of`: the source line, function and text of an address.
//! * `who_wrote_at`: who last wrote a byte before a given history frame.

use std::fmt::Write as _;

use serde_json::json;
use zx_crash::{CodeMap, Detector, SignKind};
use zx_history::{HitKind, Pos, SearchKind};

use super::{Args, Effect, Tool, ToolOutput, addr_schema, object};
use crate::workspace::Workspace;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "explain_crash",
            "Why did it crash? Walks back through the session history (every frame the tools ran) from now, or \
             from `frame`, to the crash: the first jump into memory that is not code (or to $0000, a reset), the \
             instruction that made it (RET, JP (HL), a call into the wrong 128K bank...), where its target value \
             came from (the stack slot and who overwrote it, the PUSH that was never popped, the OUT that paged \
             the wrong bank) and the source line of that write, from the build's debug info. The walk is \
             deterministic code: explain its findings to the user in plain words, citing the lines and frames \
             (history_seek goes to a frame). The machine is left where it was.",
            Effect::ReadOnly,
            object(
                json!({
                    "frame": {"type": "integer", "minimum": 0, "description": "Walk back from this history frame (default: the newest moment)."},
                    "json": {"type": "boolean", "description": "Also return the report as JSON."}
                }),
                &[],
            ),
            explain_crash,
        ),
        Tool::new(
            "source_of",
            "The source line of an address in the last build: file:line, the function or routine, and the line's \
             text (C, BASIC and asm builds with debug info).",
            Effect::ReadOnly,
            object(json!({"address": addr_schema("The address: a number, \"$8123\" or a label.")}), &["address"]),
            source_of,
        ),
        Tool::new(
            "who_wrote_at",
            "Who last wrote a byte of memory before a given moment of the session history (`frame`): the \
             instruction, its source line, when, and the old and new values. who_wrote asks the same about now. \
             The machine is left where it was.",
            Effect::ReadOnly,
            object(
                json!({
                    "address": addr_schema("The byte: a number, \"$5C78\" or a label."),
                    "frame": {"type": "integer", "minimum": 0, "description": "History frame: the write before this moment."}
                }),
                &["address", "frame"],
            ),
            who_wrote_at,
        ),
        Tool::new(
            "play_report",
            "Play it and tell me: robot players (the playtester) play the project's game with seeded runs, and a \
             report is written to tmp/play-report/report.md: time to first death, deaths per area, difficulty over \
             time, the findings (crashes, overruns, stack...), where the late updates' time went, clash hot spots, \
             unreached rooms and every run. It is deterministic for a seed. Then write the player's view (one \
             paragraph, from these numbers, as a player would put it: what is hard, unfair or dull) and call \
             play_report again with only `players_view` to add it to the report.",
            Effect::Writes,
            object(
                json!({
                    "runs": {"type": "integer", "minimum": 1, "maximum": 20, "description": "Runs per machine. Default 3."},
                    "minutes": {"type": "number", "minimum": 0.1, "maximum": 10, "description": "Minutes of play per run. Default 2."},
                    "seed": {"type": "integer", "minimum": 0, "description": "Default 1."},
                    "machines": {"type": "array", "items": {"type": "string", "enum": ["48k", "128k"]}, "description": "Default: the project's models."},
                    "players_view": {"type": "string", "maxLength": 2000, "description": "Only add this paragraph to the report already written."}
                }),
                &[],
            ),
            play_report,
        )
        .approval(play_report_approval),
    ]
}

const REPORT_DIR: &str = "tmp/play-report";

fn play_report_approval(ws: &Workspace, _a: &Args) -> Vec<super::ApprovalRequest> {
    let path = format!("{REPORT_DIR}/report.md");
    let kind = match ws.resolve(&path) {
        Ok(p) if p.exists() => super::ApprovalKind::OverwriteFile { path: path.clone() },
        _ => super::ApprovalKind::CreateFile { path: path.clone() },
    };
    vec![super::ApprovalRequest { tool: "play_report".into(), kind, summary: format!("write the play report to {path}"), proposal: None }]
}

fn play_report(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let out = ws.resolve(REPORT_DIR)?;
    if let Some(view) = a.str("players_view") {
        let md = std::fs::read_to_string(out.join("report.md")).map_err(|_| format!("no report in {REPORT_DIR} yet: call play_report without players_view first"))?;
        std::fs::write(out.join("report.md"), zx_playreport::set_players_view(&md, view)).map_err(|e| e.to_string())?;
        return Ok(ToolOutput::text(format!("The player's view is in {REPORT_DIR}/report.md.")));
    }
    let (b, man) = super::build::build_project(ws)?;
    let files = &b.output.files;
    let tape = files
        .iter()
        .find(|f| f.name.ends_with(".tap"))
        .or_else(|| files.iter().find(|f| f.name.ends_with(".tzx")))
        .ok_or("the build made no tape (formats = [\"tap\"] in ferrite-game.toml)")?;
    let title = man.title.clone().unwrap_or_else(|| man.name.clone());
    let models: Vec<zx::Model> = match a.strings("machines") {
        v if !v.is_empty() => v.iter().map(|m| if m == "128k" { zx::Model::Spectrum128k } else { zx::Model::Spectrum48k }).collect(),
        _ => {
            let mut v: Vec<zx::Model> = Vec::new();
            for m in man.machines() {
                let model = match m {
                    zx_pack::Machine::Spectrum16k | zx_pack::Machine::Spectrum48k => zx::Model::Spectrum48k,
                    _ => zx::Model::Spectrum128k,
                };
                if !v.contains(&model) {
                    v.push(model);
                }
            }
            if v.is_empty() { vec![zx::Model::Spectrum48k] } else { v }
        }
    };
    let mut t = zx_playtest::target::Target::build(&title, &tape.name, tape.data.clone(), b.build.assembly.symbols.clone(), b.build.image());
    t.machines = models.clone();
    let cfg = zx_playtest::session::Config {
        runs: a.u64_or("runs", 3).clamp(1, 20) as usize,
        minutes: a.value("minutes").and_then(|v| v.as_f64()).unwrap_or(2.0).clamp(0.1, 10.0),
        machines: models,
        policies: zx_playtest::policy::Policy::ALL.to_vec(),
        seed: a.u64_or("seed", 1),
        threads: 2,
        examples: 1,
    };
    let r = zx_playreport::play(&t, Some(&b.build.debug), &cfg, &out)?;
    r.write(&out).map_err(|e| format!("{REPORT_DIR}: {e}"))?;
    Ok(ToolOutput::text(format!(
        "{}\n(Written to {REPORT_DIR}/report.md. Add the player's view: play_report with players_view.)",
        r.markdown()
    )))
}

/// The code map of the workspace's last build (none: only the screen,
/// $0000 and the ROM's empty space count as not code).
fn code_map(ws: &Workspace) -> CodeMap {
    ws.build.debug.as_deref().map_or_else(CodeMap::none, CodeMap::from_debug)
}

fn explain_crash(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    if !ws.history.is_recording() || ws.history.keyframe_count() == 0 {
        return Err("no history yet: run the program with run_frames first (the walk-back replays what was run)".into());
    }
    let map = code_map(ws);
    let debug = ws.build.debug.clone();
    // Changes since the last run are noted first.
    ws.history.before_run(&mut ws.machine);
    let back = ws.history.position();
    if let Some(f) = a.int("frame") {
        let f = f as u64;
        let (s, e) = (ws.history.start().frame, ws.history.end().frame);
        if f < s || f > e {
            return Err(format!("frame {f} is outside the history ({s}-{e})"));
        }
        ws.history.seek(&mut ws.machine, Pos::frame(f))?;
    }
    let det = Detector::new(ws.machine.model());
    let sign = det.sign_of(&ws.machine, &map);
    let root = ws.root().to_path_buf();
    let read = move |p: &str| std::fs::read_to_string(root.join(p)).ok();
    let r = zx_crash::walk_back(&mut ws.history, &mut ws.machine, &map, debug.as_deref(), sign.unwrap_or(SignKind::NonCode), &read);
    ws.history.seek(&mut ws.machine, back)?;
    let rep = r?;
    let mut s = String::new();
    if sign.is_none() {
        let _ = writeln!(s, "(no crash sign at this moment: the walk looked for the last jump into memory that is not code)");
    }
    if rep.transfer.is_none() && sign.is_none() {
        s.push_str("No crash found: the recorded history has no jump into memory that is not code, no reset and no HALT with interrupts off.");
        return Ok(ToolOutput::text(s));
    }
    s.push_str(&rep.for_model());
    if debug.is_none() {
        s.push_str("(no build debug info: build the project to get source lines and the program's code ranges)\n");
    }
    if a.bool_or("json", false) {
        let _ = write!(s, "json: {}", serde_json::to_string(&rep).map_err(|e| e.to_string())?);
    }
    Ok(ToolOutput::text(s))
}

fn source_of(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let addr = a.addr(ws, "address")?.ok_or("missing 'address'")?;
    let d = ws.build.debug.as_deref().ok_or("no build with debug info: build the project first")?;
    let root = ws.root().to_path_buf();
    let read = move |p: &str| std::fs::read_to_string(root.join(p)).ok();
    let label = ws.label_at(addr).map(|l| format!(" ({l})")).unwrap_or_default();
    Ok(ToolOutput::text(match zx_crash::source_of(d, addr, &read) {
        Some(s) => format!(
            "${addr:04X}{label}: {}{}{}",
            s.at(),
            s.function.map(|f| format!(" in {f}")).unwrap_or_default(),
            s.text.map(|t| format!(": {t}")).unwrap_or_default()
        ),
        None => format!("${addr:04X}{label}: no source line (not the build's code, or compiler-generated)"),
    }))
}

fn who_wrote_at(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let addr = a.addr(ws, "address")?.ok_or("missing 'address'")?;
    let f = a.int("frame").ok_or("missing 'frame'")? as u64;
    let (m, h) = (&mut ws.machine, &mut ws.history);
    if !h.is_recording() || h.keyframe_count() == 0 {
        return Err("no history yet: it starts with the first run_frames".into());
    }
    h.before_run(m);
    let back = h.position();
    let (s, e) = (h.start().frame, h.end().frame);
    if f < s || f > e {
        return Err(format!("frame {f} is outside the history ({s}-{e})"));
    }
    h.seek(m, Pos::frame(f))?;
    let then = m.peek(addr);
    let r = h.search_all(m, SearchKind::LastWrite, addr);
    m.set_write_watch(&[]);
    let hit = r.map(|hits| match hits.into_iter().next() {
        Some(hit) if hit.kind == HitKind::Cpu => {
            let at = h.locate_write(m, &hit).unwrap_or(hit.pos);
            let ins = m.disassemble(hit.pc).0;
            Some((hit, at, ins))
        }
        Some(hit) => Some((hit.clone(), hit.pos, String::new())),
        None => None,
    });
    h.seek(m, back)?;
    let hit = hit?;
    let root = ws.root().to_path_buf();
    let read = move |p: &str| std::fs::read_to_string(root.join(p)).ok();
    Ok(ToolOutput::text(match hit {
        None => format!("${addr:04X} (then {then:02X}): no write before frame {f} in the history"),
        Some((hit, at, ins)) => {
            let what = match &hit.kind {
                HitKind::Cpu => {
                    let src = ws.build.debug.as_deref().and_then(|d| zx_crash::source_of(d, hit.pc, &read));
                    format!(
                        "{ins} at ${:04X}{}",
                        hit.pc,
                        src.map(|s| format!(" [{}{}]", s.at(), s.text.map(|t| format!(": {t}")).unwrap_or_default())).unwrap_or_default()
                    )
                }
                HitKind::Outside(_, l) => format!("{l} (from outside the program)"),
                HitKind::Load(l) => format!("nothing since {l}"),
                HitKind::Turbo => "a frame at turbo speed".into(),
                _ => "the machine (the tape loader)".into(),
            };
            format!(
                "${addr:04X} (then {then:02X}) was last written before frame {f} by {what}, at frame {} +{}: {:02X} -> {:02X}",
                at.frame, at.sub, hit.old, hit.new
            )
        }
    }))
}

#[cfg(test)]
mod tests {
    use crate::tools::Registry;
    use crate::workspace::Workspace;
    use serde_json::json;

    /// The asm stack imbalance of zx-crash's tests, as a project.
    const IMBALANCE: &str = include_str!("../../../zx-crash/tests/fixtures/imbalance.asm");

    fn workspace(name: &str) -> (Workspace, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("ferrite-ai-explain-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = Workspace::new(&dir).unwrap();
        (ws, dir)
    }

    #[test]
    fn explain_crash_names_the_push_and_who_wrote_at_goes_back() {
        let (mut ws, dir) = workspace("imb");
        std::fs::write(dir.join("imbalance.asm"), IMBALANCE).unwrap();
        let b = zxc::build_asm(&[zxc::SourceFile::new("imbalance.asm", IMBALANCE)], &zxc::Options::default()).unwrap();
        let m = &mut ws.machine;
        for _ in 0..150 {
            m.run_frame();
        }
        for (a, bytes) in b.image() {
            for (i, x) in bytes.iter().enumerate() {
                m.poke(a + i as u16, *x);
            }
        }
        m.cpu_mut().sp = 0xBFF0;
        m.cpu_mut().pc = b.entry;
        m.cpu_mut().iff1 = true;
        ws.build.debug = Some(std::sync::Arc::new(b.debug.clone()));
        ws.build.symbols = b.assembly.symbols.clone();
        let r = Registry::new();
        let out = r.call(&mut ws, "explain_crash", &json!({}));
        assert!(out.is_error, "nothing run yet");
        let out = r.call(&mut ws, "run_frames", &json!({"frames": 200}));
        assert!(!out.is_error, "{}", out.text_content());
        let pc = ws.machine.cpu().pc;
        let out = r.call(&mut ws, "explain_crash", &json!({"json": true}));
        let t = out.text_content();
        assert!(!out.is_error, "{t}");
        assert!(t.contains("cause: StackImbalance"), "{t}");
        assert!(t.contains("culprit line: imbalance.asm:22"), "{t}");
        assert!(t.contains("\"cause\":\"stack-imbalance\""), "{t}");
        assert_eq!(ws.machine.cpu().pc, pc, "the machine is where it was");
        // source_of
        let out = r.call(&mut ws, "source_of", &json!({"address": "draw_bar"}));
        let t = out.text_content();
        assert!(t.contains("imbalance.asm:22 in draw_bar: push hl"), "{t}");
        // who_wrote_at: the counter before frame 100 was written by the main loop.
        let out = r.call(&mut ws, "who_wrote_at", &json!({"address": "ticks", "frame": 100}));
        let t = out.text_content();
        assert!(!out.is_error && t.contains("LD ($") && t.contains("imbalance.asm:12"), "{t}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn play_report_writes_the_report_and_then_the_players_view() {
        let (mut ws, dir) = workspace("play");
        std::fs::write(dir.join("ferrite-game.toml"), "name = \"bar\"\nsource = \"main.asm\"\nformats = [\"tap\"]\n").unwrap();
        std::fs::write(dir.join("main.asm"), IMBALANCE).unwrap();
        let r = Registry::new();
        let asks = r.approvals(&ws, "play_report", &json!({}));
        assert_eq!(asks.len(), 1, "writing the report asks first");
        let out = r.call(&mut ws, "play_report", &json!({"players_view": "x"}));
        assert!(out.is_error, "no report yet");
        let out = r.call(&mut ws, "play_report", &json!({"runs": 1, "minutes": 0.2, "seed": 3}));
        let t = out.text_content();
        assert!(!out.is_error, "{t}");
        assert!(t.contains("# Play report: bar") && t.contains("## Findings"), "{t}");
        // The bar's stack imbalance crashes it after three seconds.
        assert!(t.contains("error"), "{t}");
        let md = std::fs::read_to_string(dir.join("tmp/play-report/report.md")).unwrap();
        assert!(md.contains("Not written: no model was asked"));
        let out = r.call(&mut ws, "play_report", &json!({"players_view": "It crashes before it starts."}));
        assert!(!out.is_error, "{}", out.text_content());
        let md = std::fs::read_to_string(dir.join("tmp/play-report/report.md")).unwrap();
        assert!(md.contains("It crashes before it starts.") && !md.contains("Not written"), "{md}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
