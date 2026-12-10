//! The CLI backends against a mock Python executable installed as
//! `claude`, `codex` or `gemini`. It checks how it was started,
//! prints JSONL in the documented shapes and calls Ferrite's MCP server
//! over HTTP with the token it was given, so approvals, tool cards, Stop,
//! resume and the handoff run end to end. No model is called.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrite_ai::Workspace;
use ferrite_ai::designer::cli::{CliConfig, CliKind, CliSession, STEP_GRACE, detect, handoff_transcript};
use ferrite_ai::designer::{Approval, DesignerEvent, SendOutcome, StopKind};
use ferrite_ai::tools::{ApprovalKind, ApprovalRequest};
use serde_json::{Value, json};

const MOCK: &str = include_str!("mock_cli.py");

fn have_python() -> bool {
    let ok = std::process::Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("python3 is not installed: skipping the mock CLI test");
    }
    ok
}

struct Mock {
    project: PathBuf,
    program: PathBuf,
    log: PathBuf,
    script: PathBuf,
}

impl Mock {
    fn new(name: &str, kind: CliKind) -> Mock {
        let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-cli-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let bin = base.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let project = base.join("game");
        std::fs::create_dir_all(&project).unwrap();
        let program = bin.join(kind.program());
        std::fs::write(&program, MOCK).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Mock { project: project.canonicalize().unwrap(), program, log: base.join("log.jsonl"), script: base.join("script.json") }
    }

    fn script(&self, fresh: Value, resume: Value) {
        std::fs::write(&self.script, json!({"fresh": fresh, "resume": resume}).to_string()).unwrap();
    }

    fn config(&self, kind: CliKind) -> CliConfig {
        let mut c = CliConfig::new(kind);
        c.program = Some(self.program.clone());
        c.env = vec![
            ("MOCK_LOG".into(), self.log.display().to_string()),
            ("MOCK_SCRIPT".into(), self.script.display().to_string()),
        ];
        c.stop_grace = Duration::from_secs(2);
        c
    }

    fn records(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    fn starts(&self) -> Vec<Value> {
        self.records().into_iter().filter(|r| r["kind"] == "start").collect()
    }
}

fn argv(start: &Value) -> Vec<String> {
    start["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect()
}

fn after<'a>(a: &'a [String], flag: &str) -> Option<&'a str> {
    a.iter().position(|x| x == flag).and_then(|i| a.get(i + 1)).map(String::as_str)
}

/// A recording policy: deny file writes, allow the rest.
fn policy(asked: Arc<Mutex<Vec<ApprovalRequest>>>) -> Arc<dyn ferrite_ai::designer::ApprovalPolicy> {
    Arc::new(move |r: &ApprovalRequest| {
        asked.lock().unwrap().push(r.clone());
        if r.tool == "write_file" { Approval::Deny("no".into()) } else { Approval::Allow }
    })
}

fn send(s: &mut CliSession, text: &str) -> (SendOutcome, Vec<DesignerEvent>) {
    let mut events = Vec::new();
    let o = s.send(text, |e| events.push(e)).expect("send");
    (o, events)
}

fn text_of(events: &[DesignerEvent]) -> String {
    events.iter().filter_map(|e| if let DesignerEvent::TextDelta(t) = e { Some(t.as_str()) } else { None }).collect()
}

/// A stream-json partial message event.
fn se(e: Value) -> Value {
    json!({"type": "stream_event", "event": e, "parent_tool_use_id": null, "session_id": "sess-abc"})
}

fn claude_message(id: &str, text: &str) -> Vec<Value> {
    vec![
        json!({"emit": se(json!({"type": "message_start", "message": {"id": id, "usage": {"input_tokens": 12, "cache_read_input_tokens": 3000, "output_tokens": 1}}}))}),
        json!({"emit": se(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}))}),
        json!({"emit_split": se(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}))}),
        json!({"emit": se(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 50}}))}),
        json!({"emit": se(json!({"type": "message_stop"}))}),
    ]
}

fn init(session: &str) -> Value {
    json!({"emit": {"type": "system", "subtype": "init", "session_id": session, "model": "claude-mock-1",
        "tools": ["mcp__ferrite__screenshot"], "mcp_servers": [{"name": "ferrite", "status": "connected"}], "permissionMode": "dontAsk"}})
}

fn result(text: &str, cost: f64) -> Value {
    json!({"emit": {"type": "result", "subtype": "success", "is_error": false, "num_turns": 2, "result": text,
        "stop_reason": "end_turn", "total_cost_usd": cost, "usage": {"input_tokens": 24, "output_tokens": 100}, "permission_denials": [], "session_id": "sess-abc"}})
}

fn gone(pid: u64) -> bool {
    // Absent, or a zombie about to be reaped.
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(s) => s.rsplit(')').next().is_some_and(|r| r.trim_start().starts_with('Z')),
    }
}

