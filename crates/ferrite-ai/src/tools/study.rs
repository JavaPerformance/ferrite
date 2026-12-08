//! Learning from the masters (S7, docs/studio/S7.md) for the designer:
//! the studies the user made in the Study panel (or with
//! `ferrite --study`), read from their data folder.
//!
//! * `study_summary`: coverage, the code/data split, labels, the
//!   reassembly proof, idioms, hot routines, cheats;
//! * `explain_routine(address)`: a routine's labelled lines with the
//!   idiom comments, who calls it and its cost;
//! * `find_counters(event)`: the cheat finder's candidates (deaths, time,
//!   score) and the POKEs proved by replay.
//!
//! Local only: a study never leaves the machine. Explain it to the user;
//! do not reproduce large parts of a listing of a program the user did
//! not write.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

const STUDY_ARG: &str = "The study's name (its folder under the studies folder). Default: the newest study.";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "study_summary",
            "The user's study of a game (the Study panel, S7): coverage of RAM from their recorded session, the \
             code/data split (executed, self-modifying, read-only data, variables, buffers, unknown), labels, the \
             reassembly proof (the listing reassembles byte-identical), idioms found, the hot routines with \
             T-states a call and the cheat finder's results. Studies are local; the user is responsible for owning \
             what they study.",
            Effect::ReadOnly,
            object(json!({"study": {"type": "string", "description": STUDY_ARG}}), &[]),
            study_summary,
        ),
        Tool::new(
            "explain_routine",
            "A routine of the user's study: its labelled instructions with the idiom comments (screen address \
             arithmetic, LDIR copies, IM 2, keyboard reads, AY writes, stack sprites, loop counts), what calls or \
             jumps to it and its cost when it is hot. Explain how it works in plain words; quote only the lines you \
             explain.",
            Effect::ReadOnly,
            object(
                json!({
                    "address": {"type": ["integer", "string"], "description": "The routine: a number, \"$8A3C\" or a label of the study (sub_8A3C or the user's name)."},
                    "study": {"type": "string", "description": STUDY_ARG}
                }),
                &["address"],
            ),
            explain_routine,
        ),
        Tool::new(
            "find_counters",
            "The cheat finder of the user's study: bytes that fall on deaths (lives), count down with time or rise \
             with score, with the evidence, the instruction that changes them and, for lives, a POKE proved by \
             replaying the session with it applied.",
            Effect::ReadOnly,
            object(
                json!({
                    "event": {"type": "string", "enum": ["death", "time", "score", "all"], "description": "Default: all."},
                    "study": {"type": "string", "description": STUDY_ARG}
                }),
                &[],
            ),
            find_counters,
        ),
    ]
}

/// The study `name` (or the newest) under `root`.
pub fn open(root: &Path, name: Option<&str>) -> Result<zx_study::Saved, String> {
    let dir: PathBuf = match name {
        Some(n) => {
            let f = zx_study::folder_name(n);
            root.join(f)
        }
        None => zx_study::latest(root).ok_or("no study yet: study a session in the Study panel (Tools > Study…) first")?,
    };
    zx_study::load_saved(&dir).map_err(|_| format!("no study named {} in {}", name.unwrap_or("?"), root.display()))
}

fn root() -> Result<PathBuf, String> {
    zx_study::default_studies_dir().ok_or_else(|| "no data folder (HOME is not set)".to_string())
}

pub fn summary_in(root: &Path, name: Option<&str>) -> Result<String, String> {
    Ok(open(root, name)?.describe())
}

pub fn explain_in(root: &Path, name: Option<&str>, addr: &str) -> Result<String, String> {
    let s = open(root, name)?;
    let a = s.resolve(addr).ok_or_else(|| format!("{addr} is not an address or a label of the study"))?;
    s.explain(a)
}

pub fn counters_in(root: &Path, name: Option<&str>, event: Option<&str>) -> Result<String, String> {
    let s = open(root, name)?;
    let ev = match event {
        None | Some("all") => None,
        Some(e) => Some(zx_study::cheat::Event::from_id(e).ok_or_else(|| format!("event: death, time, score or all, not {e}"))?),
    };
    Ok(s.counters(ev))
}

fn study_summary(_ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    Ok(ToolOutput::text(summary_in(&root()?, a.str("study"))?))
}

fn explain_routine(_ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let addr = match a.value("address") {
        Some(serde_json::Value::Number(n)) => n.as_u64().map(|v| v.to_string()).ok_or("address: 0-65535")?,
        Some(serde_json::Value::String(s)) => s.clone(),
        _ => return Err("address: a number, \"$8A3C\" or a label".into()),
    };
    Ok(ToolOutput::text(explain_in(&root()?, a.str("study"), &addr)?))
}

fn find_counters(_ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    Ok(ToolOutput::text(counters_in(&root()?, a.str("study"), a.str("event"))?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small program of our own, studied from a robot-played session:
    /// a lives counter that falls every two seconds.
    #[test]
    fn the_tools_read_a_saved_study() {
        let src = "  org $8000\nstart:\n  ld a,3\n  ld (lives),a\nloop:\n  halt\n  ld hl,timer\n  dec (hl)\n  jr nz,loop\n  ld (hl),100\n  call lose\n  jr loop\nlose:\n  ld hl,lives\n  dec (hl)\n  ret nz\n  ld (hl),3\n  ret\nlives: db 0\ntimer: db 100\n  end start\n";
        let asm = z80_asm::assemble(src).unwrap();
        let tap = asm.to_tap("counter");
        let t = zx_playtest::target::Target::file("counter", "counter.tap", tap);
        let play = zx_study::record::Play { model: zx::Model::Spectrum48k, policy: zx_playtest::policy::Policy::Random, seed: 1, seconds: 14.0 };
        let session = zx_study::record::record(&t, &play).unwrap();
        let root = std::env::temp_dir().join(format!("ferrite-ai-study-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let st = zx_study::study(&session, "counter", Default::default(), &Default::default()).unwrap();
        zx_study::save(&st, &session, &root.join("counter")).unwrap();
        let sum = summary_in(&root, None).unwrap();
        assert!(sum.contains("byte-identical") && sum.contains("responsible for owning"), "{sum}");
        let lose = asm.symbol("lose").unwrap();
        let ex = explain_in(&root, Some("counter"), &format!("${lose:04X}")).unwrap();
        assert!(ex.contains(&format!("sub_{lose:04X}")) && ex.contains("DEC (HL)") && ex.contains("Reached from: CALL"), "{ex}");
        let by_label = explain_in(&root, None, &format!("sub_{lose:04X}")).unwrap();
        assert_eq!(by_label, ex);
        let c = counters_in(&root, None, Some("death")).unwrap();
        let lives = asm.symbol("lives").unwrap();
        assert!(c.starts_with(&format!("${lives:04X}")), "{c}");
        assert!(c.contains("Proved by replay"), "{c}");
        assert!(counters_in(&root, None, Some("nonsense")).is_err());
        assert!(open(&root, Some("missing")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
