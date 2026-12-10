//! The AI game designer's worker thread (`ai` feature): one session per
//! project and settings, `send` run off the UI thread, events and approval
//! requests passed to the panel. The session's brain is the Claude API
//! (`ferrite_ai::designer::DesignerSession`) or the user's logged-in AI
//! CLI (`ferrite_ai::designer::cli::CliSession`: Claude Code or Codex);
//! both use the same tools, approvals and machine. Nothing here touches
//! the network until the user sends a message.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferrite_ai::designer::cli::{CliConfig, CliKind, CliSession};
use ferrite_ai::designer::{
    Approval, ApprovalPolicy, CancelHandle, Credentials, DesignerConfig, DesignerError, DesignerEvent, DesignerSession,
    SendOutcome,
};
use ferrite_ai::tools::{ApprovalKind, ApprovalRequest};

use crate::config::{AiBackend, ModeChoice};
use crate::emu::Command;
use crate::ui::Waker;

/// Settings that shape a session (a change opens it again; the project's
/// conversation is resumed). The model and effort are not among them: they
/// are the speed mode's, sent with each message ([`Designer::send`]), so a
/// mode change keeps the conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub backend: AiBackend,
    pub budget_usd: f64,
    /// An optional session key scoped to this provider.
    pub api_key: Option<String>,
    /// Local model server or test fixture. Hosted provider URLs are fixed.
    pub base_url: Option<String>,
    pub model_images: bool,
    /// The CLI backends: the executable (None: found on PATH).
    pub cli_program: Option<PathBuf>,
    /// Steps one message may take (API requests, or a CLI's tool calls).
    pub max_steps: u32,
    /// The CLIs: summarise the conversation near this size (0: their default).
    pub compact_at_tokens: u64,
    /// Tests only: more environment for the CLI.
    pub cli_env: Vec<(String, String)>,
}

impl Settings {
    /// The CLI of a CLI backend.
    pub fn cli_kind(&self) -> Option<CliKind> {
        match self.backend {
            AiBackend::ClaudeCode => Some(CliKind::ClaudeCode),
            AiBackend::Codex => Some(CliKind::Codex),
            AiBackend::GeminiCli => Some(CliKind::Gemini),
            _ => None,
        }
    }
}

pub enum FromWorker {
    Event(DesignerEvent),
    /// The session asks whether a tool may write files / run long.
    Approval {
        request: ApprovalRequest,
        reply: Sender<Approval>,
    },
    /// A session was opened on the project (a saved conversation resumes).
    Opened {
        messages: usize,
        cost_usd: f64,
    },
    /// A CLI session was opened (with the CLI session it continues).
    OpenedCli {
        backend: &'static str,
        session: Option<String>,
    },
    Finished(Result<SendOutcome, String>),
}

enum Job {
    Send { text: String, settings: Settings, mode: ModeChoice, project: PathBuf, studio_view: Option<Vec<u8>> },
    Reset { settings: Settings, project: PathBuf },
}

/// The session's brain.
enum Brain {
    Api(DesignerSession),
    Cli(CliSession),
}

impl Brain {
    fn workspace(&self) -> &ferrite_ai::SharedWorkspace {
        match self {
            Brain::Api(s) => s.workspace(),
            Brain::Cli(s) => s.workspace(),
        }
    }

    fn cancel_handle(&self) -> CancelHandle {
        match self {
            Brain::Api(s) => s.cancel_handle(),
            Brain::Cli(s) => s.cancel_handle(),
        }
    }

    fn reset(&mut self) -> Result<(), DesignerError> {
        match self {
            Brain::Api(s) => s.reset(),
            Brain::Cli(s) => s.reset(),
        }
    }

    /// The model and effort of the next message, on the same session: the
    /// API's next requests, or `--model`/`--effort` (Codex: `-m` and
    /// `model_reasoning_effort`) on the CLI's resume. Empty: the CLI's own
    /// default (the API keeps its current value).
    fn set_mode(&mut self, mode: &ModeChoice) {
        let (model, effort) = (mode.model.trim(), mode.effort.trim());
        match self {
            Brain::Api(s) => s.set_model_effort(model, effort),
            Brain::Cli(s) => {
                let model = Some(model).filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("default"));
                s.set_model_effort(model.map(str::to_string), Some(effort.to_string()));
            }
        }
    }

    fn send(&mut self, text: &str, on_event: impl FnMut(DesignerEvent) + Send) -> Result<SendOutcome, DesignerError> {
        match self {
            Brain::Api(s) => s.send(text, on_event),
            Brain::Cli(s) => s.send(text, on_event),
        }
    }
}