fn wait_gone(pid: u64) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) {
        if gone(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn claude_code_end_to_end() {
    if !have_python() {
        return;
    }
    let m = Mock::new("claude", CliKind::ClaudeCode);
    let info = detect(CliKind::ClaudeCode, Some(&m.program)).unwrap();
    assert!(info.version.contains("mock claude"), "{info:?}");

    let mut fresh = vec![init("sess-abc")];
    fresh.extend(claude_message("msg_1", "Let me look at the screen."));
    fresh.extend([
        json!({"emit": se(json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "toolu_1", "name": "mcp__ferrite__screenshot", "input": {}}}))}),
        json!({"call": "screenshot", "args": {"scale": 1}}),
        json!({"call": "write_file", "args": {"path": "DESIGN.md", "content": "# Mock\n"}}),
        json!({"call": "run_frames", "args": {"frames": 5}}),
    ]);
    fresh.extend(claude_message("msg_2", " It is the copyright screen."));
    fresh.extend([result("It is the copyright screen.", 0.42), json!({"wait_stdin_eof": true})]);
    let mut resumed = vec![init("sess-abc")];
    resumed.extend(claude_message("msg_3", "Resumed."));
    resumed.extend([result("Resumed.", 0.5), json!({"wait_stdin_eof": true})]);
    m.script(json!(fresh), json!(resumed));

    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let mut s = CliSession::new(m.config(CliKind::ClaudeCode), ws).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    s.set_approval_policy(policy(asked.clone()));
    let (o, ev) = send(&mut s, "What is on the screen?");
    assert_eq!(o.stop, StopKind::EndTurn, "{ev:#?}");
    assert_eq!(o.text, "It is the copyright screen.");
    assert_eq!(text_of(&ev), "Let me look at the screen. It is the copyright screen.", "split lines are joined");

    // Tool cards come from the MCP server: the screenshot with a thumbnail.
    let shot = ev.iter().find_map(|e| match e {
        DesignerEvent::ToolResult { name, is_error: false, images, .. } if name == "screenshot" => Some(images.len()),
        _ => None,
    });
    assert_eq!(shot, Some(1), "{ev:#?}");
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolCallReady { name, input, .. } if name == "screenshot" && input["scale"] == 1)));
    // The file write raised the approval question and was refused.
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(matches!(&asked[0].kind, ApprovalKind::CreateFile { path } if path == "DESIGN.md"));
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ApprovalDenied { name, .. } if name == "write_file")));
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolResult { name, is_error: true, text, .. } if name == "write_file" && text.contains("did not allow"))));
    assert!(!m.project.join("DESIGN.md").exists());
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolResult { name, is_error: false, .. } if name == "run_frames")));
    // Usage: tokens and turns, the API-equivalent estimate, no price;
    // live after every model request, with the conversation's size then.
    let usage: Vec<(ferrite_ai::designer::Usage, u64, Option<f64>, String, u64)> = ev
        .iter()
        .filter_map(|e| match e {
            DesignerEvent::SubscriptionUsage { total, turns, api_equivalent_usd, model, context_tokens } => {
                Some((*total, *turns, *api_equivalent_usd, model.clone(), *context_tokens))
            }
            _ => None,
        })
        .collect();
    let first = usage.iter().position(|u| u.1 == 1).expect("usage after the first request");
    let screenshot = ev.iter().position(|e| matches!(e, DesignerEvent::ToolCallStart { name, .. } if name == "screenshot")).unwrap();
    assert!(
        ev.iter().position(|e| matches!(e, DesignerEvent::SubscriptionUsage { turns: 1, .. })).unwrap() < screenshot,
        "the first request's usage arrives before the run ends"
    );
    assert_eq!(usage[first].4, 3012, "context = input + cache read + cache write of that request");
    let (total, turns, eq, model, context) = usage.last().cloned().expect("usage");
    assert_eq!((turns, eq, model.as_str(), context), (2, Some(0.42), "claude-mock-1", 3012));
    assert_eq!((total.output_tokens, total.cache_read_input_tokens), (100, 6000));
    // Steps: one per tool call, against the limit.
    let steps: Vec<(u32, u32)> =
        ev.iter().filter_map(|e| if let DesignerEvent::Steps { used, limit } = e { Some((*used, *limit)) } else { None }).collect();
    assert_eq!(steps, [(0, 60), (1, 60), (2, 60), (3, 60)]);
    assert_eq!(ev.last(), Some(&DesignerEvent::Done(StopKind::EndTurn)));

    // How the CLI was started.
    let recs = m.records();
    let st = &m.starts()[0];
    let a = argv(st);
    assert_eq!(a[0], "-p");
    assert_eq!(after(&a, "--tools"), Some(""));
    assert_eq!(after(&a, "--input-format"), Some("stream-json"));
    assert_eq!(after(&a, "--output-format"), Some("stream-json"));
    assert!(a.contains(&"--strict-mcp-config".to_string()) && a.contains(&"--include-partial-messages".to_string()));
    assert_eq!(after(&a, "--allowedTools"), Some("mcp__ferrite__*"));
    assert_eq!(after(&a, "--permission-mode"), Some("dontAsk"));
    assert_eq!(after(&a, "--permission-prompts"), Some("none"));
    assert_eq!(after(&a, "--model"), Some("opus"), "Opus unless another model is chosen");
    assert_eq!(after(&a, "--max-turns"), Some("70"), "a backstop above the 60-step limit");
    assert!(!a.contains(&"--effort".to_string()));
    assert_eq!(st["env"]["CLAUDE_CODE_AUTO_COMPACT_WINDOW"], "160000", "summarise sooner than Claude Code's default");
    assert!(after(&a, "--system-prompt").is_some_and(|p| p.contains("mcp__ferrite__")));
    assert!(!a.contains(&"--resume".to_string()));
    assert!(!a.iter().any(|x| x.contains("Bearer")), "the token is not on the command line");
    assert_eq!(st["mcp_config_mode"], "0o600");
    assert_eq!(st["mcp_type"], "http");
    assert!(!Path::new(st["mcp_config_path"].as_str().unwrap()).exists(), "the MCP config is removed afterwards");
    assert_eq!(st["cwd"].as_str().map(PathBuf::from), Some(m.project.clone()));
    assert_eq!(st["env"]["CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS"], "0");
    assert_ne!(st["pgid"], json!(std::process::id()), "its own process group");
    let input: Value = serde_json::from_str(st["stdin"].as_str().unwrap()).unwrap();
    assert_eq!(input["type"], "user");
    assert_eq!(input["message"]["content"][0]["text"], "What is on the screen?");
    let calls: Vec<&Value> = recs.iter().filter(|r| r["kind"] == "call").collect();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0]["images"], 1);
    assert_eq!(calls[1]["is_error"], true);
    assert!(recs.iter().any(|r| r["kind"] == "stdin_eof"), "stdin was closed after the result");
    assert!(wait_gone(st["inv"].as_u64().unwrap()));
    assert_eq!(s.session_id(), Some("sess-abc"));
    assert!(m.project.join(".ferrite/claude-code-session.json").is_file());

    // The next message resumes the session (a new session object too).
    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let mut s = CliSession::new(m.config(CliKind::ClaudeCode), ws).unwrap();
    assert_eq!(s.totals().1, 2, "totals are kept in the project");
    let (o, ev) = send(&mut s, "Carry on");
    assert_eq!(o.stop, StopKind::EndTurn);
    assert_eq!(text_of(&ev), "Resumed.");
    let a = argv(&m.starts()[1]);
    assert_eq!(after(&a, "--resume"), Some("sess-abc"));

    // A speed mode is a model and an effort per message: the same session
    // is resumed with the new --model / --effort (Quick, then Deep, then
    // Claude Code's own default model and effort).
    for (model, effort) in [(Some("sonnet"), Some("medium")), (Some("opus"), Some("high")), (None, None)] {
        s.set_model_effort(model.map(str::to_string), effort.map(str::to_string));
        let (o, ev) = send(&mut s, "Next");
        assert_eq!(o.stop, StopKind::EndTurn, "{ev:#?}");
        let st = m.starts().last().unwrap().clone();
        assert_eq!(st["resume_id"], "sess-abc", "the conversation goes on");
        assert_eq!((st["model"].as_str(), st["effort"].as_str()), (model, effort));
        assert_eq!(s.session_id(), Some("sess-abc"));
    }
    assert_eq!(s.totals().1, 6, "one conversation's totals (2 + 1 + 3 turns)");

    // A new conversation starts a fresh session.
    s.reset().unwrap();
    assert_eq!(s.session_id(), None);
    let _ = send(&mut s, "Start again");
    assert!(!argv(m.starts().last().unwrap()).contains(&"--resume".to_string()));
}

