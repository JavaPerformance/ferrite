//! The tool registry shared by the MCP server and the designer loop.
//!
//! One definition per tool: a name, a description written for a model, a
//! JSON schema (`additionalProperties: false` everywhere), a handler that
//! runs on a [`Workspace`], and an approval classifier (which calls write
//! files or run for a long time, for the designer's approval hook).
//! Every input is validated against the schema before the handler runs.

mod anim;
mod assets;
// The pixel editor's operations (U5.1): gfx_pixel_info, gfx_edit.
mod pixel;
mod build;
// The clash studio (U5.2): clash_report, propose_colour_plan, ulaplus_palette.
mod clash;
mod files;
mod gfx;
mod iso;
// Time travel: history_seek, who_wrote, write_history (S4).
pub(crate) mod history;
mod machine;
mod manual;
mod discovery;
mod memmap;
// The performance view's numbers (S1 phase 3).
mod perf;
mod maps;
mod music;
// The robot playtester's results (S5).
mod playtest;
// Why did it crash? explain_crash, source_of, who_wrote_at (S8).
mod explain;
// Learning from the masters: study_summary, explain_routine, find_counters (S7).
mod study;
mod routine;
mod sfx;
mod source;
mod unit;

use std::panic::AssertUnwindSafe;

use serde_json::{Map, Value, json};

use crate::schema;
use crate::workspace::Workspace;

pub use build::expand_includes;

/// One piece of tool output.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    /// A PNG image (screenshots, previews).
    Image { png: Vec<u8>, width: u32, height: u32 },
}

/// What a tool returns. `is_error` results tell the model the call failed
/// (bad input, assembly errors...), so it can correct itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolOutput {
    pub content: Vec<Content>,
    pub is_error: bool,
}

impl ToolOutput {
    pub fn text(s: impl Into<String>) -> ToolOutput {
        ToolOutput { content: vec![Content::Text(truncate(s.into()))], is_error: false }
    }

    pub fn error(s: impl Into<String>) -> ToolOutput {
        ToolOutput { content: vec![Content::Text(truncate(s.into()))], is_error: true }
    }

    pub fn with_image(mut self, png: Vec<u8>, width: u32, height: u32) -> ToolOutput {
        self.content.push(Content::Image { png, width, height });
        self
    }

    /// All text parts joined (for logs and tests).
    pub fn text_content(&self) -> String {
        self.content
            .iter()
            .filter_map(|c| match c {
                Content::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn images(&self) -> impl Iterator<Item = &Vec<u8>> {
        self.content.iter().filter_map(|c| match c {
            Content::Image { png, .. } => Some(png),
            _ => None,
        })
    }
}

/// Longest text a tool returns; longer output is cut with a note (models
/// pay per token).
pub const MAX_TEXT: usize = 16_000;

fn truncate(s: String) -> String {
    if s.len() <= MAX_TEXT {
        return s;
    }
    let mut cut = MAX_TEXT;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    let rest = s[cut..].lines().count();
    format!("{}\n[... output truncated: about {rest} more lines. Ask for a narrower range.]", &s[..cut])
}

/// How a tool affects the world (MCP annotations, approval defaults).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Only reads the machine or the project.
    ReadOnly,
    /// Changes the emulated machine (not the disk).
    Machine,
    /// Writes files in the project directory.
    Writes,
}

/// Something the designer's approval hook is asked about before a tool
/// runs (see `designer::ApprovalPolicy`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub tool: String,
    pub kind: ApprovalKind,
    /// One line for the UI.
    pub summary: String,
    /// A file write's contents before and after (the UI shows the diff),
    /// when the tool knows them up front (write_file, patch_file).
    pub proposal: Option<Proposal>,
}

/// What a file write would change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub path: String,
    /// The file now (None: it does not exist yet).
    pub before: Option<Vec<u8>>,
    pub after: Vec<u8>,
    /// Graphics assets: a picture of each changed item, before and after
    /// (empty for other files).
    pub pictures: Vec<ProposalPicture>,
}