/// Which approval questions are answered "allow" without asking (the
/// panel's "Always allow" and its settings; read when a call asks).
#[derive(Debug, Default)]
pub struct AutoApprove {
    pub files: AtomicBool,
    pub long_runs: AtomicBool,
}

impl AutoApprove {
    pub fn allows(&self, kind: &ApprovalKind) -> bool {
        match kind {
            ApprovalKind::CreateFile { .. } | ApprovalKind::OverwriteFile { .. } | ApprovalKind::BuildOutput { .. } => {
                self.files.load(Ordering::SeqCst)
            }
            ApprovalKind::LongRun { .. } => self.long_runs.load(Ordering::SeqCst),
            #[allow(unreachable_patterns)]
            _ => false,
        }
    }
}

enum WorkerState {
    Idle,
    BorrowingMachine(CancelHandle),
    Closed,
}

pub struct Designer {
    tx: Sender<Job>,
    pub rx: Receiver<FromWorker>,
    state: Arc<Mutex<WorkerState>>,
    emu: Sender<Command>,
    auto: Arc<AutoApprove>,
}

impl Designer {
    pub fn new(emu: Sender<Command>, waker: Waker) -> Designer {
        let (tx, jobs) = mpsc::channel();
        let (out, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(WorkerState::Idle));
        let auto = Arc::new(AutoApprove::default());
        let (worker_state, worker_emu, approvals) = (state.clone(), emu.clone(), auto.clone());
        let r = std::thread::Builder::new()
            .name("ai-designer".into())
            .spawn(move || worker(jobs, out, worker_emu, waker, worker_state, approvals));
        if let Err(e) = r {
            log::error!("cannot start the designer thread: {e}");
        }
        Designer { tx, rx, state, emu, auto }
    }

    /// Which questions to answer "allow" without asking (takes effect at
    /// the next question, also in a running send).
    pub fn set_auto_approve(&self, files: bool, long_runs: bool) {
        self.auto.files.store(files, Ordering::SeqCst);
        self.auto.long_runs.store(long_runs, Ordering::SeqCst);
    }

    /// Send a message with the speed mode's model and effort (a mode
    /// change keeps the session and its conversation).
    pub fn send(&self, text: String, settings: Settings, mode: ModeChoice, project: PathBuf, studio_view: Option<Vec<u8>>) {
        let _ = self.tx.send(Job::Send { text, settings, mode, project, studio_view });
    }

    /// Stop a running send (the Stop button): the API request, or the
    /// CLI's process group and the tools it is running.
    pub fn stop(&self) {
        if let WorkerState::BorrowingMachine(c) = &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            c.cancel();
        }
    }

    /// Start the conversation of this backend over (the API conversation
    /// is archived in the project; a CLI backend starts a new CLI session).
    pub fn reset(&self, settings: Settings, project: PathBuf) {
        let _ = self.tx.send(Job::Reset { settings, project });
    }
}

impl Drop for Designer {
    fn drop(&mut self) {
        // Return the running machine now. An old worker finishing later
        // must never restore its machine over the newly opened game.
        self.set_auto_approve(false, false);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let WorkerState::BorrowingMachine(handle) = std::mem::replace(&mut *state, WorkerState::Closed) {
            handle.close();
            let _ = self.emu.send(Command::AiEnd(None));
        }
    }
}