/// The step limit through the real MCP server: calls past it are not run
/// (nor asked about) and tell the model to sum up; the send ends as
/// RequestBudget with the panel's notice.
#[test]
fn claude_code_step_limit() {
    if !have_python() {
        return;
    }
    let m = Mock::new("steps", CliKind::ClaudeCode);
    let mut fresh = vec![init("sess-steps")];
    fresh.extend(claude_message("msg_1", "Working."));
    for _ in 0..3 {
        fresh.push(json!({"call": "screen_text", "args": {}}));
    }
    // Past the limit: a write (would ask) and a long run (would ask).
    fresh.push(json!({"call": "write_file", "args": {"path": "DESIGN.md", "content": "# Late\n"}}));
    fresh.push(json!({"call": "run_frames", "args": {"frames": 20000}}));
    fresh.extend(claude_message("msg_2", " Summary: three checks done; next, the design document."));
    fresh.extend([result("Summary: three checks done; next, the design document.", 0.2), json!({"wait_stdin_eof": true})]);
    m.script(json!(fresh), json!([]));
    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let mut cfg = m.config(CliKind::ClaudeCode);
    cfg.max_steps = 3;
    cfg.compact_at_tokens = 0;
    let mut s = CliSession::new(cfg, ws).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    s.set_approval_policy(policy(asked.clone()));
    let (o, ev) = send(&mut s, "Check everything");
    assert_eq!(o.stop, StopKind::RequestBudget, "{ev:#?}");
    assert!(o.text.starts_with("Summary"), "the model's wrap-up is the reply");
    assert!(asked.lock().unwrap().is_empty(), "calls past the limit are not asked about");
    assert!(!m.project.join("DESIGN.md").exists());
    let calls: Vec<Value> = m.records().into_iter().filter(|r| r["kind"] == "call").collect();
    assert_eq!(calls.len(), 5);
    for c in &calls[..3] {
        assert_eq!(c["is_error"], false, "{c}");
    }
    for c in &calls[3..] {
        assert_eq!(c["is_error"], true);
        let t = c["text"].as_str().unwrap();
        assert!(t.contains("step limit (3 steps) is reached") && t.contains("summarise"), "{t}");
    }
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolResult { name, is_error: true, text, .. } if name == "run_frames" && text.contains("step limit"))));
    let steps: Vec<u32> = ev.iter().filter_map(|e| if let DesignerEvent::Steps { used, .. } = e { Some(*used) } else { None }).collect();
    assert_eq!(steps, [0, 1, 2, 3, 4, 5]);
    let n = ev.len();
    assert!(matches!(&ev[n - 2], DesignerEvent::Notice(t) if t.contains("Step limit reached") && t.contains("continue")), "{:?}", ev[n - 2]);
    assert_eq!(ev[n - 1], DesignerEvent::Done(StopKind::RequestBudget));
    let a = argv(&m.starts()[0]);
    assert_eq!(after(&a, "--max-turns"), Some(&*(3 + 2 * STEP_GRACE).to_string()));
    assert!(m.starts()[0]["env"]["CLAUDE_CODE_AUTO_COMPACT_WINDOW"].is_null(), "0: Claude Code's own window");
}