/// One changed item of a graphics proposal (`gfx_propose`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposalPicture {
    /// "mite_a (changed)", "spark (added)", "old (removed)".
    pub label: String,
    /// PNG of the item now; None when it is new.
    pub before: Option<Vec<u8>>,
    /// PNG after, the changed pixels outlined; None when it is removed.
    pub after: Option<Vec<u8>>,
    /// "2 pixels; +0 bytes, ZX0 +1, +0 T a frame".
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApprovalKind {
    /// A new file in the project.
    CreateFile { path: String },
    /// An existing project file is replaced or edited.
    OverwriteFile { path: String },
    /// A build writes its tape files (replacing earlier ones).
    BuildOutput { paths: Vec<String> },
    /// The emulator runs this many frames (50 per emulated second).
    LongRun { frames: u64 },
}

type Handler = fn(&mut Workspace, &Args) -> Result<ToolOutput, String>;
type Classifier = fn(&Workspace, &Args) -> Vec<ApprovalRequest>;

/// One tool.
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON schema of the input object.
    pub schema: Value,
    pub effect: Effect,
    run: Handler,
    approval: Classifier,
}

fn no_approval(_: &Workspace, _: &Args) -> Vec<ApprovalRequest> {
    Vec::new()
}

impl Tool {
    fn new(name: &'static str, description: &'static str, effect: Effect, schema: Value, run: Handler) -> Tool {
        Tool { name, description, schema, effect, run, approval: no_approval }
    }

    fn approval(mut self, f: Classifier) -> Tool {
        self.approval = f;
        self
    }
}

/// An object schema with `additionalProperties: false`.
pub(crate) fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

/// All tools, in a fixed order (the order is part of the prompt prefix the
/// designer caches, so it must not change between requests).
pub struct Registry {
    tools: Vec<Tool>,
}

impl Default for Registry {
    fn default() -> Self {
        Registry::new()
    }
}

impl Registry {
    pub fn new() -> Registry {
        let mut tools = Vec::new();
        tools.extend(build::tools());
        tools.extend(files::tools());
        tools.push(manual::tool());
        tools.extend(machine::tools());
        tools.extend(source::tools());
        tools.extend(routine::tools());
        tools.extend(unit::tools());
        tools.extend(gfx::tools());
        tools.extend(assets::tools());
        tools.extend(pixel::tools());
        tools.extend(anim::tools());
        tools.extend(clash::tools());
        tools.extend(music::tools());
        tools.extend(sfx::tools());
        tools.extend(maps::tools());
        tools.extend(iso::tools());
        tools.extend(history::tools());
        tools.extend(playtest::tools());
        tools.extend(memmap::tools());
        tools.extend(perf::tools());
        tools.extend(explain::tools());
        tools.extend(study::tools());
        Registry { tools }
    }

    /// The same registry with a small advertised surface for the built-in Designer.
    pub fn designer() -> Self {
        let mut registry = Self::new();
        registry.tools.extend(discovery::tools());
        registry
    }

    pub fn advertised_tools(&self) -> impl Iterator<Item = &Tool> {
        let compact = self.get("find_tools").is_some();
        self.tools.iter().filter(move |t| !compact || discovery::starter(t.name))
    }

    /// Resolve a Designer tool call before classifying its effects or showing it
    /// for approval. Direct calls from saved conversations still work.
    pub fn resolve_call(&self, mut name: String, mut input: Value) -> Result<(String, Value), String> {
        self.validate(&name, &input)?;
        if name == "use_tool" {
            name = input["name"].as_str().unwrap().to_owned();
            if discovery::starter(&name) {
                return Err(format!("Call {name} directly."));
            }
            input = input["arguments"].take();
            self.validate(&name, &input).map_err(|e| format!("{name}: {e}"))?;
        }
        Ok((name, input))
    }

    pub fn tools(&self) -> &[Tool] {
        &self.tools
    }

