//! Specialist tools are looked up on demand in the Studio. The standalone MCP
//! server advertises the full catalogue for clients that manage their own context.
use super::{Args, Effect, Registry, Tool, ToolOutput, object};
use crate::Workspace;
use serde_json::json;
use std::sync::OnceLock;

pub(super) fn starter(name: &str) -> bool {
    matches!(
        name,
        "project_info"
            | "read_manual"
            | "read_file"
            | "patch_file"
            | "routines"
            | "run_build"
            | "run_frames"
            | "screen_text"
            | "studio_view"
            | "find_tools"
            | "use_tool"
    )
}

pub(super) fn tools() -> [Tool; 2] {
    [
        Tool::new(
            "find_tools",
            "Look up Ferrite tools by exact name or keywords (e.g. sprite, screenshot, new_project). Returns input schemas for up to three tools. Omit query for a list of names.",
            Effect::ReadOnly,
            object(json!({"query":{"type":"string","minLength":1,"maxLength":100}}), &[]),
            find,
        ),
        Tool::new(
            "use_tool",
            "Call a specialist tool found by find_tools. Supply its exact name and input object. Its usual validations and user approvals apply.",
            Effect::Writes,
            object(json!({"name":{"type":"string"}, "arguments":{"type":"object"}}), &["name", "arguments"]),
            |_, _| Err("Specialist calls must be resolved before approval.".into()),
        ),
    ]
}

fn find(_: &mut Workspace, args: &Args) -> Result<ToolOutput, String> {
    static CATALOGUE: OnceLock<Registry> = OnceLock::new();
    let tools = CATALOGUE.get_or_init(Registry::new).tools();
    let Some(query) = args.str("query") else {
        return Ok(ToolOutput::text(tools.iter().map(|t| t.name).collect::<Vec<_>>().join(", ")));
    };
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return Err("Enter a tool name or keywords.".into());
    }
    let mut hits = Vec::new();
    for t in tools {
        let description = t.description.to_ascii_lowercase();
        let mut score = 0;
        for word in query.split_whitespace() {
            if t.name.contains(word) {
                score += 4;
            } else if description.contains(word) {
                score += 1;
            }
        }
        if t.name == query {
            hits.clear();
            hits.push((1000, t));
            break;
        }
        if score > 0 {
            hits.push((score, t));
        }
    }
    hits.sort_by_key(|(score, t)| (std::cmp::Reverse(*score), t.name));
    if hits.is_empty() {
        return Ok(ToolOutput::text("No matching tools. Omit query to see all names."));
    }
    let schemas: Vec<_> = hits
        .iter()
        .take(3)
        .map(|(_, t)| {
            json!({
                "name": t.name, "description": t.description, "input_schema": t.schema,
                "call": if starter(t.name) { t.name } else { "use_tool" }
            })
        })
        .collect();
    Ok(ToolOutput::text(json!(schemas).to_string()))
}