#[test]
fn claude_code_handoff_and_resume_failure() {
    if !have_python() {
        return;
    }
    let m = Mock::new("handoff", CliKind::ClaudeCode);
    std::fs::create_dir_all(m.project.join(".ferrite")).unwrap();
    let conv = json!({"format": 1, "model": "claude-opus-5-5", "prefix_hash": "x", "messages": [
        {"role": "user", "content": [{"type": "text", "text": "Make a game about pubs."}]},
        {"role": "assistant", "content": [
            {"type": "thinking", "thinking": "SECRET_THINKING", "signature": "s"},
            {"type": "text", "text": "Here is the plan."},
            {"type": "tool_use", "id": "t1", "name": "write_file", "input": {"path": "DESIGN.md", "content": "SECRET_TOOL_INPUT"}}]},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "SECRET_TOOL_RESULT"}]}]},
        {"role": "assistant", "content": [{"type": "text", "text": "Built stage 1."}]}
    ], "totals": {"usage": {}, "cost_usd": 1.0, "requests": 2}});
    std::fs::write(m.project.join(".ferrite/conversation.json"), conv.to_string()).unwrap();
    let mut fresh = vec![init("sess-new")];
    fresh.extend(claude_message("msg_1", "Carrying on."));
    fresh.extend([result("Carrying on.", 0.1), json!({"wait_stdin_eof": true})]);
    // Resuming an unknown session fails the way Claude Code does.
    let resume = json!([{"stderr": "No conversation found with session ID: sess-gone"}, {"exit": 1}]);
    m.script(json!(fresh), resume);

    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let (t, n) = handoff_transcript(&ws, 20_000).unwrap();
    assert_eq!(n, 3);
    assert!(t.contains("Person: Make a game about pubs.") && t.contains("Designer: Built stage 1."), "{t}");
    assert!(!t.contains("SECRET"), "no tool payloads or reasoning: {t}");
    let (short, _) = handoff_transcript(&ws, 30).unwrap();
    assert!(short.contains("earlier messages are not shown") && short.contains("Built stage 1."), "{short}");

    let mut s = CliSession::new(m.config(CliKind::ClaudeCode), ws.clone()).unwrap();
    assert_eq!(s.pending_handoff(), Some(3));
    let (o, ev) = send(&mut s, "carry on");
    assert_eq!(o.stop, StopKind::EndTurn, "{ev:#?}");
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::Notice(n) if n.contains("earlier conversation (3 messages"))));
    let st = &m.starts()[0];
    let input: Value = serde_json::from_str(st["stdin"].as_str().unwrap()).unwrap();
    let text = input["message"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("<earlier_conversation>") && text.contains("read DESIGN.md"), "{text}");
    assert!(text.contains("Here is the plan.") && text.ends_with("carry on"), "{text}");
    assert!(!text.contains("SECRET"), "{text}");
    assert_eq!(s.pending_handoff(), None, "handed over once");

    // The saved session is gone: the next send starts afresh (once).
    let state = m.project.join(".ferrite/claude-code-session.json");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
    v["session_id"] = json!("sess-gone");
    std::fs::write(&state, v.to_string()).unwrap();
    let (o, ev) = send(&mut s, "and again");
    assert_eq!(o.stop, StopKind::EndTurn, "{ev:#?}");
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::Notice(n) if n.contains("could not be resumed"))));
    assert!(!ev.iter().any(|e| matches!(e, DesignerEvent::Error { .. })));
    let starts = m.starts();
    assert_eq!(starts.len(), 3);
    assert_eq!(after(&argv(&starts[1]), "--resume"), Some("sess-gone"));
    assert!(!argv(&starts[2]).contains(&"--resume".to_string()));
    let input: Value = serde_json::from_str(starts[2]["stdin"].as_str().unwrap()).unwrap();
    assert!(!input["message"]["content"][0]["text"].as_str().unwrap().contains("<earlier_conversation>"));
    assert_eq!(s.session_id(), Some("sess-new"));
}

