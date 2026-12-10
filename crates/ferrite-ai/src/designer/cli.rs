//! The designer driven by the user's logged-in AI CLI instead of the API:
//! Claude Code (`claude`, the user's Claude plan) or Codex (`codex`, the
//! user's ChatGPT plan). No API key; the panel, the tools and the machine on
//! screen are the same as with [`DesignerSession`](super::DesignerSession).
//!
//! Each [`CliSession::send`]:
//! 1. starts an MCP server ([`McpHttpServer`], 127.0.0.1, a fresh bearer
//!    token) on the session's workspace, with the API loop's approval
//!    classifier and policy (file writes and long runs wait for the user in
//!    the panel; a refusal is an error result the model sees), a tool
//!    activity callback (the panel's tool cards and screenshot thumbnails
//!    come from the server, whatever the CLI's stream format), a stop
//!    token and the message's step limit ([`CliConfig::max_steps`] tool
//!    calls: later calls are answered "stop and summarise"; a CLI that
//!    keeps calling is stopped after [`STEP_GRACE`] more);
//! 2. runs the CLI in the project directory, in a process group of its
//!    own, with only that server and its own tools switched off (see
//!    [`claude_args`] and [`codex_args`] for the exact command lines);
//! 3. turns the CLI's JSONL output into [`DesignerEvent`]s (text and
//!    reasoning as they stream, usage, notices, errors with the CLI's own
//!    message), keeping partial lines and ignoring unknown events;
//! 4. records the CLI's session id in `.ferrite/` so the next send resumes
//!    the same conversation (`--resume` / `codex exec resume`).
//!
//! Stop ([`CancelHandle::cancel`]) cancels the server's token (a running
//! tool stops at the next frame, later calls are refused) and signals the
//! CLI's process group (SIGINT, then SIGTERM, then SIGKILL). The child also
//! dies with the app (Linux `PR_SET_PDEATHSIG`, and [`stop_all`] at exit).
//!
//! If the project has a conversation from the API backend and no CLI
//! session yet, the first message carries a compact transcript of its text
//! (no tool payloads) so "carry on" works.
//!
//! Nothing here reads or writes the user's `~/.claude` or `~/.codex`
//! configuration or MCP registrations: everything is given per invocation.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{
    AllowAll, ApprovalPolicy, CONVERSATION_FILE, CancelHandle, DesignerError, DesignerEvent, SendOutcome, StopKind, Usage,
    prompt, thumbnail,
};
use crate::mcp::{FerriteMcp, McpHttpServer, StepBudget, ToolActivity};
use crate::workspace::{RESERVED_DIR, SharedWorkspace};

#[path = "cli_gemini.rs"]
mod gemini;
#[path = "cli_studio.rs"]
mod studio;
pub use studio::studio_prompt;

/// The environment variable that carries the MCP bearer token to Codex.
pub const TOKEN_ENV: &str = "FERRITE_MCP_TOKEN";
/// Longest transcript handed over from an API conversation (characters).
pub const HANDOFF_MAX_CHARS: usize = 20_000;
/// Claude Code's model when the user has not chosen one.
pub const CLAUDE_CODE_DEFAULT_MODEL: &str = "opus";
/// The stored model choice meaning "the CLI's own default" (no `--model`).
pub const CLI_DEFAULT_MODEL: &str = "default";
/// Summarise the conversation when it nears this many tokens (default).
pub const DEFAULT_COMPACT_AT_TOKENS: u64 = 160_000;
/// The smallest auto-compact window Claude Code accepts (2.1.x: "auto, or
/// at least 100k tokens"; a smaller one is raised to this, with a warning).
pub const CLAUDE_MIN_COMPACT_WINDOW: u64 = 100_000;
/// Tool calls a CLI may still make after the step limit (each refused with
/// "stop and summarise") before Ferrite stops it.
pub const STEP_GRACE: u32 = 5;

/// The `--model` for a stored Claude Code model choice: "" (never chosen)
/// is Opus, [`CLI_DEFAULT_MODEL`] is Claude Code's own default (None: no
/// `--model`), anything else is passed as given (an alias or a full name).
pub fn claude_code_model(choice: &str) -> Option<String> {
    match choice.trim() {
        "" => Some(CLAUDE_CODE_DEFAULT_MODEL.into()),
        c if c.eq_ignore_ascii_case(CLI_DEFAULT_MODEL) => None,
        c => Some(c.into()),
    }
}

/// Which CLI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CliKind {
    ClaudeCode,
    Codex,
    Gemini,
}

impl CliKind {
    /// The executable's name.
    pub fn program(self) -> &'static str {
        match self {
            CliKind::ClaudeCode => "claude",
            CliKind::Codex => "codex",
            CliKind::Gemini => "gemini",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            CliKind::ClaudeCode => "Claude Code",
            CliKind::Codex => "Codex",
            CliKind::Gemini => "Gemini CLI",
        }
    }

    /// Where the session id and totals are kept in the project.
    pub fn state_file(self) -> &'static str {
        match self {
            CliKind::ClaudeCode => ".ferrite/claude-code-session.json",
            CliKind::Codex => ".ferrite/codex-session.json",
            CliKind::Gemini => ".ferrite/gemini-session.json",
        }
    }

    /// What to do when the CLI is not logged in.
    pub fn login_hint(self) -> &'static str {
        match self {
            CliKind::ClaudeCode => {
                "If Claude Code is not logged in: run `claude` once in a terminal and log in (/login); Ferrite uses that login."
            }
            CliKind::Gemini => "Run `gemini` in a terminal and choose Login with Google, then try the request again.",
            CliKind::Codex => "If Codex is not logged in: run `codex login` once in a terminal; Ferrite uses that login.",
        }
    }
}

/// Settings of a CLI session. Construct with [`CliConfig::new`].
#[derive(Clone, Debug)]
pub struct CliConfig {
    pub kind: CliKind,
    /// The executable; None: [`find_program`].
    pub program: Option<PathBuf>,
    /// None: the CLI's default model. [`CliConfig::new`]: Opus for Claude
    /// Code (see [`claude_code_model`]), Codex's default for Codex.
    pub model: Option<String>,
    /// low, medium, high, xhigh, max (`--effort` / `model_reasoning_effort`).
    pub effort: Option<String>,
    /// Tool calls one message may make (the MCP server refuses later ones
    /// with "stop and summarise"; Claude Code also gets `--max-turns` a
    /// little above it, and a CLI that keeps calling is stopped after
    /// [`STEP_GRACE`] refused calls).
    pub max_steps: u32,
    /// Summarise the conversation when it nears this many tokens: Claude
    /// Code's `CLAUDE_CODE_AUTO_COMPACT_WINDOW` (at least
    /// [`CLAUDE_MIN_COMPACT_WINDOW`]; it compacts a little before the
    /// window is full), Codex's `model_auto_compact_token_limit`. 0: the
    /// CLI's own default.
    pub compact_at_tokens: u64,
    pub thumbnail_width: u32,
    /// More environment for the CLI (tests).
    pub env: Vec<(String, String)>,
    /// Hand a saved API conversation over on the first message.
    pub handoff: bool,
    /// After Stop: SIGINT, SIGTERM at half this, SIGKILL at this.
    pub stop_grace: Duration,
}

impl CliConfig {
    pub fn new(kind: CliKind) -> CliConfig {
        CliConfig {
            kind,
            program: None,
            model: match kind {
                CliKind::ClaudeCode => Some(CLAUDE_CODE_DEFAULT_MODEL.into()),
                CliKind::Codex | CliKind::Gemini => None,
            },
            effort: None,
            max_steps: super::DEFAULT_MAX_STEPS,
            compact_at_tokens: DEFAULT_COMPACT_AT_TOKENS,
            thumbnail_width: 176,
            env: Vec::new(),
            handoff: kind != CliKind::Gemini,
            stop_grace: Duration::from_secs(4),
        }
    }
}

// ------------------------------------------------------------ detection

/// A CLI found on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliInfo {
    pub path: PathBuf,
    /// The first line of `--version`.
    pub version: String,
}

fn is_executable(p: &Path) -> bool {
    let Ok(md) = std::fs::metadata(p) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        md.is_file() && md.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        md.is_file()
    }
}

/// `name` on PATH, else in the usual per-user install directories
/// (`~/.local/bin`, `~/.claude/local`, ...; a desktop launcher may start
/// Ferrite with a shorter PATH than the user's shell has).
pub fn find_program(name: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        ["exe", "cmd", "bat"].iter().map(|e| format!("{name}.{e}")).collect()
    } else {
        vec![name.to_string()]
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from) {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".claude/local"));
        dirs.push(home.join(".npm-global/bin"));
        dirs.push(home.join("bin"));
    }
    dirs.extend(["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin"].map(PathBuf::from));
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| is_executable(p))
}

/// Run a short local command (`--version`, `features list`) with a time
/// limit; its stdout.
fn run_short(program: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    process_setup(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", program.display()))?;
    let mut out = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = out.as_mut() {
            let _ = o.read_to_string(&mut s);
        }
        s
    });
    let t0 = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if t0.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                signal_group(child.id(), Signal::Kill);
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} {} did not answer in time", program.display(), args.join(" ")));
            }
        }
    };
    let stdout = reader.join().unwrap_or_default();
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        return Err(format!("{} {}: {} {}", program.display(), args.join(" "), status, err.trim()));
    }
    Ok(stdout)
}

/// Find the CLI (`program`, else [`find_program`]) and ask its version.
/// Only runs `--version` (nothing is sent anywhere).
pub fn detect(kind: CliKind, program: Option<&Path>) -> Result<CliInfo, String> {
    let path = match program {
        Some(p) if is_executable(p) => p.to_path_buf(),
        Some(p) => return Err(format!("{} is not an executable file", p.display())),
        None => find_program(kind.program()).ok_or_else(|| format!("`{}` was not found on PATH", kind.program()))?,
    };
    let out = run_short(&path, &["--version"], Duration::from_secs(10))?;
    let version = out.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
    Ok(CliInfo { path, version })
}

/// The features `codex features list` knows (name, not removed), if it
/// answers. Only these are switched off (an unknown name would fail the
/// run on another version).
fn codex_features(program: &Path) -> Option<HashSet<String>> {
    let out = run_short(program, &["features", "list"], Duration::from_secs(15)).ok()?;
    let set: HashSet<String> = out
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let name = w.next()?;
            let stage = w.next().unwrap_or("");
            (stage != "removed" && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')).then(|| name.to_string())
        })
        .collect();
    (!set.is_empty()).then_some(set)
}

// ------------------------------------------------------------ processes

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signal {
    Interrupt,
    Terminate,
    Kill,
}

