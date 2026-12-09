//! `run_tests`: the project's Z80 unit tests (`tests/*.toml`, zx-unit).
//! The runner builds the current sources and loads them into machines of
//! its own; the shared machine is not touched.

use std::io;

use serde_json::json;
use zx_unit::{Options, ProjectFiles};

use super::machine::LONG_RUN;
use super::{ApprovalKind, ApprovalRequest, Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

/// Passing tests listed one per line before they are only counted.
const MAX_PASSES: usize = 40;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "run_tests",
            "Run the project's Z80 unit tests (tests/*.toml): pass/fail per test, expected vs actual for each failure, \
             and the T-states each routine took. Builds the current sources, loads them into a fresh machine of the \
             project's model (stopped at the entry point, screen cleared, at the top of a frame) and runs every test \
             from that same state; the shared machine is not touched. Format of a test file: optional model = \"128k\" \
             and [setup] (call = \"init\", registers, memory, sp: before each test); then [[test]] tables: name, \
             routine (label), registers = { A = 7, HL = \"buf\" }, memory = [{ address = \"x\", value = 1000, size = 2 }], \
             expect = { HL = 42, flags = \"Z NC\" } (or { value, mask }), expect_memory = [{ address = \"result\", hex = \
             \"2A 00\" }] (value/size, bytes, text too), expect_text = \"SCORE\" (or { row = 0, equals = \"...\", glyphs = \
             \"GLYPHS\" }), expect_screen = [{ x = 0, y = 0, w = 2, h = 1, attrs = 0x47 }] (cells; pixels = hex for the \
             bitmap; png = \"tests/shots/a.png\"), max_cost = 2500 (T-states), stop = \"limit\" / returns = false for \
             routines that must not return, max_tstates (run limit, default 2 frames).",
            Effect::Machine,
            object(
                json!({
                    "filter": {"type": "string", "description": "Only tests whose name or routine contains this text (case-insensitive)."},
                    "file": {"type": "string", "description": "Only this test file (e.g. tests/maths.toml)."},
                    "update_snapshots": {"type": "boolean", "description": "Write the PNG snapshots (png = ...) that are missing or differ instead of failing. Default false."}
                }),
                &[],
            ),
            run_tests,
        )
        .approval(approval),
    ]
}

/// The workspace as a zx-unit project: reads and writes stay inside it.
struct Confined<'a>(&'a Workspace);

impl ProjectFiles for Confined<'_> {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.0.read(path).map_err(io::Error::other)
    }

    fn test_files(&self) -> Vec<String> {
        let Ok(dir) = self.0.resolve(zx_unit::project::TESTS_DIR) else { return Vec::new() };
        let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
        let mut out: Vec<String> = rd
            .flatten()
            // file_type() does not follow links: links are left out.
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| format!("{}/{}", zx_unit::project::TESTS_DIR, e.file_name().to_string_lossy()))
            .filter(|p| zx_unit::project::is_test_file(p))
            .collect();
        out.sort();
        out
    }

    fn write(&self, path: &str, data: &[u8]) -> io::Result<()> {
        self.0.write(path, data).map(|_| ()).map_err(io::Error::other)
    }

    fn list(&self, dir: &str) -> io::Result<Vec<String>> {
        let p = if dir.is_empty() || dir == "." { self.0.root().to_path_buf() } else { self.0.resolve(dir).map_err(io::Error::other)? };
        let mut out: Vec<String> = std::fs::read_dir(p)?
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .collect();
        out.sort();
        Ok(out)
    }
}

fn options(ws: &Workspace, a: &Args) -> Options {
    Options {
        filter: a.str("filter").map(str::to_string),
        file: a.str("file").map(str::to_string),
        update_snapshots: a.bool_or("update_snapshots", false),
        cancel: Some(ws.cancel.clone()),
        ..Default::default()
    }
}

/// The selected tests' files, parsed (for the approval classifier).
fn selected(ws: &Workspace, a: &Args) -> Vec<zx_unit::TestFile> {
    let p = Confined(ws);
    let o = options(ws, a);
    p.test_files()
        .into_iter()
        .filter(|f| o.file.as_deref().is_none_or(|w| f == w || f.trim_start_matches("tests/") == w))
        .filter_map(|f| p.read(&f).ok().map(|b| zx_unit::spec::parse(&f, &String::from_utf8_lossy(&b))))
        .collect()
}

/// Snapshot files written with update_snapshots; a run past the long-run
/// limit (loading the game, then each test's limit).
fn approval(ws: &Workspace, a: &Args) -> Vec<ApprovalRequest> {
    let files = selected(ws, a);
    let filter = a.str("filter").map(str::to_ascii_lowercase);
    let tests: Vec<&zx_unit::TestSpec> = files
        .iter()
        .flat_map(|f| f.tests.iter())
        .filter(|t| filter.as_ref().is_none_or(|f| t.name.to_ascii_lowercase().contains(f) || t.routine.to_string().to_ascii_lowercase().contains(f)))
        .collect();
    let mut out = Vec::new();
    if a.bool_or("update_snapshots", false) {
        let mut paths: Vec<&str> = tests.iter().flat_map(|t| t.expect.screen.iter().filter_map(|s| s.png.as_deref())).collect();
        paths.sort();
        paths.dedup();
        for p in paths {
            let exists = ws.exists(p);
            out.push(ApprovalRequest {
                tool: "run_tests".into(),
                kind: if exists { ApprovalKind::OverwriteFile { path: p.into() } } else { ApprovalKind::CreateFile { path: p.into() } },
                summary: format!("{} the test snapshot {p} if it differs", if exists { "replace" } else { "write" }),
                proposal: None,
            });
        }
    }
    let frame = 69_888u64;
    let frames = 300
        + tests
            .iter()
            .map(|t| t.max_tstates.unwrap_or(zx_unit::call::DEFAULT_FRAMES * frame).div_ceil(frame).min(zx_unit::call::MAX_CALL_FRAMES))
            .sum::<u64>();
    if frames > LONG_RUN {
        out.push(ApprovalRequest {
            tool: "run_tests".into(),
            kind: ApprovalKind::LongRun { frames },
            summary: format!("run {} tests, up to {frames} frames ({:.0} emulated seconds)", tests.len(), frames as f64 / 50.0),
            proposal: None,
        });
    }
    out
}

fn run_tests(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let report = zx_unit::run_project(&Confined(ws), &options(ws, a));
    let text = report.text(MAX_PASSES);
    if report.build_error.is_some() {
        return Ok(ToolOutput::error(text));
    }
    let mut text = text;
    if report.results.is_empty() && a.str("filter").is_none() && a.str("file").is_none() {
        text.push_str(
            "Write tests in tests/<name>.toml ([[test]] tables, format in this tool's description); one per routine you \
             create or fix, with max_cost for routines in the frame loop.\n",
        );
    }
    Ok(ToolOutput::text(text))
}