#[test]
fn claude_code_not_logged_in() {
    if !have_python() {
        return;
    }
    let m = Mock::new("login", CliKind::ClaudeCode);
    m.script(
        json!([
            init("sess-x"),
            {"emit": {"type": "assistant", "message": {"id": "m1", "content": [{"type": "text", "text": "Not logged in · Please run /login"}], "usage": {}}, "error": "authentication_failed", "parent_tool_use_id": null}},
            {"emit": {"type": "result", "subtype": "success", "is_error": true, "result": "Not logged in · Please run /login", "total_cost_usd": 0, "usage": {}}},
            {"wait_stdin_eof": true},
            {"exit": 1}
        ]),
        json!([]),
    );
    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let mut s = CliSession::new(m.config(CliKind::ClaudeCode), ws).unwrap();
    let (o, ev) = send(&mut s, "hello");
    assert_eq!(o.stop, StopKind::Error);
    let err = ev.iter().find_map(|e| if let DesignerEvent::Error { message, .. } = e { Some(message.clone()) } else { None }).unwrap();
    assert!(err.contains("Not logged in") && err.contains("run `claude` once in a terminal"), "{err}");
}

#[test]
fn claude_code_stop_kills_the_process_group() {
    if !have_python() {
        return;
    }
    let m = Mock::new("stop", CliKind::ClaudeCode);
    let mut fresh = vec![init("sess-stop")];
    fresh.extend(claude_message("msg_1", "Running it for a while."));
    fresh.extend([
        json!({"sleeper": 120}),
        // A long run: needs approval, then runs until stopped.
        json!({"call": "run_frames", "args": {"frames": 30000}}),
        json!({"sleep": 120}),
    ]);
    m.script(json!(fresh), json!([]));
    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let mut s = CliSession::new(m.config(CliKind::ClaudeCode), ws).unwrap();
    let (asked_tx, asked_rx) = mpsc::channel();
    let asked_tx = Mutex::new(asked_tx);
    s.set_approval_policy(Arc::new(move |r: &ApprovalRequest| {
        let _ = asked_tx.lock().unwrap().send(r.clone());
        Approval::Allow
    }));
    let cancel = s.cancel_handle();
    let worker = std::thread::spawn(move || {
        let mut events = Vec::new();
        let t0 = Instant::now();
        let o = s.send("Play it", |e| events.push(e)).unwrap();
        (o, events, t0)
    });
    let req = asked_rx.recv_timeout(Duration::from_secs(60)).expect("the long run asks first");
    assert!(matches!(req.kind, ApprovalKind::LongRun { frames: 30000 }));
    std::thread::sleep(Duration::from_millis(500));
    let stopped_at = Instant::now();
    cancel.cancel();
    let (o, ev, _) = worker.join().unwrap();
    assert!(stopped_at.elapsed() < Duration::from_secs(8), "Stop took {:?}", stopped_at.elapsed());
    assert_eq!(o.stop, StopKind::Cancelled);
    assert_eq!(ev.last(), Some(&DesignerEvent::Done(StopKind::Cancelled)));
    // The running tool was stopped too.
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolResult { name, .. } if name == "run_frames")), "{ev:#?}");
    let recs = m.records();
    let cli = m.starts()[0]["inv"].as_u64().unwrap();
    let sleeper = recs.iter().find(|r| r["kind"] == "sleeper").and_then(|r| r["pid"].as_u64()).unwrap();
    assert!(wait_gone(cli), "the CLI is gone");
    assert!(wait_gone(sleeper), "its child is gone too");
}