fn worker(
    jobs: Receiver<Job>,
    out: Sender<FromWorker>,
    emu: Sender<Command>,
    waker: Waker,
    state: Arc<Mutex<WorkerState>>,
    auto: Arc<AutoApprove>,
) {
    let mut current: Option<(PathBuf, Settings, Brain)> = None;
    let say = |m: FromWorker| {
        let _ = out.send(m);
        waker();
    };
    for job in jobs {
        if matches!(*state.lock().unwrap_or_else(|e| e.into_inner()), WorkerState::Closed) {
            break;
        }
        match job {
            Job::Reset { settings, project } => {
                if !current.as_ref().is_some_and(|(p, s, _)| *p == project && *s == settings) {
                    current = match open(&project, &settings, None, &out, &waker, &auto) {
                        Ok(b) => Some((project, settings, b)),
                        Err(e) => {
                            say(FromWorker::Event(DesignerEvent::Error { message: e, retryable: false }));
                            None
                        }
                    };
                }
                if let Some((_, _, s)) = current.as_mut()
                    && let Err(e) = s.reset()
                {
                    say(FromWorker::Event(DesignerEvent::Error { message: e.to_string(), retryable: false }));
                }
            }
            Job::Send { text, settings, mode, project, studio_view } => {
                let fresh = !current.as_ref().is_some_and(|(p, s, _)| *p == project && *s == settings);
                if fresh {
                    current = None;
                    match open(&project, &settings, Some(&mode), &out, &waker, &auto) {
                        Ok(b) => {
                            match &b {
                                Brain::Api(s) => {
                                    let t = s.totals();
                                    say(FromWorker::Opened { messages: s.messages().len(), cost_usd: t.cost_usd });
                                }
                                Brain::Cli(s) => {
                                    say(FromWorker::OpenedCli {
                                        backend: s.config().kind.name(),
                                        session: s.session_id().map(str::to_string),
                                    });
                                    if s.totals().1 > 0 {
                                        say(FromWorker::Event(s.usage_event()));
                                    }
                                }
                            }
                            current = Some((project.clone(), settings.clone(), b));
                        }
                        Err(e) => {
                            say(FromWorker::Finished(Err(e)));
                            continue;
                        }
                    }
                }
                let Some((_, _, session)) = current.as_mut() else { continue };
                session.set_mode(&mode);
                // Borrow the machine the user sees.
                let ws = session.workspace().clone();
                ws.lock().unwrap_or_else(|e| e.into_inner()).set_studio_view(studio_view);
                let (rtx, rrx) = mpsc::channel();
                {
                    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
                    if matches!(*state, WorkerState::Closed) { break; }
                    *state = WorkerState::BorrowingMachine(session.cancel_handle());
                    let _ = emu.send(Command::AiBegin(rtx));
                }
                let borrowed = match rrx.recv_timeout(Duration::from_secs(3)) {
                    Ok((model, state)) => {
                        if let Ok(mut w) = ws.lock() {
                            let mut m = zx::Machine::new(model);
                            if m.load_state(&state).is_ok() {
                                w.machine = m;
                            }
                        }
                        true
                    }
                    Err(_) => false,
                };
                {
                    let state = state.lock().unwrap_or_else(|e| e.into_inner());
                    if matches!(*state, WorkerState::Closed) { break; }
                    if borrowed {
                        let _ = emu.send(Command::AiShow(ws.clone()));
                    }
                }
                let (o, w) = (out.clone(), waker.clone());
                let r = session.send(&text, move |e| {
                    let _ = o.send(FromWorker::Event(e));
                    w();
                });
                ws.lock().unwrap_or_else(|e| e.into_inner()).set_studio_view(None);
                {
                    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
                    if matches!(*state, WorkerState::Closed) { break; }
                    let _ = emu.send(Command::AiEnd(borrowed.then_some(ws)));
                    *state = WorkerState::Idle;
                }
                say(FromWorker::Finished(r.map_err(|e| e.to_string())));
            }
        }
    }
}

