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
    Manual { topic: "c-user", title: "Ferrite C user guide", text: include_str!("../../../../docs/programming/c-user.md") },
    Manual { topic: "c-reference", title: "Ferrite C reference", text: include_str!("../../../../docs/programming/c-reference.md") },
    Manual { topic: "basic-user", title: "Ferrite BASIC user guide", text: include_str!("../../../../docs/programming/basic-user.md") },
    Manual { topic: "basic-reference", title: "Ferrite BASIC reference", text: include_str!("../../../../docs/programming/basic-reference.md") },
    Manual { topic: "kit-user", title: "Ferrite Game Kit user guide", text: include_str!("../../../../docs/programming/kit-user.md") },
    Manual { topic: "kit-reference", title: "Ferrite Game Kit reference", text: include_str!("../../../../docs/programming/kit-reference.md") },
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
    Manual {
        topic: "assets",
        title: "Project assets, game labels and clean builds",
        text: include_str!("../../../../docs/studio/PROJECT-ASSETS.md"),
    },
];

pub fn tool() -> Tool {
    Tool::new(
        "read_manual",
        "Search the bundled programming and Studio guides by heading, symbol or phrase. Omit topic to search all guides. Read a match using its topic and start_line. Without arguments, list the guides.",
        Effect::ReadOnly,
        object(json!({
            "topic": {"type":"string", "enum": MANUALS.iter().map(|m| m.topic).collect::<Vec<_>>()},
            "query": {"type":"string","minLength":1,"maxLength":100},
            "start_line": {"type":"integer", "minimum":1, "description":"First line to read. Defaults to 1."},
            "line_count": {"type":"integer", "minimum":1, "maximum":80, "description":"Maximum lines to return. Defaults to 40."}
        }), &[]),
        read_manual,
    )
}

fn read_manual(_: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    if let Some(query) = a.str("query") {
        return search(a.str("topic"), query);
    }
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

/// Prefer heading and literal matches. Return short excerpts with stable locations
/// so the caller can page through the passage without loading the whole guide.
fn search(topic: Option<&str>, query: &str) -> Result<ToolOutput, String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Err("Enter a heading, symbol or phrase.".into());
    }
    let words: Vec<_> = needle.split_whitespace().collect();
    let mut hits = Vec::new();
    for m in MANUALS.iter().filter(|m| topic.is_none_or(|t| m.topic == t)) {
        let mut heading = "";
        let mut fenced = false;
        for (i, line) in m.text.lines().enumerate() {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                continue;
            }
            let title = line.trim_start_matches('#');
            let is_heading = !fenced && title.len() < line.len() && title.starts_with(' ');
            if is_heading {
                heading = title.trim();
            }
            let lower = line.to_lowercase();
            if words.iter().all(|word| lower.contains(word)) {
                let score = 2 * u8::from(lower.contains(&needle)) + u8::from(is_heading);
                hits.push((std::cmp::Reverse(score), m.topic, i + 1, heading, line.trim()));
            }
        }
    }
    hits.sort_unstable();
    if hits.is_empty() {
        return Ok(ToolOutput::text("No matches. Try a shorter symbol or list the topics with read_manual({})."));
    }
    let mut out = String::new();
    for (_, topic, line, heading, excerpt) in hits.into_iter().take(6) {
        let mut start = 0;
        if excerpt.chars().count() > 180 {
            let at = excerpt.split_whitespace().position(|w| w.to_lowercase().contains(words[0])).unwrap_or(0);
            start = at.saturating_sub(5);
        }
        let visible = excerpt.split_whitespace().skip(start).take(35).collect::<Vec<_>>().join(" ");
        let _ = writeln!(out, "{topic}:{line} [{heading}] {}", visible.chars().take(180).collect::<String>());
    }
    Ok(ToolOutput::text(out))
}