#[test]
fn codex_end_to_end() {
    if !have_python() {
        return;
    }
    let m = Mock::new("codex", CliKind::Codex);
    let fresh = json!([
        {"emit": {"type": "thread.started", "thread_id": "th-123"}},
        {"emit": {"type": "turn.started"}},
        {"emit": {"type": "item.completed", "item": {"id": "item_0", "type": "reasoning", "text": "**Checking the screen**"}}},
        {"emit": {"type": "item.started", "item": {"id": "item_1", "type": "mcp_tool_call", "server": "ferrite", "tool": "screenshot", "arguments": {"scale": 1}, "status": "in_progress"}}},
        {"call": "screenshot", "args": {"scale": 1}},
        {"emit": {"type": "item.completed", "item": {"id": "item_1", "type": "mcp_tool_call", "server": "ferrite", "tool": "screenshot", "arguments": {"scale": 1}, "result": {"content": []}, "status": "completed"}}},
        {"call": "write_file", "args": {"path": "notes.txt", "content": "x"}},
        {"emit": {"type": "item.started", "item": {"id": "item_2", "type": "command_execution", "command": "bash -lc ls", "aggregated_output": "", "exit_code": null, "status": "in_progress"}}},
        {"emit": {"type": "item.completed", "item": {"id": "item_2", "type": "command_execution", "command": "bash -lc ls", "aggregated_output": "", "exit_code": 1, "status": "failed"}}},
        {"emit_split": {"type": "item.completed", "item": {"id": "item_3", "type": "agent_message", "text": "The machine shows the copyright screen."}}},
        {"emit": {"type": "turn.completed", "usage": {"input_tokens": 1000, "cached_input_tokens": 800, "output_tokens": 50, "reasoning_output_tokens": 10}}}
    ]);
    let resume = json!([
        {"emit": {"type": "thread.started", "thread_id": "th-123"}},
        {"emit": {"type": "turn.started"}},
        {"emit": {"type": "item.completed", "item": {"id": "item_0", "type": "agent_message", "text": "Again."}}},
        {"emit": {"type": "turn.completed", "usage": {"input_tokens": 10, "cached_input_tokens": 0, "output_tokens": 5}}}
    ]);
    m.script(fresh, resume);
    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let mut cfg = m.config(CliKind::Codex);
    cfg.model = Some("gpt-mock".into());
    cfg.effort = Some("high".into());
    let mut s = CliSession::new(cfg, ws).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    s.set_approval_policy(policy(asked.clone()));
    let (o, ev) = send(&mut s, "What is on the screen?");
    assert_eq!(o.stop, StopKind::EndTurn, "{ev:#?}");
    assert_eq!(text_of(&ev), "The machine shows the copyright screen.");
    assert!(ev.contains(&DesignerEvent::ThinkingDelta("**Checking the screen**".into())));
    let starts: Vec<&str> =
        ev.iter().filter_map(|e| if let DesignerEvent::ToolCallStart { name, .. } = e { Some(name.as_str()) } else { None }).collect();
    assert_eq!(starts, ["screenshot", "write_file", "shell"], "one card per call, shell commands shown");
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolResult { name, images, .. } if name == "screenshot" && images.len() == 1)));
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::ToolResult { name, is_error: true, .. } if name == "shell")));
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(!m.project.join("notes.txt").exists());
    let usage = ev.iter().rev().find_map(|e| match e {
        DesignerEvent::SubscriptionUsage { total, turns, api_equivalent_usd, .. } => Some((*total, *turns, *api_equivalent_usd)),
        _ => None,
    });
    let (total, turns, eq) = usage.unwrap();
    assert_eq!((total.input_tokens, total.cache_read_input_tokens, total.output_tokens, turns, eq), (200, 800, 50, 1, None));

    let st = &m.starts()[0];
    let a = argv(st);
    assert_eq!(&a[..2], ["exec", "--json"]);
    for f in ["--skip-git-repo-check", "--ignore-user-config"] {
        assert!(a.contains(&f.to_string()), "{f}");
    }
    assert_eq!(after(&a, "-C"), m.project.to_str());
    assert_eq!(after(&a, "-m"), Some("gpt-mock"));
    let disabled: Vec<&str> = a.windows(2).filter(|w| w[0] == "--disable").map(|w| w[1].as_str()).collect();
    assert_eq!(disabled, ["shell_tool", "unified_exec", "apps", "memories"], "only the features this Codex lists");
    for c in [
        "sandbox_mode=\"read-only\"",
        "approval_policy=\"never\"",
        "mcp_servers.ferrite.bearer_token_env_var=\"FERRITE_MCP_TOKEN\"",
        "mcp_servers.ferrite.default_tools_approval_mode=\"approve\"",
        "model_reasoning_effort=\"high\"",
    ] {
        assert!(a.contains(&c.to_string()), "{c}: {a:?}");
    }
    assert!(a.iter().any(|x| x.starts_with("developer_instructions=\"You are the AI game designer")));
    assert_eq!(a.last().map(String::as_str), Some("-"));
    assert_eq!(st["stdin"], "What is on the screen?");
    assert!(st["env"]["FERRITE_MCP_TOKEN"].as_str().is_some_and(|t| t.len() >= 16));
    assert!(!a.iter().any(|x| x.contains(st["env"]["FERRITE_MCP_TOKEN"].as_str().unwrap())), "the token is not on the command line");
    assert_eq!(st["cwd"].as_str().map(PathBuf::from), Some(m.project.clone()));

    // Another speed mode on the next message: the same thread, resumed
    // with the mode's model and reasoning effort.
    s.set_model_effort(Some("gpt-mock-mini".into()), Some("low".into()));
    let (o, ev) = send(&mut s, "Again");
    assert_eq!(o.stop, StopKind::EndTurn, "{ev:#?}");
    let st = &m.starts()[1];
    let a = argv(st);
    assert_eq!(&a[..3], ["exec", "resume", "--json"]);
    assert_eq!(&a[a.len() - 2..], ["th-123", "-"]);
    assert!(!a.contains(&"-C".to_string()));
    assert_eq!((st["resume_id"].as_str(), st["model"].as_str(), st["effort"].as_str()), (Some("th-123"), Some("gpt-mock-mini"), Some("low")));
    // Codex's own model and effort: neither flag.
    s.set_model_effort(None, None);
    let _ = send(&mut s, "Once more");
    let st = &m.starts()[2];
    assert_eq!((st["resume_id"].as_str(), st["model"].as_str(), st["effort"].as_str()), (Some("th-123"), None, None));
}