/// Open a session; `mode` gives its first model and effort (later ones
/// come with each message).
fn open(
    project: &std::path::Path,
    s: &Settings,
    mode: Option<&ModeChoice>,
    out: &Sender<FromWorker>,
    waker: &Waker,
    auto: &Arc<AutoApprove>,
) -> Result<Brain, String> {
    let ws = ferrite_ai::Workspace::new(project).map_err(|e| format!("{}: {e}", project.display()))?.into_shared();
    let (o, w, auto) = (out.clone(), waker.clone(), auto.clone());
    let policy = move |r: &ApprovalRequest| -> Approval {
        if auto.allows(&r.kind) {
            return Approval::Allow;
        }
        let (tx, rx) = mpsc::channel();
        if o.send(FromWorker::Approval { request: r.clone(), reply: tx }).is_err() {
            return Approval::Deny("the window is gone".into());
        }
        w();
        rx.recv().unwrap_or(Approval::Deny("no answer".into()))
    };
    let policy: Arc<dyn ApprovalPolicy> = Arc::new(policy);
    if let Some(kind) = s.cli_kind() {
        let mut cfg = CliConfig::new(kind);
        cfg.program = s.cli_program.clone();
        cfg.max_steps = s.max_steps;
        cfg.compact_at_tokens = s.compact_at_tokens;
        cfg.env = s.cli_env.clone();
        let mut session = CliSession::new(cfg, ws).map_err(|e| e.to_string())?;
        session.set_approval_policy(policy);
        let mut brain = Brain::Cli(session);
        if let Some(m) = mode {
            brain.set_mode(m);
        }
        return Ok(brain);
    }
    let mut cfg = DesignerConfig::default();
    // The first model and effort: no switch (and no cache-miss notice for
    // one) when the session opens.
    if let Some(m) = mode {
        if !m.model.trim().is_empty() {
            cfg.model = m.model.trim().to_string();
        }
        if !m.effort.trim().is_empty() {
            cfg.effort = m.effort.trim().to_string();
        }
    }
    let mut cfg = DesignerConfig {
        max_cost_per_send_usd: Some(s.budget_usd.max(0.01)),
        max_requests_per_send: s.max_steps.max(1),
        credentials: s.api_key.clone().map_or(Credentials::Auto, Credentials::ApiKey),
        ..cfg
    };
    if s.backend.chat() {
        let hosted = s.backend.hosted();
        use ferrite_ai::designer::ChatProtocol;
        cfg.chat = Some(match s.backend {
            AiBackend::Ollama => ChatProtocol::Ollama,
            AiBackend::LmStudio | AiBackend::LlamaCpp => ChatProtocol::Local,
            _ => ChatProtocol::Compatible,
        });
        cfg.base_url = match hosted {
            Some(p) => p.endpoint(&cfg.model)?.strip_suffix("/chat/completions").ok_or("Invalid chat endpoint")?.to_owned(),
            None => s.base_url.clone().ok_or("Choose a local model server")?,
        };
        cfg.credentials = match hosted {
            Some(p) => Credentials::ApiKey(p.resolve_key(s.api_key.as_deref().unwrap_or(""))?),
            None => Credentials::Auto,
        };
        cfg.model_images = s.model_images;
        cfg.max_cost_per_send_usd = None;
        cfg.max_tokens = 4096;
        cfg.max_retries = if hosted.is_some() { 2 } else { 0 };
    } else if let Some(u) = &s.base_url {
        cfg.base_url = u.clone();
        cfg.retry_base_delay = Duration::from_millis(10);
    }
    let mut session = DesignerSession::new(cfg, ws).map_err(|e| e.to_string())?;
    session.set_approval_policy(policy);
    Ok(Brain::Api(session))
}

/// The API key from the OS keyring, if one was saved.
pub fn keyring_key() -> Option<String> {
    keyring::Entry::new("ferrite", "anthropic-api-key").ok()?.get_password().ok()
}

/// Save (Some) or remove (None) the key in the OS keyring.
pub fn store_keyring_key(key: Option<&str>) -> Result<(), String> {
    let e = keyring::Entry::new("ferrite", "anthropic-api-key").map_err(|e| e.to_string())?;
    match key {
        Some(k) => e.set_password(k).map_err(|e| e.to_string()),
        None => match e.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        },
    }
}