    pub fn get(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|t| t.name == name)
    }

    /// Validate the input against the tool's schema.
    pub fn validate(&self, name: &str, input: &Value) -> Result<(), String> {
        let tool = self.get(name).ok_or_else(|| format!("unknown tool '{name}'"))?;
        schema::validate(&tool.schema, input)
    }

    /// What the approval hook must allow before this call runs (empty:
    /// nothing to ask). Assumes the input is valid.
    pub fn approvals(&self, ws: &Workspace, name: &str, input: &Value) -> Vec<ApprovalRequest> {
        let (Some(tool), Some(obj)) = (self.get(name), input.as_object()) else { return Vec::new() };
        (tool.approval)(ws, &Args(obj))
    }

    /// Validate and run a tool. Failures (unknown tool, invalid input, a
    /// tool error, even a panic) come back as an error output.
    pub fn call(&self, ws: &mut Workspace, name: &str, input: &Value) -> ToolOutput {
        let Some(tool) = self.get(name) else {
            return ToolOutput::error(format!("unknown tool '{name}'"));
        };
        if let Err(e) = schema::validate(&tool.schema, input) {
            return ToolOutput::error(format!("invalid input for {name}: {e}"));
        }
        let empty = Map::new();
        let obj = input.as_object().unwrap_or(&empty);
        let args = Args(obj);
        let run = tool.run;
        match std::panic::catch_unwind(AssertUnwindSafe(|| run(ws, &args))) {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => ToolOutput::error(e),
            Err(p) => {
                let msg = p
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| p.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "unknown".into());
                ToolOutput::error(format!("internal error in {name}: {msg}"))
            }
        }
    }
}

/// Typed access to a validated input object.
pub struct Args<'a>(pub &'a Map<String, Value>);

impl<'a> Args<'a> {
    pub fn has(&self, k: &str) -> bool {
        self.0.get(k).is_some_and(|v| !v.is_null())
    }

    pub fn str(&self, k: &str) -> Option<&'a str> {
        self.0.get(k).and_then(Value::as_str)
    }

    pub fn req_str(&self, k: &str) -> Result<&'a str, String> {
        self.str(k).ok_or_else(|| format!("missing '{k}'"))
    }

    pub fn int(&self, k: &str) -> Option<i64> {
        self.0.get(k).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
    }

    pub fn u64_or(&self, k: &str, default: u64) -> u64 {
        self.int(k).map(|v| v.max(0) as u64).unwrap_or(default)
    }

    pub fn bool_or(&self, k: &str, default: bool) -> bool {
        self.0.get(k).and_then(Value::as_bool).unwrap_or(default)
    }

    pub fn value(&self, k: &str) -> Option<&'a Value> {
        self.0.get(k).filter(|v| !v.is_null())
    }

    pub fn array(&self, k: &str) -> &'a [Value] {
        self.0.get(k).and_then(Value::as_array).map(|v| &v[..]).unwrap_or(&[])
    }

    pub fn strings(&self, k: &str) -> Vec<String> {
        self.array(k).iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
    }

    /// An address field: an integer, or a string number / symbol.
    pub fn addr(&self, ws: &Workspace, k: &str) -> Result<Option<u16>, String> {
        match self.value(k) {
            None => Ok(None),
            Some(v) => addr_value(ws, v).map(Some).map_err(|e| format!("{k}: {e}")),
        }
    }
}

/// An address given as a JSON integer or a string (number or symbol).
pub fn addr_value(ws: &Workspace, v: &Value) -> Result<u16, String> {
    if let Some(n) = v.as_i64() {
        return u16::try_from(n).map_err(|_| format!("address {n} is out of range (0-65535)"));
    }
    if let Some(s) = v.as_str() {
        return ws.address(s);
    }
    Err("an address is a number or a label".into())
}

/// The schema of an address field.
pub(crate) fn addr_schema(description: &str) -> Value {
    json!({"type": ["integer", "string"], "description": description})
}