/// A CLI that keeps calling tools after the step limit (here Codex, which
/// has no turn limit of its own) is stopped after STEP_GRACE refused calls.
#[test]
fn codex_stopped_after_the_step_limit_grace() {
    if !have_python() {
        return;
    }
    let m = Mock::new("codex-steps", CliKind::Codex);
    let mut fresh = vec![json!({"emit": {"type": "thread.started", "thread_id": "th-steps"}}), json!({"emit": {"type": "turn.started"}})];
    for _ in 0..(2 + STEP_GRACE + 6) {
        fresh.push(json!({"call": "screen_text", "args": {}}));
    }
    fresh.push(json!({"sleep": 60}));
    m.script(json!(fresh), json!([]));
    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let mut cfg = m.config(CliKind::Codex);
    cfg.max_steps = 2;
    cfg.compact_at_tokens = 120_000;
    let mut s = CliSession::new(cfg, ws).unwrap();
    let t0 = Instant::now();
    let (o, ev) = send(&mut s, "Go on and on");
    assert!(t0.elapsed() < Duration::from_secs(30), "{:?}", t0.elapsed());
    assert_eq!(o.stop, StopKind::RequestBudget, "{ev:#?}");
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::Notice(t) if t.contains("kept calling tools"))));
    assert!(ev.iter().any(|e| matches!(e, DesignerEvent::Notice(t) if t.contains("Step limit reached"))));
    assert!(!ev.iter().any(|e| matches!(e, DesignerEvent::Error { .. })), "{ev:#?}");
    let calls: Vec<Value> = m.records().into_iter().filter(|r| r["kind"] == "call").collect();
    let ran = calls.iter().filter(|c| c["is_error"] == false).count();
    assert_eq!(ran, 2);
    // The call that went past the grace may die unlogged with the mock.
    assert!(calls.len() as u32 >= 2 + STEP_GRACE, "{}", calls.len());
    assert!(calls[2..].iter().all(|c| c["is_error"] == true));
    let st = &m.starts()[0];
    assert!(wait_gone(st["inv"].as_u64().unwrap()), "the CLI is gone");
    assert!(argv(st).contains(&"model_auto_compact_token_limit=120000".to_string()));
}

#[test]
fn codex_not_logged_in() {
    if !have_python() {
        return;
    }
    let m = Mock::new("codex-login", CliKind::Codex);
    m.script(json!([{"stderr": "Error: Not logged in. Run codex login."}, {"exit": 1}]), json!([]));
    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let mut s = CliSession::new(m.config(CliKind::Codex), ws).unwrap();
    let (o, ev) = send(&mut s, "hi");
    assert_eq!(o.stop, StopKind::Error);
    let err = ev.iter().find_map(|e| if let DesignerEvent::Error { message, .. } = e { Some(message.clone()) } else { None }).unwrap();
    assert!(err.contains("Not logged in") && err.contains("codex login"), "{err}");
}