/// A local stand-in for the Messages API that replays canned SSE streams
/// (tests and screenshots of the panel; nothing leaves the machine).
#[cfg(test)]
pub mod mock {
    use std::collections::VecDeque;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};

    pub fn ev(name: &str, data: Value) -> String {
        format!("event: {name}\ndata: {data}\n\n")
    }

    /// One streamed response: thinking, text, tool calls, then the stop.
    pub fn message(thinking: &str, text: &str, tools: &[(&str, &str, &str)], stop: &str) -> String {
        let usage = json!({"input_tokens": 1200, "cache_creation_input_tokens": 3000, "cache_read_input_tokens": 0, "output_tokens": 1});
        let mut e = vec![ev(
            "message_start",
            json!({"type": "message_start", "message": {"id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5", "content": [], "stop_reason": null, "usage": usage}}),
        )];
        let mut i = 0;
        let mut block = |start: Value, deltas: Vec<Value>, e: &mut Vec<String>| {
            e.push(ev(
                "content_block_start",
                json!({"type": "content_block_start", "index": i, "content_block": start}),
            ));
            for d in deltas {
                e.push(ev("content_block_delta", json!({"type": "content_block_delta", "index": i, "delta": d})));
            }
            e.push(ev("content_block_stop", json!({"type": "content_block_stop", "index": i})));
            i += 1;
        };
        if !thinking.is_empty() {
            block(
                json!({"type": "thinking", "thinking": "", "signature": ""}),
                vec![
                    json!({"type": "thinking_delta", "thinking": thinking}),
                    json!({"type": "signature_delta", "signature": "sig"}),
                ],
                &mut e,
            );
        }
        if !text.is_empty() {
            block(json!({"type": "text", "text": ""}), vec![json!({"type": "text_delta", "text": text})], &mut e);
        }
        for (id, name, input) in tools {
            block(
                json!({"type": "tool_use", "id": id, "name": name, "input": {}}),
                vec![json!({"type": "input_json_delta", "partial_json": input})],
                &mut e,
            );
        }
        e.push(ev("message_delta", json!({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": null}, "usage": {"output_tokens": 420}})));
        e.push(ev("message_stop", json!({"type": "message_stop"})));
        e.concat()
    }

    /// Serve `replies` in order on 127.0.0.1; returns the base URL and the
    /// request bodies received.
    pub fn start(replies: Vec<String>) -> (String, Arc<Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let replies = Arc::new(Mutex::new(VecDeque::from(replies)));
        let s = seen.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let (s, replies) = (s.clone(), replies.clone());
                std::thread::spawn(move || {
                    let mut conn = conn;
                    let mut r = BufReader::new(conn.try_clone().unwrap());
                    let mut line = String::new();
                    let mut len = 0usize;
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    loop {
                        line.clear();
                        if r.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        let l = line.trim_end().to_ascii_lowercase();
                        if l.is_empty() {
                            break;
                        }
                        if let Some(v) = l.strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap_or(0);
                        }
                    }
                    let mut body = vec![0; len];
                    let _ = r.read_exact(&mut body);
                    s.lock().unwrap().push(serde_json::from_slice(&body).unwrap_or(Value::Null));
                    let reply = replies.lock().unwrap().pop_front().unwrap_or_default();
                    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                    let _ = conn.write_all(head.as_bytes());
                    let _ = conn.write_all(reply.as_bytes());
                    let _ = conn.flush();
                });
            }
        });
        (url, seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::emu::tests::{spawn, wait_for};
    use ferrite_ai::designer::StopKind;

    #[test]
    fn close_project_returns_borrowed_machine_before_worker_finishes() {
        let project = tempfile::tempdir().unwrap();
        let (emu, commands) = mpsc::channel();
        let designer = Designer::new(emu, Arc::new(|| {}));
        let settings = Settings {
            backend: AiBackend::ClaudeCode, cli_program: Some(project.path().join("no-provider")),
            budget_usd: 0.1, api_key: None, model_images: false, base_url: None, max_steps: 1, compact_at_tokens: 0, cli_env: vec![],
        };
        designer.send("Manual test".into(), settings, Config::default().ai.current().clone(), project.path().into(), None);
        let Command::AiBegin(reply) = commands.recv_timeout(Duration::from_secs(3)).unwrap() else {
            panic!("The worker should ask to borrow the machine");
        };
        drop(designer);
        assert!(matches!(commands.try_recv(), Ok(Command::AiEnd(None))));
        drop(reply);
        assert!(matches!(commands.recv_timeout(Duration::from_secs(3)), Err(mpsc::RecvTimeoutError::Disconnected)));
    }

    /// "Always allow" covers its own kind of question only.
    #[test]
    fn auto_approve_covers_its_kind_only() {
        let a = AutoApprove::default();
        let file = ApprovalKind::OverwriteFile { path: "game.asm".into() };
        let new = ApprovalKind::CreateFile { path: "gfx/x.asm".into() };
        let tape = ApprovalKind::BuildOutput { paths: vec!["build/g.tap".into()] };
        let run = ApprovalKind::LongRun { frames: 30_000 };
        assert!(![&file, &new, &tape, &run].iter().any(|k| a.allows(k)), "asking is the default");
        a.files.store(true, Ordering::SeqCst);
        assert!(a.allows(&file) && a.allows(&new) && a.allows(&tape) && !a.allows(&run));
        a.files.store(false, Ordering::SeqCst);
        a.long_runs.store(true, Ordering::SeqCst);
        assert!(a.allows(&run) && !a.allows(&file));
    }

    /// A send against the local mock: the designer borrows the machine on
    /// screen (paused, its state copied), runs a screenshot tool on it,
    /// streams text, thinking and usage, and gives the machine back.
    #[test]
    fn send_against_a_mock() {
        let (url, seen) = mock::start(vec![
            mock::message(
                "Look first.",
                "Let me see the screen.",
                &[("toolu_1", "screenshot", "{\"scale\": 1}")],
                "tool_use",
            ),
            mock::message("", "It shows the **copyright** line.", &[], "end_turn"),
            mock::message(
                "",
                "A design document.",
                &[("toolu_2", "write_file", "{\"path\": \"DESIGN.md\", \"content\": \"# Snake\\n\"}")],
                "tool_use",
            ),
            mock::message("", "Not written, then.", &[], "end_turn"),
        ]);
        let dir = std::env::temp_dir().join(format!("ferrite-ai-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::project::create(&dir, crate::project::Template::Minimal).unwrap();
        let h = spawn(&Config::default());
        wait_for(&h, "boot", 20.0, |s| s.frame > 100);
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let w = woken.clone();
        let d = Designer::new(
            h.sender(),
            Arc::new(move || {
                w.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let settings = Settings {
            backend: AiBackend::Api,
            budget_usd: 1.0,
            api_key: Some("sk-test-mock".into()),
            model_images: false,
            base_url: Some(url),
            cli_program: None,
            max_steps: 30,
            compact_at_tokens: 160_000,
            cli_env: Vec::new(),
        };
        let last_settings = settings.clone();
        let deep = ModeChoice { model: "claude-opus-5-5".into(), effort: "high".into() };
        d.send("What is on the screen?".into(), settings, deep, dir.clone(), None);
        let mut events = Vec::new();
        let t0 = std::time::Instant::now();
        let outcome = loop {
            match d.rx.recv_timeout(Duration::from_secs(30)).expect("worker") {
                FromWorker::Event(e) => events.push(e),
                FromWorker::Finished(r) => break r,
                FromWorker::Approval { reply, .. } => {
                    let _ = reply.send(Approval::Allow);
                }
                FromWorker::Opened { .. } => {}
                FromWorker::OpenedCli { .. } => panic!("a CLI session"),
            }
            assert!(t0.elapsed() < Duration::from_secs(60));
        };
        let o = outcome.expect("send");
        assert_eq!(o.stop, StopKind::EndTurn);
        assert_eq!(o.requests, 2);
        // The step limit setting is the API's request limit.
        assert!(events.iter().any(|e| matches!(e, DesignerEvent::Steps { used: 2, limit: 30 })), "{events:?}");
        assert!(events.iter().any(|e| matches!(e, DesignerEvent::ThinkingDelta(t) if t.contains("Look first"))));
        let shot = events.iter().find_map(|e| match e {
            DesignerEvent::ToolResult { name, images, is_error: false, .. } if name == "screenshot" => {
                Some(images.clone())
            }
            _ => None,
        });
        assert!(shot.is_some_and(|i| !i.is_empty()), "a screenshot thumbnail");
        assert!(
            events.iter().any(|e| matches!(e, DesignerEvent::Usage { total_cost_usd, .. } if *total_cost_usd > 0.0))
        );
        assert_eq!(seen.lock().unwrap().len(), 2);
        assert_eq!(seen.lock().unwrap()[0]["model"], "claude-opus-5-5");
        assert_eq!(seen.lock().unwrap()[0]["output_config"]["effort"], "high");
        // The machine is back and running.
        let st = wait_for(&h, "resumed", 5.0, |s| !s.ai && !s.paused);
        assert!(!st.paused);
        let f = st.frame;
        wait_for(&h, "frames", 5.0, |s| s.frame > f + 5);
        assert!(woken.load(Ordering::SeqCst) > 3);

        // A new file needs approval: denied, it is not written. Sent in
        // another speed mode: the same session and conversation go on (no
        // new session is opened), with the mode's model and effort.
        let mut asked = None;
        let quick = ModeChoice { model: "claude-sonnet-5-5".into(), effort: "medium".into() };
        d.send("Write a design document".into(), last_settings.clone(), quick, dir.clone(), None);
        let mut events = Vec::new();
        let r = loop {
            match d.rx.recv_timeout(Duration::from_secs(30)).expect("worker") {
                FromWorker::Event(e) => events.push(e),
                FromWorker::Finished(r) => break r,
                FromWorker::Approval { request, reply } => {
                    asked = Some(request);
                    let _ = reply.send(Approval::Deny("no".into()));
                }
                FromWorker::Opened { .. } => panic!("a mode change opened a new session"),
                FromWorker::OpenedCli { .. } => panic!("a CLI session"),
            }
        };
        assert!(r.is_ok());
        {
            let seen = seen.lock().unwrap();
            assert_eq!((seen[2]["model"].as_str(), seen[2]["output_config"]["effort"].as_str()), (Some("claude-sonnet-5-5"), Some("medium")));
            let msgs = seen[2]["messages"].as_array().unwrap();
            assert_eq!(msgs.len(), 5, "the conversation so far, then the new message");
            assert_eq!(msgs[0]["content"][0]["text"], "What is on the screen?");
        }
        let req = asked.expect("an approval request");
        assert_eq!(req.tool, "write_file");
        assert!(events.iter().any(|e| matches!(e, DesignerEvent::ApprovalDenied { .. })));
        assert!(!dir.join("DESIGN.md").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Claude Code backend against a mock `claude` (a script that
    /// prints stream-json and calls Ferrite's MCP server like the real CLI):
    /// the machine on screen is borrowed, the screenshot comes back as a
    /// card with a thumbnail, a file write raises the panel's approval
    /// question, and the CLI's session is resumed on the next message.
    #[cfg(unix)]
    #[test]
    fn claude_code_backend_against_a_mock_cli() {
        if !std::process::Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success()) {
            eprintln!("python3 is not installed: skipping");
            return;
        }
        let base = std::env::temp_dir().join(format!("ferrite-ai-cli-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("game");
        crate::project::create(&dir, crate::project::Template::Minimal).unwrap();
        let program = base.join("bin/claude");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, include_str!("../../ferrite-ai/tests/mock_cli.py")).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let se =
            |e: serde_json::Value| serde_json::json!({"type": "stream_event", "event": e, "parent_tool_use_id": null});
        let text = |id: &str, t: &str| {
            vec![
                serde_json::json!({"emit": se(serde_json::json!({"type": "message_start", "message": {"id": id, "usage": {"input_tokens": 5}}}))}),
                serde_json::json!({"emit": se(serde_json::json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": t}}))}),
                serde_json::json!({"emit": se(serde_json::json!({"type": "message_delta", "usage": {"output_tokens": 7}}))}),
                serde_json::json!({"emit": se(serde_json::json!({"type": "message_stop"}))}),
            ]
        };
        let init = serde_json::json!({"emit": {"type": "system", "subtype": "init", "session_id": "sess-app", "model": "claude-mock",
            "mcp_servers": [{"name": "ferrite", "status": "connected"}]}});
        let result = serde_json::json!({"emit": {"type": "result", "subtype": "success", "is_error": false, "result": "ok", "total_cost_usd": 0.25, "usage": {}}});
        let mut fresh = vec![init.clone()];
        fresh.extend(text("m1", "Looking."));
        fresh.extend([
            serde_json::json!({"call": "screenshot", "args": {"scale": 1}}),
            serde_json::json!({"call": "write_file", "args": {"path": "DESIGN.md", "content": "# Mock\n"}}),
        ]);
        fresh.extend(text("m2", " Done."));
        fresh.extend([result.clone(), serde_json::json!({"wait_stdin_eof": true})]);
        let mut resume = vec![init];
        resume.extend(text("m3", "Again."));
        resume.extend([result, serde_json::json!({"wait_stdin_eof": true})]);
        let script = base.join("script.json");
        std::fs::write(&script, serde_json::json!({"fresh": fresh, "resume": resume}).to_string()).unwrap();
        let log = base.join("log.jsonl");

        let h = spawn(&Config::default());
        wait_for(&h, "boot", 20.0, |s| s.frame > 100);
        let d = Designer::new(h.sender(), Arc::new(|| {}));
        let settings = Settings {
            backend: AiBackend::ClaudeCode,
            budget_usd: 1.0,
            api_key: None,
            model_images: false,
            base_url: None,
            cli_program: Some(program.clone()),
            max_steps: 40,
            compact_at_tokens: 150_000,
            cli_env: vec![
                ("MOCK_LOG".into(), log.display().to_string()),
                ("MOCK_SCRIPT".into(), script.display().to_string()),
            ],
        };
        let run = |text: &str, mode: (&str, &str), answer: Approval| {
            let mode = ModeChoice { model: mode.0.into(), effort: mode.1.into() };
            d.send(text.into(), settings.clone(), mode, dir.clone(), None);
            let mut events = Vec::new();
            let mut asked = Vec::new();
            let mut opened = None;
            let r = loop {
                match d.rx.recv_timeout(Duration::from_secs(60)).expect("worker") {
                    FromWorker::Event(e) => events.push(e),
                    FromWorker::Finished(r) => break r,
                    FromWorker::Approval { request, reply } => {
                        asked.push(request);
                        let _ = reply.send(answer.clone());
                    }
                    FromWorker::OpenedCli { backend, session } => opened = Some((backend, session)),
                    FromWorker::Opened { .. } => panic!("an API session"),
                }
            };
            (r.expect("send"), events, asked, opened)
        };
        let (o, events, asked, opened) = run("What is on the screen?", ("mock-model", "high"), Approval::Deny("no".into()));
        assert_eq!(o.stop, StopKind::EndTurn, "{events:#?}");
        assert_eq!(opened, Some(("Claude Code", None)));
        assert!(events.iter().any(|e| matches!(e, DesignerEvent::ToolResult { name, images, is_error: false, .. } if name == "screenshot" && !images.is_empty())));
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].tool, "write_file");
        assert!(events.iter().any(|e| matches!(e, DesignerEvent::ApprovalDenied { .. })));
        assert!(!dir.join("DESIGN.md").exists());
        assert!(
            events.iter().any(
                |e| matches!(e, DesignerEvent::SubscriptionUsage { api_equivalent_usd: Some(c), .. } if *c == 0.25)
            )
        );
        // The machine is back and running.
        let st = wait_for(&h, "resumed", 5.0, |s| !s.ai && !s.paused);
        let f = st.frame;
        wait_for(&h, "frames", 5.0, |s| s.frame > f + 5);
        let starts: Vec<serde_json::Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|r| r["kind"] == "start")
            .collect();
        let argv: Vec<String> =
            starts[0]["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect();
        assert!(argv.windows(2).any(|w| w == ["--model", "mock-model"]));
        assert!(argv.windows(2).any(|w| w == ["--effort", "high"]));
        assert!(argv.windows(2).any(|w| w == ["--max-turns", "50"]), "the step limit's backstop: {argv:?}");
        assert_eq!(starts[0]["env"]["CLAUDE_CODE_AUTO_COMPACT_WINDOW"], "150000");
        assert!(events.iter().any(|e| matches!(e, DesignerEvent::Steps { used: 2, limit: 40 })));

        // Same settings, another speed mode (Quick): the same session,
        // resumed with the mode's --model and --effort.
        let (o, events, _, opened) = run("Again", ("sonnet", "medium"), Approval::Allow);
        assert_eq!(o.stop, StopKind::EndTurn);
        assert_eq!(opened, None, "a mode change keeps the session");
        assert!(events.iter().any(|e| matches!(e, DesignerEvent::TextDelta(t) if t == "Again.")));
        let starts: Vec<serde_json::Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|r| r["kind"] == "start")
            .collect();
        assert_eq!(starts.len(), 2);
        assert_eq!(starts[1]["resume_id"], "sess-app");
        assert_eq!((starts[1]["model"].as_str(), starts[1]["effort"].as_str()), (Some("sonnet"), Some("medium")));
        // Claude Code's own default model: no --model at all.
        let (_, _, _, opened) = run("Once more", ("", "high"), Approval::Allow);
        assert_eq!(opened, None);
        let last: serde_json::Value = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .rfind(|r| r["kind"] == "start")
            .unwrap();
        assert_eq!((last["resume_id"].as_str(), last["model"].as_str(), last["effort"].as_str()), (Some("sess-app"), None, Some("high")));
        drop(d);
        let _ = std::fs::remove_dir_all(&base);
    }
}
