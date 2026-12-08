//! Ferrite's AI game designer backend.
//!
//! * [`tools`]: one registry of tools (name, model-facing description, JSON
//!   schema, handler) that operate on a [`Workspace`]: one emulated
//!   [`zx::Machine`] plus a project directory that every file tool is
//!   confined to.
//! * [`mcp`]: an MCP server (official `rmcp` SDK) exposing the registry over
//!   stdio or streamable HTTP (the `ferrite-mcp` binary).
//! * [`designer`]: the agent loop that calls the Claude API with the same
//!   tools, for the desktop app's "AI game designer" panel, and
//!   [`designer::cli`], which drives the user's logged-in Claude Code or
//!   Codex CLI with them instead (their subscription, no API key).
//!
//! See README.md for the tool list, setup and the privacy note.

pub mod designer;
pub mod keys;
pub mod mcp;
/// Screen OCR (moved to zx-unit, which the test runner shares).
pub use zx_unit::ocr;
pub mod project;
pub mod schema;
pub mod tools;
pub mod workspace;

pub use tools::{Content, Registry, ToolOutput};
pub use workspace::{SharedWorkspace, Workspace};