/// The child runs in a process group of its own (Stop signals the whole
/// group) and, on Linux, gets SIGTERM if the app dies.
fn process_setup(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        #[cfg(target_os = "linux")]
        {
            let parent = std::process::id();
            // SAFETY: only async-signal-safe calls between fork and exec.
            unsafe {
                cmd.pre_exec(move || {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    if libc::getppid() as u32 != parent {
                        libc::_exit(1);
                    }
                    Ok(())
                });
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
        cmd.creation_flags(0x0000_0200 | 0x0800_0000);
    }
}

fn signal_group(pid: u32, sig: Signal) {
    #[cfg(unix)]
    {
        let s = match sig {
            Signal::Interrupt => libc::SIGINT,
            Signal::Terminate => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
        };
        // SAFETY: plain syscall; a negative pid names the process group.
        unsafe {
            libc::kill(-(pid as libc::pid_t), s);
        }
    }
    #[cfg(windows)]
    if sig == Signal::Kill {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(unix)]
fn group_alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the group exists.
    unsafe { libc::kill(-(pid as libc::pid_t), 0) == 0 }
}

#[cfg(not(unix))]
fn group_alive(_pid: u32) -> bool {
    false
}

/// Process groups of running CLIs (for [`stop_all`]).
static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

struct Running(u32);

impl Running {
    fn register(pid: u32) -> Running {
        RUNNING.lock().unwrap_or_else(|e| e.into_inner()).push(pid);
        Running(pid)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| *p != self.0);
    }
}

/// Stop every CLI this process started (the app calls this on exit):
/// SIGTERM to each group, SIGKILL to what is left after a second.
pub fn stop_all() {
    let pids: Vec<u32> = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if pids.is_empty() {
        return;
    }
    for p in &pids {
        signal_group(*p, Signal::Terminate);
    }
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(1) && pids.iter().any(|p| group_alive(*p)) {
        std::thread::sleep(Duration::from_millis(20));
    }
    for p in &pids {
        signal_group(*p, Signal::Kill);
    }
}

// ------------------------------------------------------------ command lines

/// The designer prompt plus a note on how the tools appear in this CLI.
pub fn system_prompt(kind: CliKind) -> String {
    let note = match kind {
        CliKind::Gemini => "You are running in Gemini CLI through the user's Google login. Use the Ferrite MCP server for all project, emulator and manual access. Read the JSON-encoded request literally. Respect Ferrite's approval decisions.",
        CliKind::ClaudeCode => {
            "# This session\n\nYou are running inside Claude Code, signed in with the person's own Claude plan. Your only tools are Ferrite's, from the MCP server \"ferrite\": Claude Code names them mcp__ferrite__<tool> (for example mcp__ferrite__find_tools); the tool names in these instructions are the part after that prefix. Claude Code's own tools (shell, file editing, web) are switched off. Ferrite asks the person before calls that write files or run the machine for a long time; when a call comes back \"Not run: the user did not allow this\", respect that: adjust or ask."
        }
        CliKind::Codex => {
            "# This session\n\nYou are running inside Codex, signed in with the person's own ChatGPT plan. Work only through Ferrite's tools from the MCP server \"ferrite\" (the tool names in these instructions are its tool names). Do not run shell commands or edit files with apply_patch: the shell is switched off, the sandbox is read-only, and Ferrite's file tools are the way to change the project (they are confined to it, and the person approves writes in Ferrite's panel). When a call comes back \"Not run: the user did not allow this\", respect that: adjust or ask."
        }
    };
    format!("{}\n\n{note}", prompt::SYSTEM_PROMPT)
}

/// Claude Code's arguments (`claude` + these):
///
/// ```text
/// -p --input-format stream-json --output-format stream-json --verbose
///    --include-partial-messages --tools "" --strict-mcp-config
///    --mcp-config <project>/.ferrite/claude-mcp-<random>.json
///    --allowedTools mcp__ferrite__* --permission-mode dontAsk
///    --permission-prompts none --setting-sources project,local
///    --disable-slash-commands --system-prompt <designer prompt>
///    --max-turns <max_steps + 2 x STEP_GRACE>
///    [--model M] [--effort E] [--resume <session id>]
/// ```
///
/// with the environment of [`claude_env`]. `--max-turns` is only a
/// backstop: a turn without a tool call ends the run, so turns never
/// outnumber tool calls by more than one, and the MCP server's step limit
/// comes first.
///
/// No built-in tools; only Ferrite's MCP server (no other MCP config, user
/// settings, plugins or hooks), its tools pre-allowed (the approval happens
/// in Ferrite), anything else denied without a prompt. `--system-prompt`
/// replaces Claude Code's default prompt, which is written for its own
/// (here disabled) coding tools: the model gets the same instructions as
/// with the API backend, and the plan's context is not spent on rules for
/// tools that do not exist. The user's message goes in on stdin
/// (stream-json), the MCP token in a 0600 file, not on the command line.
pub fn claude_args(cfg: &CliConfig, mcp_config: &Path, resume: Option<&str>) -> Vec<OsString> {
    claude_turn_args(cfg, Some(mcp_config), resume)
}

fn claude_turn_args(cfg: &CliConfig, mcp_config: Option<&Path>, resume: Option<&str>) -> Vec<OsString> {
    let mut a = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
        "--tools", "", "--strict-mcp-config", "--mcp-config"].map(OsString::from).to_vec();
    let (instructions, max_turns) = if let Some(path) = mcp_config {
        a.push(path.into());
        a.extend(["--include-partial-messages", "--allowedTools", "mcp__ferrite__*"].map(OsString::from));
        (system_prompt(CliKind::ClaudeCode), cfg.max_steps.max(1) + 2 * STEP_GRACE)
    } else {
        a.extend([r#"{"mcpServers":{}}"#, "--no-session-persistence"].map(OsString::from));
        (studio::INSTRUCTIONS.to_string(), 1)
    };
    a.extend(["--permission-mode", "dontAsk", "--permission-prompts", "none",
        "--setting-sources", "project,local", "--disable-slash-commands", "--system-prompt"].map(OsString::from));
    a.extend([instructions.into(), "--max-turns".into(), max_turns.to_string().into()]);
    if let Some(m) = cfg.model.as_deref().filter(|m| !m.trim().is_empty()) {
        a.extend(["--model".into(), m.trim().into()]);
    }
    if let Some(e) = cfg.effort.as_deref().filter(|e| !e.trim().is_empty()) {
        a.extend(["--effort".into(), e.trim().into()]);
    }
    if let Some(id) = resume {
        a.extend(["--resume".into(), id.into()]);
    }
    a
}

/// Environment changes for Claude Code: long MCP calls (a long run, an
/// approval the user is still thinking about) must not move to the
/// background (in `-p` their result would be lost) or time out; and an
/// `ANTHROPIC_API_KEY` in Ferrite's environment must not replace the
/// user's subscription login.
const CLAUDE_ENV: &[(&str, &str)] = &[
    ("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS", "0"),
    ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
    ("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT", "0"),
];
const CLAUDE_ENV_REMOVE: &[&str] = &["ANTHROPIC_API_KEY"];

/// Claude Code's environment (set on the child; nothing is written to the
/// user's settings): [`CLAUDE_ENV`], and `CLAUDE_CODE_AUTO_COMPACT_WINDOW`
/// from [`CliConfig::compact_at_tokens`] (raised to Claude Code's minimum;
/// none for 0). A smaller window makes Claude Code summarise the
/// conversation (its hidden thinking, file reads and screenshots included)
/// sooner, so each later request re-reads less; the summary keeps less
/// detail than the full history.
pub fn claude_env(cfg: &CliConfig) -> Vec<(&'static str, String)> {
    let mut v: Vec<(&'static str, String)> = CLAUDE_ENV.iter().map(|(k, v)| (*k, v.to_string())).collect();
    if cfg.compact_at_tokens > 0 {
        v.push(("CLAUDE_CODE_AUTO_COMPACT_WINDOW", cfg.compact_at_tokens.max(CLAUDE_MIN_COMPACT_WINDOW).to_string()));
    }
    v
}
const CODEX_ENV_REMOVE: &[&str] = &["OPENAI_API_KEY", "CODEX_API_KEY"];

/// Codex features switched off when this Codex knows them: its shell, and
/// everything else that acts outside Ferrite's tools (connectors, plugins,
/// sub-agents, browser/computer use, memories written to ~/.codex, image
/// generation, automatic continuation, a shared background server).
pub const CODEX_DISABLE: &[&str] = &[
    "shell_tool",
    "unified_exec",
    "apps",
    "plugins",
    "remote_plugin",
    "tool_suggest",
    "skill_mcp_dependency_install",
    "memories",
    "multi_agent",
    "multi_agent_v2",
    "image_generation",
    "goals",
    "browser_use",
    "browser_use_external",
    "computer_use",
    "in_app_browser",
    "code_mode",
    "js_repl",
    "hooks",
    "daemon_auto_start",
];

/// A TOML basic string (for `-c key=value`).
pub fn toml_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => o.push_str(&format!("\\u{:04X}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Codex's arguments (`codex` + these), new session:
///
/// ```text
/// exec --json --skip-git-repo-check --ignore-user-config --ignore-rules
///      -C <project> -c sandbox_mode="read-only" -c approval_policy="never"
///      -c web_search="disabled" --disable shell_tool --disable unified_exec ...
///      -c mcp_servers.ferrite.url="http://127.0.0.1:PORT/mcp"
///      -c mcp_servers.ferrite.bearer_token_env_var="FERRITE_MCP_TOKEN"
///      -c mcp_servers.ferrite.default_tools_approval_mode="approve"
///      -c mcp_servers.ferrite.tool_timeout_sec=86400
///      -c mcp_servers.ferrite.startup_timeout_sec=30
///      -c mcp_servers.ferrite.required=true
///      -c developer_instructions="<designer prompt>"
///      [-c model_auto_compact_token_limit=N] [-c model_reasoning_effort="E"]
///      [-m M] -
/// ```
///
/// and to continue: `exec resume <same options without -C> <thread id> -`
/// (run in the project directory). The prompt is read from stdin (`-`).
/// `--ignore-user-config` keeps the user's own MCP servers, plugins and
/// settings out (their login is still used); the token comes from the
/// environment variable [`TOKEN_ENV`] of the child only. Ferrite's tools are
/// pre-approved for Codex (`approve`: no prompt that exec mode could not
/// answer) because Ferrite asks the user itself. `developer_instructions`
/// adds the designer prompt and keeps Codex's model-specific base
/// instructions (which define how it calls tools).
pub fn codex_args(
    cfg: &CliConfig,
    project: &Path,
    url: &str,
    resume: Option<&str>,
    features: Option<&HashSet<String>>,
) -> Vec<OsString> {
    codex_turn_args(cfg, project, Some(url), resume, features, None)
}

fn codex_turn_args(
    cfg: &CliConfig, project: &Path, mcp_url: Option<&str>, resume: Option<&str>,
    features: Option<&HashSet<String>>, image: Option<&Path>,
) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec!["exec".into()];
    if resume.is_some() {
        a.push("resume".into());
    }
    a.extend(["--json", "--skip-git-repo-check", "--ignore-user-config", "--ignore-rules"].map(OsString::from));
    if resume.is_none() {
        a.push("-C".into());
        a.push(project.as_os_str().to_owned());
    }
    let mut c = |k: &str, v: String| {
        a.push("-c".into());
        a.push(format!("{k}={v}").into());
    };
    c("sandbox_mode", toml_str("read-only"));
    c("approval_policy", toml_str("never"));
    c("web_search", toml_str("disabled"));
    if let Some(url) = mcp_url {
        c("mcp_servers.ferrite.url", toml_str(url));
        c("mcp_servers.ferrite.bearer_token_env_var", toml_str(TOKEN_ENV));
        c("mcp_servers.ferrite.default_tools_approval_mode", toml_str("approve"));
        c("mcp_servers.ferrite.tool_timeout_sec", "86400".into());
        c("mcp_servers.ferrite.startup_timeout_sec", "30".into());
        c("mcp_servers.ferrite.required", "true".into());
        c("developer_instructions", toml_str(&system_prompt(CliKind::Codex)));
    } else {
        c("developer_instructions", toml_str(studio::INSTRUCTIONS));
        c("mcp_servers", "{}".into());
    }
    if cfg.compact_at_tokens > 0 {
        c("model_auto_compact_token_limit", cfg.compact_at_tokens.to_string());
    }
    if let Some(e) = cfg.effort.as_deref().filter(|e| !e.trim().is_empty()) {
        c("model_reasoning_effort", toml_str(e.trim()));
    }
    if mcp_url.is_none() {
        a.push("--ephemeral".into());
        if let Some(image) = image {
            a.extend(["--image".into(), image.into()]);
        }
    }
    if let Some(f) = features {
        for name in CODEX_DISABLE.iter().filter(|n| f.contains(**n)) {
            a.push("--disable".into());
            a.push((*name).into());
        }
    }
    if let Some(m) = cfg.model.as_deref().filter(|m| !m.trim().is_empty()) {
        a.extend(["-m".into(), m.trim().into()]);
    }
    if let Some(id) = resume {
        a.push(id.into());
    }
    a.push("-".into());
    a
}

/// The MCP configuration file for Claude Code (URL and bearer token), mode
/// 0600 in `.ferrite/`, removed when dropped.
struct McpConfigFile(PathBuf);

impl Drop for McpConfigFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn random_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(Instant::now().elapsed().as_nanos() ^ std::process::id() as u128);
    h.finish()
}

fn write_mcp_config(ws: &SharedWorkspace, url: &str, token: &str) -> Result<McpConfigFile, DesignerError> {
    let w = ws.lock().unwrap_or_else(|e| e.into_inner());
    let io = |e: String| DesignerError::Io(format!("the MCP configuration for Claude Code: {e}"));
    // Leftovers of a crash hold dead tokens; tidy them away.
    if let Ok(dir) = w.resolve_internal(RESERVED_DIR)
        && let Ok(entries) = std::fs::read_dir(&dir)
    {
        for e in entries.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("claude-mcp-") && n.ends_with(".json") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let rel = format!("{RESERVED_DIR}/claude-mcp-{:016x}.json", random_u64());
    let path = w.resolve_internal(&rel).map_err(io)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io(e.to_string()))?;
    }
    let body = json!({"mcpServers": {"ferrite": {"type": "http", "url": url, "headers": {"Authorization": format!("Bearer {token}")}}}});
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut f = o.open(&path).map_err(|e| io(format!("{}: {e}", path.display())))?;
    let guard = McpConfigFile(path);
    f.write_all(body.to_string().as_bytes()).map_err(|e| io(e.to_string()))?;
    Ok(guard)
}

// ------------------------------------------------------------ handoff

/// A compact transcript of the project's API conversation: the text of the
/// person's and the designer's messages (no tool calls, results, reasoning
/// or images), the newest ones that fit in `max_chars`. With the number of
/// messages it covers.
pub fn handoff_transcript(ws: &SharedWorkspace, max_chars: usize) -> Option<(String, usize)> {
    let data = ws.lock().unwrap_or_else(|e| e.into_inner()).read_internal(CONVERSATION_FILE).ok()?;
    let v: Value = serde_json::from_slice(&data).ok()?;
    let mut entries: Vec<String> = Vec::new();
    for m in v.get("messages")?.as_array()? {
        let who = match m["role"].as_str() {
            Some("user") => "Person",
            Some("assistant") => "Designer",
            _ => continue,
        };
        let texts: Vec<&str> = match &m["content"] {
            Value::String(s) => vec![s.as_str()],
            Value::Array(blocks) => blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect(),
            _ => Vec::new(),
        };
        let t = texts
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty() && !t.starts_with("<system-reminder>"))
            .collect::<Vec<_>>()
            .join("\n\n");
        if !t.is_empty() {
            entries.push(format!("{who}: {t}"));
        }
    }
    if entries.is_empty() {
        return None;
    }
    let total = entries.len();
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0;
    for e in entries.iter().rev() {
        if used + e.chars().count() > max_chars {
            if kept.is_empty() {
                // One huge message: its end.
                let skip = e.chars().count() - max_chars;
                kept.push(format!("…{}", e.chars().skip(skip).collect::<String>()));
            }
            break;
        }
        used += e.chars().count() + 2;
        kept.push(e.clone());
    }
    kept.reverse();
    let omitted = total - kept.len();
    let mut s = String::new();
    if omitted > 0 {
        s.push_str(&format!("[{omitted} earlier messages are not shown]\n\n"));
    }
    s.push_str(&kept.join("\n\n"));
    Some((s, total))
}