#[test]
fn missing_cli() {
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-cli-{}-missing", std::process::id()));
    let ws = Workspace::new(&base).unwrap().into_shared();
    let mut cfg = CliConfig::new(CliKind::ClaudeCode);
    cfg.program = Some(base.join("no-such-claude"));
    let mut s = CliSession::new(cfg, ws).unwrap();
    let e = s.send("hi", |_| {}).unwrap_err();
    assert!(e.to_string().contains("not found"), "{e}");
    assert!(detect(CliKind::Codex, Some(&base.join("no-such-codex"))).is_err());
}

#[test]
fn studio_window_turn_keeps_the_previous_cli_session_private() {
    if !have_python() {
        return;
    }
    for kind in [CliKind::ClaudeCode, CliKind::Codex] {
        let m = Mock::new("studio-window", kind);
        let steps = |id: &str| match kind {
            CliKind::Gemini => unreachable!(),
            CliKind::ClaudeCode => json!([init(id), result("OK", 0.01), {"wait_stdin_eof": true}]),
            CliKind::Codex => json!([
                {"emit":{"type":"thread.started","thread_id":id}},
                {"emit":{"type":"turn.started"}},
                {"emit":{"type":"item.completed","item":{"id":"reply","type":"agent_message","text":"OK"}}},
                {"emit":{"type":"turn.completed","usage":{"input_tokens":2,"cached_input_tokens":0,"output_tokens":1}}}
            ]),
        };
        m.script(steps("persistent"), steps("persistent"));
        let workspace = Workspace::new(&m.project).unwrap().into_shared();
        let mut session = CliSession::new(m.config(kind), workspace.clone()).unwrap();
        session.send("First text", |_| {}).unwrap();
        assert_eq!(session.session_id(), Some("persistent"));

        m.script(steps("private"), steps("persistent"));
        workspace.lock().unwrap().set_studio_view(Some(zx_gfx::Image::filled(3, 2, [1, 2, 3, 255]).encode_png()));
        session.send("See my Studio", |_| {}).unwrap();
        assert_eq!(session.session_id(), Some("persistent"));
        session.send("Back to text", |_| {}).unwrap();
        let starts = m.starts();
        let private_flag = if kind == CliKind::ClaudeCode { "--no-session-persistence" } else { "--ephemeral" };
        assert!(!argv(&starts[0]).iter().any(|x| x == private_flag));
        assert!(argv(&starts[1]).iter().any(|x| x == private_flag));
        assert!(starts[1]["resume_id"].is_null());
        assert!(!argv(&starts[2]).iter().any(|x| x == private_flag));
        assert_eq!(starts[2]["resume_id"], "persistent");
    }
}

#[test]
fn gemini_project_tools_approval_and_resume() {
    if !have_python() { return; }
    let m = Mock::new("gemini-mcp", CliKind::Gemini);
    let id = "97b69216-1b4c-4cd2-834e-101cc7194a19";
    let start = json!({"emit": {"type": "init", "session_id": id, "model": "gemini-test"}});
    let end = json!({"emit": {"type": "result", "status": "success"}});
    m.script(
        json!([
            start,
            {"call": "read_manual", "args": {"topic": "studio", "line_count": 2}},
            {"call": "write_file", "args": {"path": "proposal.asm", "content": "nop"}},
            {"emit": {"type": "message", "role": "assistant", "content": "Read the guide."}},
            end
        ]),
        json!([start, {"emit": {"type": "message", "role": "assistant", "content": "Resumed."}}, end]),
    );
    let mut cfg = m.config(CliKind::Gemini);
    cfg.model = Some("gemini-test".into());
    let ws = Workspace::new(&m.project).unwrap().into_shared();
    let mut session = CliSession::new(cfg.clone(), ws.clone()).unwrap();
    session.set_approval_policy(policy(Arc::new(Mutex::new(Vec::new()))));
    let (answer, events) = send(&mut session, "Read the guide and propose a file.");
    assert_eq!(answer.text, "Read the guide.");
    assert!(events.iter().any(|ev| matches!(ev, DesignerEvent::ApprovalDenied { .. })));
    assert!(events.iter().any(|ev| matches!(ev,
        DesignerEvent::ToolResult { name, text, .. } if name == "read_manual" && text.contains("Ferrite AI operator guide")
    )));
    assert!(!m.project.join("proposal.asm").exists());
    let mut resumed = CliSession::new(cfg, ws).unwrap();
    assert_eq!(resumed.session_id(), Some(id));
    assert_eq!(send(&mut resumed, "Continue").0.text, "Resumed.");
    let starts = m.starts();
    assert_eq!(starts[1]["resume_id"], id);
    assert_ne!(starts[0]["cwd"], m.project.to_str().unwrap());
    assert_eq!(starts[0]["cwd"], starts[1]["cwd"]);
}
