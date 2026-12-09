//! Read-only access to reference material bundled with Ferrite.
use super::{Args, Effect, Tool, ToolOutput, object};
use crate::Workspace;
use serde_json::json;
use std::fmt::Write as _;

struct Manual {
    topic: &'static str,
    title: &'static str,
    text: &'static str,
}

const MANUALS: &[Manual] = &[
    Manual {
        topic: "studio",
        title: "Ferrite AI operator guide — Studio and ZX Spectrum",
        text: include_str!("../../../../docs/studio/AI-REFERENCE.md"),
    },
    Manual {
        topic: "music",
        title: "Tracker, PT3, AY playback and beeper export",
        text: include_str!("../../../zx-music/README.md"),
    },
    Manual {
        topic: "graphics",
        title: "Spectrum graphics, attributes, sprites, tiles and export",
        text: include_str!("../../../zx-gfx/README.md"),
    },
    Manual {
        topic: "project",
        title: "Game manifest, loaders and tape packaging",
        text: include_str!("../../../zx-pack/README.md"),
    },
    Manual {
        topic: "compiler",
        title: "Building C, BASIC and assembler projects",
        text: include_str!("../../../zxc/README.md"),
    },
    Manual {
        topic: "debugger",
        title: "Source debugging and the Debug Adapter",
        text: include_str!("../../../../docs/studio/DAP.md"),
    },
];

pub fn tool() -> Tool {
    Tool::new(
        "read_manual",
        "Start with topic=studio for the Ferrite AI operator guide. Look up the built-in Ferrite and ZX Spectrum manuals for game projects, music, graphics, compilation and debugging. Omit topic to list the manuals. Line numbers start at 1.",
        Effect::ReadOnly,
        object(json!({
            "topic": {"type":"string", "enum": MANUALS.iter().map(|m| m.topic).collect::<Vec<_>>()},
            "start_line": {"type":"integer", "minimum":1, "description":"First line to read. Defaults to 1."},
            "line_count": {"type":"integer", "minimum":1, "maximum":80, "description":"Maximum lines to return. Defaults to 40."}
        }), &[]),
        read_manual,
    )
}

fn read_manual(_: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let Some(topic) = a.str("topic") else {
        let list = MANUALS.iter().map(|m| format!("{} — {}", m.topic, m.title)).collect::<Vec<_>>().join("\n");
        return Ok(ToolOutput::text(list));
    };
    let manual = MANUALS.iter().find(|m| m.topic == topic).ok_or("Unknown manual topic.")?;
    let total = manual.text.lines().count();
    let first = a.u64_or("start_line", 1);
    if first == 0 || first > total as u64 {
        return Err(format!("Choose a starting line from 1 through {total}."));
    }
    let first = first as usize;
    let mut body = String::new();
    let mut last = first - 1;
    for line in manual.text.lines().skip(first - 1).take(a.u64_or("line_count", 40).clamp(1, 80) as usize) {
        if body.len() + line.len() + 1 > 12 * 1024 {
            break;
        }
        writeln!(body, "{line}").unwrap();
        last += 1;
    }
    Ok(ToolOutput::text(format!("{} (lines {first}–{last} of {total})\n{body}", manual.title)))
}