/// The first message to a CLI that takes over an API conversation.
pub fn handoff_prompt(transcript: &str, message: &str) -> String {
    format!(
        "[Ferrite] This project already has a design conversation with Ferrite's AI designer (held earlier through the Claude API). \
Its text follows, without the tool calls and their results, so that you can carry on where it left off. Before you change anything, \
read DESIGN.md (read_file) and call project_info: the project's files are the current truth, the transcript is only context.\n\n\
<earlier_conversation>\n{transcript}\n</earlier_conversation>\n\nThe person's new message:\n\n{message}"
    )
}

// ------------------------------------------------------------ stream parsing

/// What a line of CLI output means to the session.
#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    Event(DesignerEvent),
    /// The CLI's session (thread) id, to resume.
    Session(String),
    Model(String),
    /// One model response's tokens.
    Usage(Usage),
    /// Claude Code's estimate of the session at API prices (not billed).
    ApiEquivalent(f64),
    /// The turn is over.
    Finished { stop: StopKind, text: String, error: Option<String> },
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// The text of a tool_result's content (a string or text blocks).
fn result_text(v: &Value) -> String {
    match v {
        Value::String(t) => t.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn when(resets_at: Option<f64>) -> String {
    let Some(t) = resets_at else { return String::new() };
    let secs = if t > 1e12 { t / 1000.0 } else { t };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let mins = ((secs - now) / 60.0).ceil();
    if mins <= 0.0 {
        String::new()
    } else if mins < 120.0 {
        format!("; it resets in {mins:.0} min")
    } else {
        format!("; it resets in {:.1} h", mins / 60.0)
    }
}

#[derive(Clone, Debug)]
enum Block {
    Text,
    Thinking,
    Tool { id: String, shown: bool },
    Other,
}

/// Claude Code's `--output-format stream-json` (with `--verbose
/// --include-partial-messages`): `system` (init with the session id,
/// api_retry, compact_boundary, permission_denied, informational),
/// `stream_event` (the Messages API stream events: text and thinking
/// deltas), `assistant` / `user` (whole messages, tool results), `result`
/// (end of the turn: is_error, total_cost_usd), `rate_limit_event`,
/// `auth_status`. Ferrite's own tool calls (`mcp__ferrite__*`) are not
/// shown from here: the MCP server reports them.
#[derive(Default)]
pub struct ClaudeStream {
    streamed: HashSet<String>,
    counted: HashSet<String>,
    msg: Option<String>,
    msg_usage: Usage,
    msg_text: String,
    blocks: HashMap<u64, Block>,
    /// Cards for tools that are not Ferrite's (normally none: they are
    /// denied), by tool_use id.
    foreign: HashMap<String, String>,
    requests: u32,
    last_text: String,
    pub auth_error: bool,
}

fn ferrite_tool(name: &str) -> bool {
    name.starts_with("mcp__ferrite__")
}

impl ClaudeStream {
    pub fn line(&mut self, line: &str) -> Vec<Parsed> {
        let mut out = Vec::new();
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { return out };
        let ev = |e: DesignerEvent| Parsed::Event(e);
        // Sub-agents' messages (there are none without the Agent tool).
        if !v["parent_tool_use_id"].is_null() {
            return out;
        }
        match v["type"].as_str().unwrap_or_default() {
            "system" => match v["subtype"].as_str().unwrap_or_default() {
                "init" => {
                    if let Some(id) = v["session_id"].as_str().filter(|i| !i.is_empty()) {
                        out.push(Parsed::Session(id.into()));
                    }
                    if let Some(m) = v["model"].as_str().filter(|m| !m.is_empty()) {
                        out.push(Parsed::Model(m.into()));
                    }
                    let servers = v["mcp_servers"].as_array().cloned().unwrap_or_default();
                    match servers.iter().find(|m| m["name"] == "ferrite") {
                        Some(m) if matches!(m["status"].as_str(), Some("connected") | Some("pending") | None) => {}
                        Some(m) => out.push(ev(DesignerEvent::Notice(format!(
                            "Ferrite's tools did not connect in Claude Code (status: {})",
                            s(&m["status"])
                        )))),
                        None if v.get("mcp_servers").is_some() => {
                            out.push(ev(DesignerEvent::Notice("Claude Code did not load Ferrite's tools".into())))
                        }
                        None => {}
                    }
                    for e in v["mcp_server_errors"].as_array().into_iter().flatten() {
                        out.push(ev(DesignerEvent::Notice(format!("Claude Code skipped MCP server {}: {}", s(&e["name"]), s(&e["message"])))));
                    }
                }
                "api_retry" => out.push(ev(DesignerEvent::Retrying {
                    attempt: v["attempt"].as_u64().unwrap_or(1) as u32,
                    max_attempts: v["max_retries"].as_u64().unwrap_or(0) as u32,
                    delay: Duration::from_millis(v["retry_delay_ms"].as_u64().unwrap_or(0)),
                    reason: match v["error_status"].as_u64() {
                        Some(st) => format!("{} (HTTP {st})", s(&v["error"])),
                        None => s(&v["error"]),
                    },
                    discard_partial: false,
                })),
                "compact_boundary" => out.push(ev(DesignerEvent::Compaction)),
                "permission_denied" => out.push(ev(DesignerEvent::Notice(format!(
                    "Claude Code refused {} (only Ferrite's tools are allowed)",
                    s(&v["tool_name"])
                )))),
                "informational" if matches!(v["level"].as_str(), Some("warning") | Some("notice")) => {
                    out.push(ev(DesignerEvent::Notice(format!("Claude Code: {}", s(&v["content"])))))
                }
                _ => {}
            },
            "stream_event" => self.stream_event(&v["event"], &mut out),
            "assistant" => {
                let m = &v["message"];
                let id = s(&m["id"]);
                let streamed = !id.is_empty() && self.streamed.contains(&id);
                if v["error"].as_str().is_some_and(|e| e.contains("auth")) {
                    self.auth_error = true;
                }
                for b in m["content"].as_array().into_iter().flatten() {
                    match b["type"].as_str().unwrap_or_default() {
                        "text" if !streamed => {
                            let t = s(&b["text"]);
                            self.last_text = t.clone();
                            out.push(ev(DesignerEvent::TextDelta(t)));
                        }
                        "thinking" if !streamed => out.push(ev(DesignerEvent::ThinkingDelta(s(&b["thinking"])))),
                        "tool_use" if !ferrite_tool(b["name"].as_str().unwrap_or_default()) => {
                            let (tid, name) = (s(&b["id"]), s(&b["name"]));
                            if !self.foreign.contains_key(&tid) {
                                out.push(ev(DesignerEvent::ToolCallStart { id: tid.clone(), name: name.clone() }));
                            }
                            out.push(ev(DesignerEvent::ToolCallReady { id: tid.clone(), name: name.clone(), input: b["input"].clone() }));
                            self.foreign.insert(tid, name);
                        }
                        _ => {}
                    }
                }
                if !streamed && !id.is_empty() && self.counted.insert(id) {
                    self.requests += 1;
                    if let Some(model) = m["model"].as_str().filter(|x| !x.is_empty()) {
                        out.push(Parsed::Model(model.into()));
                    }
                    out.push(Parsed::Usage(Usage::from_json(&m["usage"])));
                }
            }
            "user" => {
                for b in v["message"]["content"].as_array().into_iter().flatten() {
                    if b["type"] == "tool_result"
                        && let Some(name) = self.foreign.get(b["tool_use_id"].as_str().unwrap_or_default())
                    {
                        out.push(ev(DesignerEvent::ToolResult {
                            id: s(&b["tool_use_id"]),
                            name: name.clone(),
                            is_error: b["is_error"].as_bool().unwrap_or(false),
                            text: result_text(&b["content"]),
                            images: Vec::new(),
                        }));
                    }
                }
            }
            "result" => {
                if let Some(c) = v["total_cost_usd"].as_f64() {
                    out.push(Parsed::ApiEquivalent(c));
                }
                let denied: Vec<String> = v["permission_denials"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|d| s(&d["tool_name"]))
                    .filter(|n| !n.is_empty())
                    .collect();
                if !denied.is_empty() {
                    out.push(ev(DesignerEvent::Notice(format!(
                        "Claude Code refused {} (only Ferrite's tools are allowed)",
                        denied.join(", ")
                    ))));
                }
                let subtype = v["subtype"].as_str().unwrap_or("success");
                let is_error = v["is_error"].as_bool().unwrap_or(false) || subtype != "success";
                let text = v["result"].as_str().map(str::to_string).unwrap_or_else(|| self.last_text.clone());
                let (stop, error) = if is_error {
                    let errors: Vec<String> = v["errors"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(str::to_string)).collect();
                    let msg = if !errors.is_empty() {
                        errors.join("; ")
                    } else if !text.trim().is_empty() {
                        text.trim().to_string()
                    } else {
                        subtype.replace('_', " ")
                    };
                    match subtype {
                        // The --max-turns backstop of the step limit.
                        "error_max_turns" => (StopKind::RequestBudget, None),
                        "error_max_budget_usd" => (StopKind::CostBudget, None),
                        _ => (StopKind::Error, Some(msg)),
                    }
                } else {
                    match v["stop_reason"].as_str() {
                        Some("max_tokens") => (StopKind::MaxTokens, None),
                        Some("refusal") => {
                            out.push(ev(DesignerEvent::Refusal { category: None, explanation: None }));
                            (StopKind::Refusal, None)
                        }
                        _ => (StopKind::EndTurn, None),
                    }
                };
                out.push(Parsed::Finished { stop, text, error });
            }
            "rate_limit_event" => {
                let info = &v["rate_limit_info"];
                let resets = when(info["resetsAt"].as_f64());
                match info["status"].as_str() {
                    Some("rejected") => out.push(ev(DesignerEvent::Notice(format!("Your Claude plan's usage limit is reached{resets}")))),
                    Some("allowed_warning") => {
                        let used = info["utilization"].as_f64().map(|u| format!(" ({:.0} % used)", if u <= 1.0 { u * 100.0 } else { u })).unwrap_or_default();
                        out.push(ev(DesignerEvent::Notice(format!("Close to your Claude plan's usage limit{used}{resets}"))))
                    }
                    _ => {}
                }
            }
            "auth_status" => {
                if let Some(e) = v["error"].as_str().filter(|e| !e.is_empty()) {
                    self.auth_error = true;
                    out.push(ev(DesignerEvent::Notice(format!("Claude Code login: {e}"))));
                }
            }
            _ => {}
        }
        out
    }

    fn stream_event(&mut self, e: &Value, out: &mut Vec<Parsed>) {
        let ev = |e: DesignerEvent| Parsed::Event(e);
        match e["type"].as_str().unwrap_or_default() {
            "message_start" => {
                let m = &e["message"];
                let id = s(&m["id"]);
                if !id.is_empty() {
                    self.streamed.insert(id.clone());
                }
                if let Some(model) = m["model"].as_str().filter(|x| !x.is_empty()) {
                    out.push(Parsed::Model(model.into()));
                }
                self.msg = Some(id);
                self.msg_usage = Usage::from_json(&m["usage"]);
                self.msg_text.clear();
                self.blocks.clear();
                self.requests += 1;
                out.push(ev(DesignerEvent::RequestStart { request: self.requests }));
            }
            "content_block_start" => {
                let i = e["index"].as_u64().unwrap_or(0);
                let b = &e["content_block"];
                let block = match b["type"].as_str().unwrap_or_default() {
                    "text" => Block::Text,
                    "thinking" => Block::Thinking,
                    "tool_use" => {
                        let (id, name) = (s(&b["id"]), s(&b["name"]));
                        if ferrite_tool(&name) {
                            Block::Tool { id, shown: false }
                        } else {
                            out.push(ev(DesignerEvent::ToolCallStart { id: id.clone(), name: name.clone() }));
                            self.foreign.insert(id.clone(), name);
                            Block::Tool { id, shown: true }
                        }
                    }
                    _ => Block::Other,
                };
                self.blocks.insert(i, block);
            }
            "content_block_delta" => {
                let i = e["index"].as_u64().unwrap_or(0);
                let d = &e["delta"];
                match (d["type"].as_str().unwrap_or_default(), self.blocks.get(&i)) {
                    ("text_delta", _) => {
                        let t = s(&d["text"]);
                        self.msg_text.push_str(&t);
                        out.push(ev(DesignerEvent::TextDelta(t)));
                    }
                    ("thinking_delta", _) => out.push(ev(DesignerEvent::ThinkingDelta(s(&d["thinking"])))),
                    ("input_json_delta", Some(Block::Tool { id, shown: true })) => {
                        out.push(ev(DesignerEvent::ToolInputDelta { id: id.clone(), partial_json: s(&d["partial_json"]) }))
                    }
                    _ => {}
                }
            }
            "message_delta" => self.msg_usage.merge_json(&e["usage"]),
            "message_stop" => {
                if !self.msg_text.is_empty() {
                    self.last_text = std::mem::take(&mut self.msg_text);
                }
                if let Some(id) = self.msg.take()
                    && (id.is_empty() || self.counted.insert(id))
                {
                    out.push(Parsed::Usage(self.msg_usage));
                }
            }
            _ => {}
        }
    }
}

/// Codex's `exec --json`: `thread.started` (the id to resume), `turn.started`,
/// `turn.completed` (usage), `turn.failed`, `error`, and `item.started` /
/// `item.updated` / `item.completed` with items `agent_message`,
/// `reasoning`, `command_execution`, `file_change`, `mcp_tool_call`,
/// `web_search`, `todo_list`, `error`. Shell commands, patches and other
/// servers' tools are shown as cards; Ferrite's own calls are reported by
/// the MCP server.
#[derive(Default)]
pub struct CodexStream {
    /// Characters of each text item already shown.
    shown: HashMap<String, usize>,
    cards: HashSet<String>,
    turns: u32,
    last_text: String,
    any_text: bool,
    any_thinking: bool,
    pub last_error: Option<String>,
}

impl CodexStream {
    pub fn line(&mut self, line: &str) -> Vec<Parsed> {
        let mut out = Vec::new();
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { return out };
        let ev = |e: DesignerEvent| Parsed::Event(e);
        match v["type"].as_str().unwrap_or_default() {
            "thread.started" => {
                if let Some(id) = v["thread_id"].as_str().filter(|i| !i.is_empty()) {
                    out.push(Parsed::Session(id.into()));
                }
            }
            "turn.started" => {
                self.turns += 1;
                out.push(ev(DesignerEvent::RequestStart { request: self.turns }));
            }
            "turn.completed" => {
                out.push(Parsed::Usage(codex_usage(&v["usage"])));
                out.push(Parsed::Finished { stop: StopKind::EndTurn, text: self.last_text.clone(), error: None });
            }
            "turn.failed" => {
                let msg = s(&v["error"]["message"]);
                out.push(Parsed::Finished {
                    stop: StopKind::Error,
                    text: self.last_text.clone(),
                    error: Some(if msg.is_empty() { "the turn failed".into() } else { msg }),
                });
            }
            "error" => {
                let msg = s(&v["message"]);
                if !msg.is_empty() {
                    out.push(ev(DesignerEvent::Notice(format!("Codex: {msg}"))));
                    self.last_error = Some(msg);
                }
            }
            t @ ("item.started" | "item.updated" | "item.completed") => self.item(&v["item"], t == "item.completed", &mut out),
            _ => {}
        }
        out
    }

    fn text(&mut self, id: &str, text: &str, thinking: bool, out: &mut Vec<Parsed>) {
        let done = self.shown.get(id).copied();
        let n = text.chars().count();
        let new: String = match done {
            Some(k) if k >= n => return,
            Some(k) => text.chars().skip(k).collect(),
            None => {
                // A new message after an earlier one: a paragraph break.
                let earlier = if thinking { self.any_thinking } else { self.any_text };
                if earlier { format!("\n\n{text}") } else { text.to_string() }
            }
        };
        if new.is_empty() {
            return;
        }
        self.shown.insert(id.to_string(), n);
        if thinking {
            self.any_thinking = true;
            out.push(Parsed::Event(DesignerEvent::ThinkingDelta(new)));
        } else {
            self.any_text = true;
            out.push(Parsed::Event(DesignerEvent::TextDelta(new)));
        }
    }

    fn card(&mut self, id: &str, name: &str, input: Value, out: &mut Vec<Parsed>) {
        if self.cards.insert(id.to_string()) {
            out.push(Parsed::Event(DesignerEvent::ToolCallStart { id: id.into(), name: name.into() }));
            out.push(Parsed::Event(DesignerEvent::ToolCallReady { id: id.into(), name: name.into(), input }));
        }
    }

    fn item(&mut self, it: &Value, completed: bool, out: &mut Vec<Parsed>) {
        let id = s(&it["id"]);
        let result = |name: &str, is_error: bool, text: String| {
            Parsed::Event(DesignerEvent::ToolResult { id: id.clone(), name: name.into(), is_error, text, images: Vec::new() })
        };
        match it["type"].as_str().unwrap_or_default() {
            "agent_message" => {
                let t = s(&it["text"]);
                self.text(&id, &t, false, out);
                if completed && !t.is_empty() {
                    self.last_text = t;
                }
            }
            "reasoning" => self.text(&id, &s(&it["text"]), true, out),
            "command_execution" => {
                self.card(&id, "shell", json!({"command": it["command"]}), out);
                if completed {
                    let code = it["exit_code"].as_i64();
                    let status = s(&it["status"]);
                    let mut text = s(&it["aggregated_output"]);
                    match code {
                        Some(c) => text.push_str(&format!("\n(exit code {c})")),
                        None if !status.is_empty() => text.push_str(&format!("\n({status})")),
                        None => {}
                    }
                    let failed = code.is_some_and(|c| c != 0) || matches!(status.as_str(), "failed" | "declined");
                    out.push(result("shell", failed, text.trim().to_string()));
                }
            }
            "file_change" => {
                self.card(&id, "apply_patch", json!({"changes": it["changes"]}), out);
                if completed {
                    let lines: Vec<String> = it["changes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|c| format!("{} {}", s(&c["kind"]), s(&c["path"])))
                        .collect();
                    let failed = it["status"] != "completed";
                    out.push(result("apply_patch", failed, format!("{} ({})", lines.join("\n"), s(&it["status"]))));
                }
            }
            "mcp_tool_call" if it["server"] == "ferrite" => {}
            "mcp_tool_call" => {
                let name = format!("{}.{}", s(&it["server"]), s(&it["tool"]));
                self.card(&id, &name, it["arguments"].clone(), out);
                if completed {
                    let err = it["error"]["message"].as_str().map(str::to_string);
                    let text = err.clone().unwrap_or_else(|| result_text(&it["result"]["content"]));
                    out.push(result(&name, err.is_some() || it["status"] == "failed", text));
                }
            }
            "web_search" => {
                self.card(&id, "web_search", json!({"query": it["query"]}), out);
                if completed {
                    out.push(result("web_search", false, s(&it["query"])));
                }
            }
            "todo_list" if completed => {
                let items: Vec<String> = it["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|t| format!("{} {}", if t["completed"] == true { "☑" } else { "☐" }, s(&t["text"])))
                    .collect();
                if !items.is_empty() {
                    out.push(Parsed::Event(DesignerEvent::Notice(format!("Plan: {}", items.join(" · ")))));
                }
            }
            "error" => {
                let m = s(&it["message"]);
                if !m.is_empty() {
                    out.push(Parsed::Event(DesignerEvent::Notice(format!("Codex: {m}"))));
                }
            }
            _ => {}
        }
    }
}

/// Codex's usage (`cached_input_tokens` are part of `input_tokens`).
fn codex_usage(u: &Value) -> Usage {
    let g = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    let cached = g("cached_input_tokens");
    Usage {
        input_tokens: g("input_tokens").saturating_sub(cached),
        output_tokens: g("output_tokens"),
        cache_creation_input_tokens: g("cache_write_input_tokens"),
        cache_read_input_tokens: cached,
    }
}

enum Parser {
    Claude(ClaudeStream),
    Codex(CodexStream),
    Gemini(gemini::Stream),
}

impl Parser {
    fn line(&mut self, l: &str) -> Vec<Parsed> {
        match self {
            Parser::Claude(p) => p.line(l),
            Parser::Codex(p) => p.line(l),
            Parser::Gemini(p) => p.line(l),
        }
    }

    fn auth_error(&self) -> bool {
        match self {
            Parser::Claude(p) => p.auth_error,
            Parser::Codex(_) => false,
            Parser::Gemini(_) => false,
        }
    }

    fn last_error(&self) -> Option<String> {
        match self {
            Parser::Claude(_) => None,
            Parser::Codex(p) => p.last_error.clone(),
            Parser::Gemini(p) => p.error.clone(),
        }
    }

    /// The last complete reply text seen.
    fn last_text(&self) -> String {
        match self {
            Parser::Claude(p) => p.last_text.clone(),
            Parser::Codex(p) => p.last_text.clone(),
            Parser::Gemini(p) => p.text.clone(),
        }
    }
}

// ------------------------------------------------------------ session

/// What the project keeps about a CLI conversation (`.ferrite/…-session.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    format: u32,
    session_id: Option<String>,
    /// The API conversation was handed over (or the user started afresh).
    handoff_done: bool,
    model: String,
    usage: Usage,
    turns: u64,
    api_equivalent_usd: Option<f64>,
    /// The latest request's whole prompt (Claude Code).
    context_tokens: u64,
}

/// A Studio window belongs to one request. Starting a private CLI turn
/// keeps its tool image out of the user's resumable text conversation.
#[derive(Clone, Copy)]
enum CliHistory<'a> {
    Conversation(Option<&'a str>),
    AttachedWindow,
}

impl<'a> CliHistory<'a> {
    fn resume(self) -> Option<&'a str> {
        match self {
            Self::Conversation(id) => id,
            Self::AttachedWindow => None,
        }
    }

    fn transient(self) -> bool {
        matches!(self, Self::AttachedWindow)
    }

    fn configure(self, kind: CliKind, args: &mut Vec<OsString>) {
        if self.transient() {
            match kind {
                CliKind::ClaudeCode => args.push("--no-session-persistence".into()),
                // `exec` takes this flag before the final stdin prompt.
                CliKind::Codex => args.insert(1, "--ephemeral".into()),
            CliKind::Gemini => {},
            }
        }
    }
}

enum Msg {
    Line(String),
    Eof,
    Tool(ToolActivity),
}

/// The outcome of one CLI run, its last events held back (a failed resume
/// is retried without them).
struct Attempt {
    outcome: SendOutcome,
    last: Vec<DesignerEvent>,
    resume_failed: bool,
}

/// A designer conversation through Claude Code or Codex on a workspace.
pub struct CliSession {
    config: CliConfig,
    ws: SharedWorkspace,
    approval: Arc<dyn ApprovalPolicy>,
    cancel: CancelHandle,
    state: State,
    program: Option<PathBuf>,
    features: Option<Option<HashSet<String>>>,
}

impl CliSession {
    /// A session on `workspace`; continues the project's saved CLI session.
    pub fn new(config: CliConfig, workspace: SharedWorkspace) -> Result<CliSession, DesignerError> {
        let machine = workspace.lock().unwrap_or_else(|e| e.into_inner()).cancel.clone();
        let mut s = CliSession {
            config,
            ws: workspace,
            approval: Arc::new(AllowAll),
            cancel: CancelHandle::new(machine),
            state: State::default(),
            program: None,
            features: None,
        };
        s.state = s.load_state();
        Ok(s)
    }

    pub fn set_approval_policy(&mut self, policy: Arc<dyn ApprovalPolicy>) {
        self.approval = policy;
    }

    /// Stop: give this to the UI's Stop button.
    pub fn cancel_handle(&self) -> CancelHandle {
        self.cancel.clone()
    }

    pub fn workspace(&self) -> &SharedWorkspace {
        &self.ws
    }

    pub fn config(&self) -> &CliConfig {
        &self.config
    }

    /// Use this model and effort from the next send on (the panel's speed
    /// modes; None: the CLI's own default). The session is resumed as
    /// before: the flags (`--model`/`--effort`, `-m`/`model_reasoning_effort`)
    /// go on the `--resume` / `exec resume` command line of each send.
    pub fn set_model_effort(&mut self, model: Option<String>, effort: Option<String>) {
        self.config.model = model.filter(|m| !m.trim().is_empty());
        self.config.effort = effort.filter(|e| !e.trim().is_empty());
    }

    /// The CLI session the next send resumes.
    pub fn session_id(&self) -> Option<&str> {
        self.state.session_id.as_deref()
    }

    /// Tokens, model turns and (Claude Code) the API-equivalent estimate
    /// of this conversation so far.
    pub fn totals(&self) -> (Usage, u64, Option<f64>) {
        (self.state.usage, self.state.turns, self.state.api_equivalent_usd)
    }

    /// The conversation's size at its latest request (Claude Code; 0: not
    /// known).
    pub fn context_tokens(&self) -> u64 {
        self.state.context_tokens
    }

    /// The usage event for the conversation so far (to show a resumed
    /// session's totals).
    pub fn usage_event(&self) -> DesignerEvent {
        DesignerEvent::SubscriptionUsage {
            total: self.state.usage,
            turns: self.state.turns,
            api_equivalent_usd: self.state.api_equivalent_usd,
            model: self.state.model.clone(),
            context_tokens: self.state.context_tokens,
        }
    }

    pub fn model(&self) -> &str {
        &self.state.model
    }

    /// The number of messages of a saved API conversation the next send
    /// will hand over (None: nothing to hand over).
    pub fn pending_handoff(&self) -> Option<usize> {
        if self.state.session_id.is_some() || self.state.handoff_done || !self.config.handoff {
            return None;
        }
        handoff_transcript(&self.ws, HANDOFF_MAX_CHARS).map(|(_, n)| n)
    }

    /// Start a new conversation (the CLI keeps its old one; the next send
    /// starts a fresh session and hands nothing over).
    pub fn reset(&mut self) -> Result<(), DesignerError> {
        self.state = State { format: 1, handoff_done: true, ..State::default() };
        self.save_state();
        Ok(())
    }

    fn load_state(&self) -> State {
        let ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
        ws.read_internal(self.config.kind.state_file())
            .ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default()
    }

    fn save_state(&self) {
        let mut st = self.state.clone();
        st.format = 1;
        if let Ok(text) = serde_json::to_vec_pretty(&st) {
            let ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
            let _ = ws.write_internal(self.config.kind.state_file(), &text);
        }
    }

    fn program(&mut self) -> Result<PathBuf, DesignerError> {
        if let Some(p) = &self.program {
            return Ok(p.clone());
        }
        let kind = self.config.kind;
        let p = match &self.config.program {
            Some(p) => p.clone(),
            None => find_program(kind.program()).ok_or_else(|| {
                DesignerError::Io(format!(
                    "{} (`{}`) was not found on PATH: install it, or choose another backend",
                    kind.name(),
                    kind.program()
                ))
            })?,
        };
        if kind == CliKind::Gemini { gemini::check_cli(&p).map_err(DesignerError::Io)?; }
        self.program = Some(p.clone());
        Ok(p)
    }

    /// Run the CLI for one user message. Blocks; call it from a worker
    /// thread.
    pub fn send(&mut self, user_message: &str, mut on_event: impl FnMut(DesignerEvent) + Send) -> Result<SendOutcome, DesignerError> {
        self.cancel.begin();
        let r = self.run(user_message, &mut on_event);
        self.ws.lock().unwrap_or_else(|e| e.into_inner()).set_studio_view(None);
        self.cancel.end();
        r
    }

    fn run(&mut self, text: &str, on_event: &mut dyn FnMut(DesignerEvent)) -> Result<SendOutcome, DesignerError> {
        let kind = self.config.kind;
        let program = self.program()?;
        self.state = self.load_state();
        let mut message = text.to_string();
        let attached = self.ws.lock().unwrap_or_else(|e| e.into_inner()).studio_view.is_some();
        if attached && kind == CliKind::Gemini {
            return Err(DesignerError::Io("Use a text request with Gemini CLI. It keeps native session records.".into()));
        }
        if !attached && self.state.session_id.is_none()
            && !self.state.handoff_done
            && self.config.handoff
            && let Some((t, n)) = handoff_transcript(&self.ws, HANDOFF_MAX_CHARS)
        {
            on_event(DesignerEvent::Notice(format!(
                "Handing the project's earlier conversation ({n} messages, text only) over to {}",
                kind.name()
            )));
            message = handoff_prompt(&t, text);
        }
        let resume = self.state.session_id.clone();
        let history = if attached {
            on_event(DesignerEvent::Notice("The attached window uses a fresh private CLI turn. Your earlier text conversation will resume on the next text-only message.".into()));
            CliHistory::AttachedWindow
        } else {
            CliHistory::Conversation(resume.as_deref())
        };
        // One budget for the whole message (a failed resume made no calls).
        let steps = StepBudget::new(self.config.max_steps);
        on_event(DesignerEvent::Steps { used: 0, limit: steps.limit() });
        let mut a = self.run_once(&program, &message, history, &steps, on_event)?;
        if a.resume_failed {
            on_event(DesignerEvent::Notice(format!(
                "The earlier {} session could not be resumed; starting a new one",
                kind.name()
            )));
            self.state.session_id = None;
            self.save_state();
            a = self.run_once(&program, &message, CliHistory::Conversation(None), &steps, on_event)?;
        }
        for e in a.last {
            on_event(e);
        }
        Ok(a.outcome)
    }

    fn tool_events(&self, a: ToolActivity) -> Vec<DesignerEvent> {
        match a {
            ToolActivity::Started { id, name, input } => {
                vec![DesignerEvent::ToolCallStart { id: id.clone(), name: name.clone() }, DesignerEvent::ToolCallReady { id, name, input }]
            }
            ToolActivity::Denied { id, name, request, reason } => vec![DesignerEvent::ApprovalDenied { id, name, request, reason }],
            ToolActivity::Finished { id, name, output } => {
                let images = output.images().filter_map(|png| thumbnail(png, self.config.thumbnail_width)).collect();
                vec![DesignerEvent::ToolResult { id, name, is_error: output.is_error, text: output.text_content(), images }]
            }
        }
    }

    fn run_once(
        &mut self,
        program: &Path,
        message: &str,
        history: CliHistory<'_>,
        steps: &Arc<StepBudget>,
        on_event: &mut dyn FnMut(DesignerEvent),
    ) -> Result<Attempt, DesignerError> {
        let kind = self.config.kind;
        let resume = history.resume();
        let cancelled = |requests| Attempt {
            outcome: SendOutcome { stop: StopKind::Cancelled, text: String::new(), cost_usd: 0.0, requests },
            last: vec![DesignerEvent::Done(StopKind::Cancelled)],
            resume_failed: false,
        };
        if self.cancel.is_cancelled() {
            return Ok(cancelled(0));
        }
        let root = self.ws.lock().unwrap_or_else(|e| e.into_inner()).root().to_path_buf();
        if kind == CliKind::Codex && self.features.is_none() {
            self.features = Some(codex_features(program));
        }

        // The tools, for this run only.
        let (tx, rx) = mpsc::channel::<Msg>();
        let sink = Mutex::new(tx.clone());
        let mcp_stop = CancellationToken::new();
        let server = FerriteMcp::designer(self.ws.clone())
            .with_approval(self.approval.clone())
            .with_activity(Arc::new(move |a| {
                let _ = sink.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Tool(a));
            }))
            .with_cancel(mcp_stop.clone())
            .with_steps(steps.clone());
        let http = McpHttpServer::start(server, 0)
            .map_err(|e| DesignerError::Io(format!("cannot start Ferrite's MCP server for {}: {e}", kind.name())))?;

        let mut cmd = Command::new(std::path::absolute(program).map_err(|e| DesignerError::Io(e.to_string()))?);
        cmd.current_dir(&root);
        let mut _config_file = None;
        match kind {
            CliKind::Gemini => {
                let dir = gemini::workspace(&root).map_err(|e| DesignerError::Io(e.to_string()))?;
                gemini::configure(&mut cmd, &self.config, &dir, Some((&http.url(), http.token())), resume, &system_prompt(kind))
                    .map_err(|e| DesignerError::Io(format!("Preparing Gemini CLI: {e}")))?;
            }
            CliKind::ClaudeCode => {
                let f = write_mcp_config(&self.ws, &http.url(), http.token())?;
                let mut args = claude_args(&self.config, &f.0, resume);
                history.configure(kind, &mut args);
                cmd.args(args);
                _config_file = Some(f);
                for (k, v) in claude_env(&self.config) {
                    cmd.env(k, v);
                }
                for k in CLAUDE_ENV_REMOVE {
                    cmd.env_remove(k);
                }
            }
            CliKind::Codex => {
                // Codex's stream does not name the model.
                self.state.model = self.config.model.clone().unwrap_or_default();
                let feats = self.features.as_ref().and_then(|f| f.as_ref());
                let mut args = codex_args(&self.config, &root, &http.url(), resume, feats);
                history.configure(kind, &mut args);
                cmd.args(args);
                cmd.env(TOKEN_ENV, http.token());
                for k in CODEX_ENV_REMOVE {
                    cmd.env_remove(k);
                }
            }
        }
        for (k, v) in &self.config.env {
            cmd.env(k, v);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        process_setup(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| {
            DesignerError::Io(if e.kind() == std::io::ErrorKind::NotFound {
                format!("{} was not found ({}): install it, or choose another backend", kind.name(), program.display())
            } else {
                format!("cannot start {} ({}): {e}", kind.name(), program.display())
            })
        })?;
        let pid = child.id();
        let _running = Running::register(pid);

        // The message: one stream-json line for Claude Code (stdin stays
        // open until its result), the whole prompt for Codex.
        let mut stdin = child.stdin.take();
        if let Some(w) = stdin.as_mut() {
            let r = match kind {
                CliKind::ClaudeCode => {
                    let line = json!({
                        "type": "user",
                        "message": {"role": "user", "content": [{"type": "text", "text": message}]},
                        "parent_tool_use_id": null,
                        "session_id": "default",
                    });
                    writeln!(w, "{line}").and_then(|_| w.flush())
                }
                CliKind::Codex => w.write_all(message.as_bytes()).and_then(|_| w.flush()),
                CliKind::Gemini => w.write_all(gemini::input(message).as_bytes()).and_then(|_| w.flush()),
            };
            if r.is_err() {
                stdin = None;
            }
        }
        if kind != CliKind::ClaudeCode {
            stdin = None;
        }

        // Output readers (partial lines are kept until their newline).
        if let Some(stdout) = child.stdout.take() {
            let out = tx.clone();
            let _ = std::thread::Builder::new().name("ai-cli-out".into()).spawn(move || {
                let mut r = BufReader::new(stdout);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match r.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let l = String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_string();
                            if out.send(Msg::Line(l)).is_err() {
                                break;
                            }
                        }
                    }
                }
                let _ = out.send(Msg::Eof);
            });
        }
        drop(tx);
        let stderr_text = Arc::new(Mutex::new(String::new()));
        if let Some(mut stderr) = child.stderr.take() {
            let st = stderr_text.clone();
            let _ = std::thread::Builder::new().name("ai-cli-err".into()).spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n) = stderr.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
                    s.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if s.len() > 32_768 {
                        let mut cut = s.len() - 16_384;
                        while !s.is_char_boundary(cut) {
                            cut += 1;
                        }
                        s.drain(..cut);
                    }
                }
            });
        }

        let mut parser = match kind {
            CliKind::ClaudeCode => Parser::Claude(ClaudeStream::default()),
            CliKind::Codex => Parser::Codex(CodexStream::default()),
            CliKind::Gemini => Parser::Gemini(Default::default()),
        };
        let mut finished: Option<(StopKind, String, Option<String>)> = None;
        let mut open_tools: Vec<(String, String)> = Vec::new();
        let track = |open: &mut Vec<(String, String)>, a: &ToolActivity| match a {
            ToolActivity::Started { id, name, .. } => open.push((id.clone(), name.clone())),
            ToolActivity::Finished { id, .. } => open.retain(|(i, _)| i != id),
            ToolActivity::Denied { .. } => {}
        };
        let mut output = false;
        let mut requests = 0u32;
        let mut eof = false;
        let mut exited: Option<(Instant, Option<std::process::ExitStatus>)> = None;
        let mut stopping: Option<Instant> = None;
        // Stopped by Ferrite: the CLI kept calling tools past the step limit.
        let mut over_limit = false;
        let mut calls = 0u32;
        let mut signalled = 0;
        let grace = self.config.stop_grace;
        loop {
            let got = rx.recv_timeout(Duration::from_millis(40));
            let idle = matches!(got, Err(RecvTimeoutError::Timeout));
            match got {
                Ok(Msg::Line(l)) => {
                    for p in parser.line(&l) {
                        match p {
                            Parsed::Event(e) => {
                                if matches!(e, DesignerEvent::TextDelta(_) | DesignerEvent::ToolCallStart { .. }) {
                                    output = true;
                                }
                                if matches!(e, DesignerEvent::RequestStart { .. }) {
                                    requests += 1;
                                }
                                on_event(e);
                            }
                            Parsed::Session(_) if history.transient() => {}
                            Parsed::Session(id) => {
                                if self.state.session_id.as_deref() != Some(id.as_str()) || !self.state.handoff_done {
                                    self.state.session_id = Some(id);
                                    self.state.handoff_done = true;
                                    self.save_state();
                                }
                            }
                            Parsed::Model(m) => self.state.model = m,
                            Parsed::Usage(u) => {
                                self.state.usage.add(&u);
                                self.state.turns += 1;
                                // Claude Code: per request. Codex: per turn,
                                // summed over its requests (not a size).
                                if kind == CliKind::ClaudeCode {
                                    self.state.context_tokens = u.prompt_tokens();
                                }
                                on_event(self.usage_event());
                            }
                            Parsed::ApiEquivalent(c) => {
                                self.state.api_equivalent_usd = Some(c);
                                on_event(self.usage_event());
                            }
                            Parsed::Finished { stop, text, error } => {
                                if finished.is_none() {
                                    finished = Some((stop, text, error));
                                }
                                // Claude Code ends once its input does.
                                stdin = None;
                            }
                        }
                    }
                }
                Ok(Msg::Tool(a)) => {
                    output = true;
                    track(&mut open_tools, &a);
                    let started = matches!(a, ToolActivity::Started { .. });
                    for e in self.tool_events(a) {
                        on_event(e);
                    }
                    if started {
                        // Every call the server reports counts as a step.
                        calls += 1;
                        on_event(DesignerEvent::Steps { used: calls, limit: steps.limit() });
                    }
                }
                Ok(Msg::Eof) | Err(RecvTimeoutError::Disconnected) => eof = true,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !over_limit && stopping.is_none() && steps.over() > STEP_GRACE {
                over_limit = true;
                on_event(DesignerEvent::Notice(format!(
                    "{} kept calling tools after the step limit; Ferrite stopped it",
                    kind.name()
                )));
            }
            if (self.cancel.is_cancelled() || over_limit) && stopping.is_none() {
                stopping = Some(Instant::now());
                mcp_stop.cancel();
                stdin = None;
                signal_group(pid, Signal::Interrupt);
            }
            if let Some(t) = stopping {
                if signalled == 0 && t.elapsed() >= grace / 2 {
                    signalled = 1;
                    signal_group(pid, Signal::Terminate);
                }
                if signalled == 1 && t.elapsed() >= grace {
                    signalled = 2;
                    signal_group(pid, Signal::Kill);
                    let _ = child.kill();
                }
            }
            if exited.is_none()
                && let Ok(Some(st)) = child.try_wait()
            {
                exited = Some((Instant::now(), Some(st)));
            }
            match exited {
                // All output read (an exited CLI whose pipe a stray
                // grandchild still holds gets a second for its last lines).
                Some(_) if eof => break,
                Some((t, _)) if idle && t.elapsed() > Duration::from_secs(1) => break,
                None if eof && stopping.is_none() => {
                    // Output closed but still running: SIGTERM after half
                    // the grace time, then SIGKILL.
                    stopping = Some(Instant::now());
                }
                _ => {}
            }
        }
        drop(stdin);
        let status = exited.and_then(|(_, s)| s).or_else(|| child.wait().ok());
        // Whatever is left of the group (normally nothing).
        signal_group(pid, Signal::Kill);
        http.stop();
        drop(_config_file);
        for m in rx.try_iter() {
            if let Msg::Tool(a) = m {
                track(&mut open_tools, &a);
                for e in self.tool_events(a) {
                    on_event(e);
                }
            }
        }
        // A card still waiting for its result (the CLI was stopped).
        for (id, name) in open_tools {
            on_event(DesignerEvent::ToolResult { id, name, is_error: true, text: "Not finished: stopped.".into(), images: Vec::new() });
        }
        self.save_state();
        let stderr = stderr_text.lock().unwrap_or_else(|e| e.into_inner()).clone();

        if stopping.is_some() && self.cancel.is_cancelled() {
            return Ok(cancelled(requests));
        }
        let (stop, text, error) = match finished {
            // Stopped by Ferrite (whatever the CLI said as it went).
            f if over_limit => (StopKind::RequestBudget, f.map(|f| f.1).unwrap_or_else(|| parser.last_text()), None),
            // It summed up after calls were refused: still the step limit.
            Some((StopKind::EndTurn, text, None)) if steps.over() > 0 => (StopKind::RequestBudget, text, None),
            Some((StopKind::EndTurn, _, None)) if kind == CliKind::Gemini && !status.is_some_and(|s| s.success()) => {
                (StopKind::Error, String::new(), Some("Gemini CLI exited unsuccessfully after its reply.".into()))
            }
            Some(f) => f,
            None => {
                let tail: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
                let tail = tail[tail.len().saturating_sub(8)..].join("\n");
                let why = match (parser.last_error(), tail.is_empty()) {
                    (Some(e), true) => e,
                    (Some(e), false) => format!("{e}\n{tail}"),
                    (None, false) => tail,
                    (None, true) => "it ended without a reply".into(),
                };
                let st = status.map(|s| s.to_string()).unwrap_or_else(|| "unknown status".into());
                (StopKind::Error, String::new(), Some(format!("{} stopped ({st}): {why}", kind.name())))
            }
        };
        let mut last = Vec::new();
        let mut resume_failed = false;
        if let Some(e) = &error {
            let all = format!("{e}\n{stderr}").to_lowercase();
            // "No conversation found with session ID ...", "thread ... not
            // found": about the session, not e.g. an unknown model.
            let about_session = ["session", "conversation", "thread", "rollout"].iter().any(|p| all.contains(p));
            let missing = ["not found", "no conversation found", "no such", "does not exist", "could not find", "couldn't find", "no saved", "no matching", "unknown session", "unknown thread"]
                .iter()
                .any(|p| all.contains(p));
            resume_failed = resume.is_some() && !output && about_session && missing;
            let login = parser.auth_error()
                || ["not logged in", "log in", "login", "logged out", "authenticat", "unauthorized", "401", "credentials", "oauth"]
                    .iter()
                    .any(|p| all.contains(p));
            let mut message = if e.starts_with(kind.name()) { e.clone() } else { format!("{}: {e}", kind.name()) };
            if login {
                message.push('\n');
                message.push_str(kind.login_hint());
            }
            last.push(DesignerEvent::Error { message, retryable: false });
        }
        if stop == StopKind::RequestBudget {
            last.push(DesignerEvent::Notice(super::step_limit_notice(steps.limit())));
        }
        last.push(DesignerEvent::Done(stop.clone()));
        Ok(Attempt { outcome: SendOutcome { stop, text, cost_usd: 0.0, requests }, last, resume_failed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(p: Vec<Parsed>) -> Vec<DesignerEvent> {
        p.into_iter()
            .filter_map(|p| match p {
                Parsed::Event(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn studio_window_cli_history_is_one_turn_for_both_logins() {
        let conversation = CliHistory::Conversation(Some("previous-text"));
        let private = CliHistory::AttachedWindow;
        assert_eq!(conversation.resume(), Some("previous-text"));
        assert_eq!(private.resume(), None);
        for (kind, flag) in [(CliKind::ClaudeCode, "--no-session-persistence"), (CliKind::Codex, "--ephemeral")] {
            for (history, expect_private) in [(conversation, false), (private, true)] {
                let cfg = CliConfig::new(kind);
                let mut args = match kind {
                    CliKind::ClaudeCode => claude_args(&cfg, Path::new("/mcp"), history.resume()),
                    CliKind::Codex => codex_args(&cfg, Path::new("/project"), "u", history.resume(), None),
                    CliKind::Gemini => unreachable!(),
                };
                history.configure(kind, &mut args);
                assert_eq!(args.iter().any(|a| a == flag), expect_private);
                assert_eq!(args.iter().any(|a| a == "previous-text"), !expect_private);
                assert_eq!(args.iter().any(|a| a == "--resume" || a == "resume"), !expect_private);
            }
        }
    }

    #[test]
    fn claude_stream_json() {
        let mut c = ClaudeStream::default();
        let mut all = Vec::new();
        let lines = [
            r#"{"type":"system","subtype":"init","session_id":"sess-1","model":"claude-opus-5-5","tools":["mcp__ferrite__screenshot"],"mcp_servers":[{"name":"ferrite","status":"connected"}],"permissionMode":"dontAsk","apiKeySource":"none"}"#,
            r#"{"type":"stream_event","event":{"type":"message_start","message":{"id":"msg_1","model":"claude-opus-5-5-20261101","usage":{"input_tokens":10,"cache_read_input_tokens":2000,"output_tokens":1}}},"parent_tool_use_id":null,"session_id":"sess-1"}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}},"parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Look first."}},"parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}},"parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Let me "}},"parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"look."}},"parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"mcp__ferrite__screenshot","input":{}}},"parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{}"}},"parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":42}},"parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"message_stop"},"parent_tool_use_id":null}"#,
            r#"{"type":"assistant","message":{"id":"msg_1","role":"assistant","content":[{"type":"text","text":"Let me look."},{"type":"tool_use","id":"toolu_1","name":"mcp__ferrite__screenshot","input":{}}],"usage":{"input_tokens":10,"output_tokens":42}},"parent_tool_use_id":null,"session_id":"sess-1"}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":[{"type":"text","text":"ok"}]}]},"parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"sub-agent"}},"parent_tool_use_id":"toolu_9"}"#,
            r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":500,"error_status":529,"error":"overloaded"}"#,
            r#"{"type":"some_new_event","x":1}"#,
            r#"not json at all"#,
            r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning","utilization":0.9}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"result":"Done.","stop_reason":"end_turn","total_cost_usd":0.1234,"usage":{"input_tokens":10,"output_tokens":42},"permission_denials":[{"tool_name":"Bash","tool_use_id":"x","tool_input":{}}],"session_id":"sess-1"}"#,
        ];
        for l in lines {
            all.extend(c.line(l));
        }
        assert!(all.contains(&Parsed::Session("sess-1".into())));
        assert!(all.contains(&Parsed::Model("claude-opus-5-5".into())));
        assert!(all.contains(&Parsed::Model("claude-opus-5-5-20261101".into())), "the model each request used");
        let ev = events(all.clone());
        let text: String = ev.iter().filter_map(|e| if let DesignerEvent::TextDelta(t) = e { Some(t.as_str()) } else { None }).collect();
        assert_eq!(text, "Let me look.", "streamed once, not again from the whole message; no sub-agent text");
        assert!(ev.contains(&DesignerEvent::ThinkingDelta("Look first.".into())));
        // Ferrite's own calls come from the MCP server, not from here.
        assert!(!ev.iter().any(|e| matches!(e, DesignerEvent::ToolCallStart { .. } | DesignerEvent::ToolResult { .. })));
        assert!(ev.iter().any(|e| matches!(e, DesignerEvent::Retrying { attempt: 1, .. })));
        assert!(ev.iter().any(|e| matches!(e, DesignerEvent::Notice(n) if n.contains("90 % used"))));
        assert!(ev.iter().any(|e| matches!(e, DesignerEvent::Notice(n) if n.contains("refused Bash"))));
        let usage: Vec<&Usage> = all.iter().filter_map(|p| if let Parsed::Usage(u) = p { Some(u) } else { None }).collect();
        assert_eq!(usage.len(), 1, "one response counted once");
        assert_eq!((usage[0].output_tokens, usage[0].cache_read_input_tokens), (42, 2000));
        assert!(all.contains(&Parsed::ApiEquivalent(0.1234)));
        assert!(all.contains(&Parsed::Finished { stop: StopKind::EndTurn, text: "Done.".into(), error: None }));
    }

    #[test]
    fn claude_without_partial_messages_and_errors() {
        let mut c = ClaudeStream::default();
        let mut all = Vec::new();
        for l in [
            r#"{"type":"assistant","message":{"id":"m2","content":[{"type":"text","text":"Hello"},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}],"usage":{"input_tokens":5,"output_tokens":7}},"parent_tool_use_id":null}"#,
            r#"{"type":"assistant","message":{"id":"m2","content":[{"type":"text","text":" again"}],"usage":{"input_tokens":5,"output_tokens":7}},"parent_tool_use_id":null}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"Permission denied","is_error":true}]},"parent_tool_use_id":null}"#,
            r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login","total_cost_usd":0,"usage":{}}"#,
        ] {
            all.extend(c.line(l));
        }
        let ev = events(all.clone());
        assert!(ev.contains(&DesignerEvent::TextDelta("Hello".into())));
        assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolCallStart { name, .. } if name == "Bash")));
        assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolResult { name, is_error: true, .. } if name == "Bash")));
        assert_eq!(all.iter().filter(|p| matches!(p, Parsed::Usage(_))).count(), 1, "split messages share an id");
        assert!(all.iter().any(|p| matches!(p, Parsed::Finished { stop: StopKind::Error, error: Some(e), .. } if e.contains("Not logged in"))));
    }

    #[test]
    fn codex_exec_json() {
        let mut c = CodexStream::default();
        let mut all = Vec::new();
        for l in [
            r#"{"type":"thread.started","thread_id":"0199a213-81c0-7800-8aa1-bbab2a035a53"}"#,
            r#"{"type":"turn.started"}"#,
            r#"{"type":"item.completed","item":{"id":"item_0","type":"reasoning","text":"**Looking at the screen**"}}"#,
            r#"{"type":"item.started","item":{"id":"item_1","type":"mcp_tool_call","server":"ferrite","tool":"screenshot","arguments":{},"status":"in_progress"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_1","type":"mcp_tool_call","server":"ferrite","tool":"screenshot","arguments":{},"result":{"content":[]},"status":"completed"}}"#,
            r#"{"type":"item.started","item":{"id":"item_2","type":"command_execution","command":"bash -lc ls","aggregated_output":"","exit_code":null,"status":"in_progress"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_2","type":"command_execution","command":"bash -lc ls","aggregated_output":"game.asm\n","exit_code":0,"status":"completed"}}"#,
            r#"{"type":"item.updated","item":{"id":"item_3","type":"agent_message","text":"The screen"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_3","type":"agent_message","text":"The screen shows BASIC."}}"#,
            r#"{"type":"item.completed","item":{"id":"item_4","type":"agent_message","text":"Second."}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":24763,"cached_input_tokens":24448,"output_tokens":122,"reasoning_output_tokens":64}}"#,
        ] {
            all.extend(c.line(l));
        }
        assert!(all.contains(&Parsed::Session("0199a213-81c0-7800-8aa1-bbab2a035a53".into())));
        let ev = events(all.clone());
        let text: String = ev.iter().filter_map(|e| if let DesignerEvent::TextDelta(t) = e { Some(t.as_str()) } else { None }).collect();
        assert_eq!(text, "The screen shows BASIC.\n\nSecond.");
        assert!(ev.contains(&DesignerEvent::ThinkingDelta("**Looking at the screen**".into())));
        // The shell command is a card; Ferrite's call is not (the server reports it).
        let starts: Vec<&str> = ev.iter().filter_map(|e| if let DesignerEvent::ToolCallStart { name, .. } = e { Some(name.as_str()) } else { None }).collect();
        assert_eq!(starts, ["shell"]);
        assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolResult { name, is_error: false, text, .. } if name == "shell" && text.contains("game.asm"))));
        let u = all.iter().find_map(|p| if let Parsed::Usage(u) = p { Some(*u) } else { None }).unwrap();
        assert_eq!((u.input_tokens, u.cache_read_input_tokens, u.output_tokens), (315, 24448, 122));
        assert!(matches!(all.last(), Some(Parsed::Finished { stop: StopKind::EndTurn, text, .. }) if text == "Second."));

        let mut c = CodexStream::default();
        let all = c.line(r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit."}}"#);
        assert!(matches!(&all[0], Parsed::Finished { stop: StopKind::Error, error: Some(e), .. } if e.contains("usage limit")));
    }

    #[test]
    fn claude_code_model_choices() {
        // "" was saved by builds that had no model choice: Opus.
        assert_eq!(claude_code_model("").as_deref(), Some("opus"));
        assert_eq!(claude_code_model(" opus ").as_deref(), Some("opus"));
        assert_eq!(claude_code_model("sonnet").as_deref(), Some("sonnet"));
        assert_eq!(claude_code_model("fable").as_deref(), Some("fable"));
        assert_eq!(claude_code_model("claude-opus-5-5").as_deref(), Some("claude-opus-5-5"));
        assert_eq!(claude_code_model("default"), None, "Claude Code's own default: no --model");
        assert_eq!(CliConfig::new(CliKind::ClaudeCode).model.as_deref(), Some("opus"));
        assert_eq!(CliConfig::new(CliKind::Codex).model, None);
    }

    #[test]
    fn claude_max_turns_is_the_step_limit() {
        let mut c = ClaudeStream::default();
        let all = c.line(r#"{"type":"result","subtype":"error_max_turns","is_error":true,"num_turns":71,"total_cost_usd":1.5,"usage":{}}"#);
        assert!(all.iter().any(|p| matches!(p, Parsed::Finished { stop: StopKind::RequestBudget, error: None, .. })), "{all:?}");
    }

    #[test]
    fn toml_strings() {
        assert_eq!(toml_str("a\"b\\c\nd\u{1}"), "\"a\\\"b\\\\c\\nd\\u0001\"");
        let v: toml_check::Value = toml_check::parse(&format!("x = {}", toml_str(prompt::SYSTEM_PROMPT)));
        assert_eq!(v.0, prompt::SYSTEM_PROMPT);
    }

    /// A minimal TOML basic-string reader for the test above (the crate has
    /// no TOML dependency).
    mod toml_check {
        pub struct Value(pub String);
        pub fn parse(s: &str) -> Value {
            let body = s.strip_prefix("x = \"").and_then(|b| b.strip_suffix('"')).expect("a basic string");
            let mut out = String::new();
            let mut it = body.chars();
            while let Some(c) = it.next() {
                if c == '"' {
                    panic!("unescaped quote");
                }
                if c != '\\' {
                    out.push(c);
                    continue;
                }
                match it.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('u') => {
                        let h: String = it.by_ref().take(4).collect();
                        out.push(char::from_u32(u32::from_str_radix(&h, 16).unwrap()).unwrap());
                    }
                    other => panic!("bad escape {other:?}"),
                }
            }
            Value(out)
        }
    }

    #[test]
    fn command_lines() {
        let mut cfg = CliConfig::new(CliKind::ClaudeCode);
        cfg.model = Some("sonnet".into());
        cfg.effort = Some("high".into());
        let a: Vec<String> = claude_args(&cfg, Path::new("/p/.ferrite/claude-mcp-1.json"), Some("sess-1"))
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let pos = |f: &str| a.iter().position(|x| x == f).unwrap_or_else(|| panic!("{f} missing"));
        assert_eq!(a[pos("--tools") + 1], "");
        assert_eq!(a[pos("--mcp-config") + 1], "/p/.ferrite/claude-mcp-1.json");
        assert_eq!(a[pos("--allowedTools") + 1], "mcp__ferrite__*");
        assert_eq!(a[pos("--permission-mode") + 1], "dontAsk");
        assert_eq!(a[pos("--resume") + 1], "sess-1");
        assert_eq!(a[pos("--model") + 1], "sonnet");
        assert_eq!(a[pos("--max-turns") + 1], "70", "a backstop a little above the 60-step limit");
        assert!(a[pos("--system-prompt") + 1].starts_with("You are the AI game designer"));
        assert!(!a.iter().any(|x| x.contains("Bearer")), "no token on the command line");

        // Defaults: Opus, the compact window, no effort; the CLI's own model and window on request.
        let mut cfg = CliConfig::new(CliKind::ClaudeCode);
        let a: Vec<String> = claude_args(&cfg, Path::new("/m.json"), None).into_iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert!(a.windows(2).any(|w| w == ["--model", "opus"]));
        assert!(!a.iter().any(|x| x == "--effort" || x == "--resume"));
        let env = claude_env(&cfg);
        assert!(env.contains(&("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "160000".into())), "{env:?}");
        assert!(env.contains(&("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS", "0".into())));
        cfg.compact_at_tokens = 50_000;
        assert!(claude_env(&cfg).contains(&("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "100000".into())), "raised to Claude Code's minimum");
        cfg.compact_at_tokens = 0;
        assert!(!claude_env(&cfg).iter().any(|(k, _)| *k == "CLAUDE_CODE_AUTO_COMPACT_WINDOW"));
        cfg.model = claude_code_model(CLI_DEFAULT_MODEL);
        cfg.max_steps = 20;
        let a: Vec<String> = claude_args(&cfg, Path::new("/m.json"), None).into_iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert!(!a.contains(&"--model".to_string()), "Claude Code's own default model");
        assert!(a.windows(2).any(|w| w == ["--max-turns", "30"]));

        let mut cfg = CliConfig::new(CliKind::Codex);
        cfg.effort = Some("medium".into());
        let feats: HashSet<String> = ["shell_tool", "unified_exec", "apps", "something_else"].map(String::from).into();
        let a: Vec<String> = codex_args(&cfg, Path::new("/p"), "http://127.0.0.1:5/mcp", None, Some(&feats))
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&a[..2], ["exec", "--json"]);
        assert!(a.windows(2).any(|w| w == ["-C", "/p"]));
        assert!(a.windows(2).any(|w| w == ["--disable", "shell_tool"]));
        assert!(!a.iter().any(|x| x == "something_else"));
        assert!(a.contains(&"mcp_servers.ferrite.url=\"http://127.0.0.1:5/mcp\"".to_string()));
        assert!(a.contains(&"sandbox_mode=\"read-only\"".to_string()));
        assert!(a.contains(&"model_auto_compact_token_limit=160000".to_string()), "{a:?}");
        assert!(!a.contains(&"-m".to_string()), "Codex's default model");
        assert_eq!(a.last().map(String::as_str), Some("-"));
        cfg.compact_at_tokens = 0;
        let a: Vec<String> =
            codex_args(&cfg, Path::new("/p"), "u", None, None).into_iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert!(!a.iter().any(|x| x.starts_with("model_auto_compact_token_limit")));
        let r: Vec<String> = codex_args(&cfg, Path::new("/p"), "u", Some("th-1"), None)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&r[..2], ["exec", "resume"]);
        assert_eq!(&r[r.len() - 2..], ["th-1", "-"]);
        assert!(!r.iter().any(|x| x == "-C"));
    }
}
